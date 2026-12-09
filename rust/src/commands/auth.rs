use std::ffi::OsString;
use std::path::PathBuf;

use crate::args::ParsedArgs;
use crate::config::{self, Config};
use crate::credential_store::{self, BoxedStore, CredentialStore, LEGACY_STORE, StoreDeps};
use crate::ctx::{Ctx, Http, HttpResponse};
use crate::hidden_input::prompt_hidden;

const SKILL_HINT: &str =
    "Tip: add the agent skill with: npx skills add hungnb94/jira-cli --skill jira-attachments";
const TOKEN_REJECTED: &str = "Token rejected. Check the email, the token, and that it has scopes read:jira-work and read:jira-user";

struct Session<'a> {
    config: Config,
    store: BoxedStore<'a>,
}

fn os_env<'a>(ctx: &'a Ctx) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| (ctx.env)(name).map(OsString::from)
}

/// Never falls back to an empty home: that would put the config and token under the cwd.
fn home_unless_overridden(ctx: &Ctx, overrides: &[&str]) -> Result<PathBuf, String> {
    if overrides
        .iter()
        .any(|name| (ctx.env)(name).is_some_and(|value| !value.is_empty()))
    {
        return Ok(PathBuf::new());
    }
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    config::home_dir(os_env(ctx))
        .ok_or_else(|| format!("cannot find the home directory; set {name}"))
}

fn store_deps<'a>(ctx: &Ctx<'a>) -> Result<StoreDeps<'a>, String> {
    let home = home_unless_overridden(ctx, &["XDG_CONFIG_HOME"])?;
    Ok(StoreDeps {
        runner: ctx.runner,
        dir: config::config_dir(os_env(ctx), &home),
        system_root: (ctx.env)("SystemRoot"),
    })
}

fn config_path(ctx: &Ctx) -> Result<PathBuf, String> {
    let home = home_unless_overridden(ctx, &["JAT_CONFIG", "XDG_CONFIG_HOME"])?;
    Ok(config::config_path(os_env(ctx), &home))
}

/// `Ok(None)` means not logged in.
fn session<'a>(ctx: &Ctx<'a>) -> Result<Option<Session<'a>>, String> {
    let Some(config) =
        config::load_config(&config_path(ctx)?).map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let store = credential_store::configured_store(&config, &store_deps(ctx)?)?;
    Ok(Some(Session { config, store }))
}

fn fail(ctx: &mut Ctx, message: &str) -> i32 {
    let _ = writeln!(ctx.err, "jat: {message}");
    1
}

pub fn status(_args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    let Session { config, store } = match session(ctx) {
        Ok(Some(session)) => session,
        Ok(None) => {
            let _ = writeln!(ctx.out, "Not logged in.");
            return 1;
        }
        Err(message) => return fail(ctx, &message),
    };
    let stored = match store.has(&config.email) {
        Ok(stored) => stored,
        Err(error) => return fail(ctx, &error.to_string()),
    };
    let _ = writeln!(
        ctx.out,
        "{}",
        render_status(&config, &store.label(), stored)
    );
    if stored { 0 } else { 1 }
}

pub fn render_status(config: &Config, label: &str, stored: bool) -> String {
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let mut lines = vec![
        format!("site: {}", config.site),
        format!("email: {}", config.email),
        format!("api: {}", config.api_base),
        format!("token store: {label}"),
    ];
    if let Some(silent_read) = config.silent_read {
        lines.push(format!("silent read: {}", yes_no(silent_read)));
    }
    lines.push(format!("token stored: {}", yes_no(stored)));
    lines.join("\n")
}

pub fn logout(_args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    let Session { config, store } = match session(ctx) {
        Ok(Some(session)) => session,
        Ok(None) => {
            let _ = writeln!(ctx.out, "Not logged in.");
            return 0;
        }
        Err(message) => return fail(ctx, &message),
    };
    match store.delete(&config.email) {
        Ok(true) => {
            let _ = writeln!(ctx.out, "Token removed from {}.", store.label());
        }
        Ok(false) => {
            let _ = writeln!(ctx.out, "No token was stored.");
        }
        Err(error) => return fail(ctx, &error.to_string()),
    }
    0
}

pub fn login(args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    match try_login(args, ctx) {
        Ok(()) => 0,
        Err(message) => fail(ctx, &message),
    }
}

