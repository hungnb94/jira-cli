use std::path::PathBuf;

use super::shared::{Session, fail, printable, session};
use crate::args::ParsedArgs;
use crate::ctx::Ctx;
use crate::download::{
    DownloadOptions, DownloadResult, DownloadStatus, download_attachments, select_attachments,
};
use crate::format::{format_size, js_number};
use crate::jira_client::{Attachment, JiraClient, check_issue_key};
use crate::upload::{explain_upload_error, open_upload_files};

const DEFAULT_MAX_MB: f64 = 200.0;
const NOT_LOGGED_IN: &str =
    "Not logged in. Run: jira auth login --site <name>.atlassian.net --email <email>";

fn issue_key(args: &ParsedArgs) -> Result<String, String> {
    let key = args
        .positionals
        .get(1)
        .map(|key| key.to_uppercase())
        .unwrap_or_default();
    check_issue_key(&key)?;
    Ok(key)
}

fn with_client<T>(
    ctx: &Ctx,
    work: impl FnOnce(&JiraClient) -> Result<T, String>,
) -> Result<T, String> {
    let Session { config, store } = session(ctx)?.ok_or(NOT_LOGGED_IN)?;
    let token = store
        .read(&config.email)
        .map_err(|error| error.to_string())?;
    let client = JiraClient::new(ctx.http, &config.api_base, &config.email, &token)?;
    work(&client)
}

fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn attachment_row(a: &Attachment) -> String {
    format!(
        "{}\t{}\t{}\t{}",
        a.id,
        format_size(a.size_bytes()),
        printable(&a.mime_type_text()),
        printable(&a.filename_text())
    )
}

pub fn list(args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    match try_list(args, ctx) {
        Ok(()) => 0,
        Err(message) => fail(ctx, &message),
    }
}

fn try_list(args: &ParsedArgs, ctx: &mut Ctx) -> Result<(), String> {
    let key = issue_key(args)?;
    let filter = args.values.filter.as_deref();
    let attachments = with_client(ctx, |client| {
        Ok(select_attachments(client.list_attachments(&key)?, filter))
    })?;
    if args.values.json {
        let _ = writeln!(ctx.out, "{}", to_json(&attachments));
        return Ok(());
    }
    if attachments.is_empty() {
        let _ = match filter.filter(|filter| !filter.is_empty()) {
            Some(_) => writeln!(ctx.out, "{key}: no matching attachments."),
            None => writeln!(ctx.out, "{key} has no attachments."),
        };
    }
    for attachment in &attachments {
        let _ = writeln!(ctx.out, "{}", attachment_row(attachment));
    }
    Ok(())
}

pub fn upload(args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    match try_upload(args, ctx) {
        Ok(()) => 0,
        Err(message) => fail(ctx, &message),
    }
}

fn try_upload(args: &ParsedArgs, ctx: &mut Ctx) -> Result<(), String> {
    let key = issue_key(args)?;
    let files = open_upload_files(args.positionals.get(2..).unwrap_or_default())?;
    let created = with_client(ctx, |client| {
        client
            .upload_attachments(&key, &files)
            .map_err(|error| explain_upload_error(error, &key))
    })?;
    if args.values.json {
        let _ = writeln!(ctx.out, "{}", to_json(&created));
        return Ok(());
    }
    for attachment in &created {
        let _ = writeln!(ctx.out, "{}", attachment_row(attachment));
    }
    Ok(())
}

pub fn get(args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    match try_get(args, ctx) {
        Ok(code) => code,
        Err(message) => fail(ctx, &message),
    }
}

fn try_get(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, String> {
    let key = issue_key(args)?;
    let max_mb = args
        .values
        .max_size
        .as_deref()
        .map_or(DEFAULT_MAX_MB, js_number);
    if !max_mb.is_finite() || max_mb <= 0.0 {
        return Err("--max-size must be a positive number of MB".to_string());
    }
    let out_dir = std::path::absolute(PathBuf::from(args.values.out.as_deref().unwrap_or(&key)))
        .map_err(|error| error.to_string())?;
    let options = DownloadOptions {
        out_dir: &out_dir,
        filter: args.values.filter.as_deref(),
        max_bytes: (max_mb * 1024.0 * 1024.0).floor(),
    };
    let results = with_client(ctx, |client| download_attachments(client, &key, &options))?;
    if args.values.json {
        let _ = writeln!(ctx.out, "{}", to_json(&results));
    } else {
        print_results(ctx, &key, &results);
    }
    let failed = results.iter().any(|r| r.status == DownloadStatus::Failed);
    Ok(i32::from(failed))
}

fn print_results(ctx: &mut Ctx, key: &str, results: &[DownloadResult]) {
    if results.is_empty() {
        let _ = writeln!(ctx.out, "{key}: no matching attachments.");
    }
    for result in results {
        let path = result.path.as_deref().unwrap_or_default();
        let _ = match result.status {
            DownloadStatus::Downloaded => writeln!(ctx.out, "downloaded  {path}"),
            DownloadStatus::Exists => writeln!(ctx.out, "exists      {path}"),
            status => writeln!(
                ctx.err,
                "{:<11} {}: {}",
                status.as_str(),
                printable(&result.attachment.filename_text()),
                printable(result.reason.as_deref().unwrap_or_default())
            ),
        };
    }
}