fn try_login(args: &ParsedArgs, ctx: &mut Ctx) -> Result<(), String> {
    let site = normalize_site(args.values.site.as_deref().unwrap_or_default());
    let email = args
        .values
        .email
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_string();
    if !is_site(&site) {
        return Err("--site must look like <name>.atlassian.net".to_string());
    }
    if !is_email(&email) {
        return Err("--email is required".to_string());
    }
    let token = prompt_hidden(
        "Jira API token (input hidden): ",
        ctx.input,
        ctx.stdin_is_tty,
        ctx.err,
    )
    .map_err(|error| error.to_string())?;
    if token.is_empty() {
        return Err("Empty token".to_string());
    }

    let (api_base, user) = resolve_api_base(ctx.http, &site, &email, &token)?;
    let path = config_path(ctx)?;
    let previous = config::load_config(&path).map_err(|error| error.to_string())?;
    let prompt_on_read = !args.values.allow_silent_read;
    let deps = store_deps(ctx)?;
    let candidates = credential_store::candidates(ctx.platform, &deps);
    let (store, skipped) =
        credential_store::store_with_fallback(candidates, &email, &token, prompt_on_read)?;
    remove_previous_token(previous.as_ref(), &email, store.as_ref(), &deps);
    let silent_read = store.silent_read(prompt_on_read);
    let config = Config {
        site,
        email: email.clone(),
        api_base: api_base.clone(),
        store: Some(store.id().to_string()),
        silent_read: Some(silent_read),
    };
    config::save_config(&path, &config)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;

    let label = store.label();
    for skip in &skipped {
        let _ = writeln!(
            ctx.err,
            "warning: {} is not available ({}); stored the token in {label} instead.",
            skip.label, skip.reason
        );
    }
    if silent_read {
        let _ = writeln!(
            ctx.err,
            "warning: any program running as your user can read the token from {label} without asking you."
        );
    }
    let name = user.unwrap_or(email);
    let _ = writeln!(ctx.out, "Logged in as {} via {api_base}", printable(&name));
    let _ = writeln!(ctx.out, "Token stored in {label}.");
    let _ = writeln!(ctx.out, "{SKILL_HINT}");
    Ok(())
}

fn normalize_site(raw: &str) -> String {
    let without_scheme = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(raw);
    without_scheme
        .split('/')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

fn is_site(site: &str) -> bool {
    site.strip_suffix(".atlassian.net").is_some_and(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

/// `^[^\s@"]+@[^\s@"]+\.[^\s@"]+$` from `src/commands/auth.ts`.
fn is_email(email: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty() && !part.contains(|c: char| c.is_whitespace() || c == '@' || c == '"')
    };
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    plain(local)
        && plain(domain)
        && domain
            .char_indices()
            .any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
}

/// Replaces control characters like `printable` in `src/safe-name.ts`.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// Same escaping as JavaScript's `encodeURIComponent`.
fn encode_uri_component(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn is_ok(response: &HttpResponse) -> bool {
    (200..300).contains(&response.status)
}

fn is_rejected(response: &HttpResponse) -> bool {
    matches!(response.status, 401 | 403)
}

enum Myself {
    User(Option<String>),
    Rejected,
}

/// `Ok(Rejected)` is a 401 or 403, the only answer that may be retried through the gateway.
fn myself(http: &dyn Http, api_base: &str, email: &str, token: &str) -> Result<Myself, String> {
    let url = format!("{api_base}/rest/api/3/myself");
    let response = http.get(&url, Some((email, token)))?;
    if is_rejected(&response) {
        return Ok(Myself::Rejected);
    }
    if !is_ok(&response) {
        return Err(format!("GET {url} -> HTTP {}", response.status));
    }
    let user: serde_json::Value = serde_json::from_str(&response.body)
        .map_err(|error| format!("Invalid JSON from {url}: {error}"))?;
    Ok(Myself::User(match user.get("displayName") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(name)) => Some(name.clone()),
        Some(other) => Some(other.to_string()),
    }))
}

// Classic API tokens work on the site URL; scoped tokens only work through the api.atlassian.com gateway.
fn resolve_api_base(
    http: &dyn Http,
    site: &str,
    email: &str,
    token: &str,
) -> Result<(String, Option<String>), String> {
    let direct = format!("https://{site}");
    if let Myself::User(name) = myself(http, &direct, email, token)? {
        return Ok((direct, name));
    }
    let tenant = http.get(&format!("https://{site}/_edge/tenant_info"), None)?;
    if !is_ok(&tenant) {
        return Err(format!(
            "Could not resolve cloudId for {site} (HTTP {})",
            tenant.status
        ));
    }
    let tenant: serde_json::Value = serde_json::from_str(&tenant.body)
        .map_err(|error| format!("Could not resolve cloudId for {site}: {error}"))?;
    let cloud_id = tenant
        .get("cloudId")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("Could not resolve cloudId for {site}"))?;
    let gateway = format!(
        "https://api.atlassian.com/ex/jira/{}",
        encode_uri_component(cloud_id)
    );
    match myself(http, &gateway, email, token)? {
        Myself::User(name) => Ok((gateway, name)),
        Myself::Rejected => Err(TOKEN_REJECTED.to_string()),
    }
}

/// The old token may already be gone or its store unreachable; the new login must still succeed.
fn remove_previous_token(
    previous: Option<&Config>,
    email: &str,
    store: &dyn CredentialStore,
    deps: &StoreDeps,
) {
    let Some(previous) = previous.filter(|previous| !previous.email.is_empty()) else {
        return;
    };
    let previous_store = previous.store.as_deref().unwrap_or(LEGACY_STORE);
    if previous.email == email && previous_store == store.id() {
        return;
    }
    if let Ok(old) = credential_store::by_id(previous_store, deps) {
        let _ = old.delete(&previous.email);
    }
}
