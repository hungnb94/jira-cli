use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::args::parse_flags;

const SKIP_TYPES: [&str; 6] = ["docs", "chore", "ci", "test", "style", "build"];
const MINOR_TYPES: [&str; 1] = ["feat"];
const PATCH_TYPES: [&str; 4] = ["fix", "perf", "refactor", "revert"];
const SKIP_LABELS: [&str; 2] = ["skip-release", "no-release"];
const BUMPS: [Bump; 3] = [Bump::Major, Bump::Minor, Bump::Patch];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bump {
    Major,
    Minor,
    Patch,
}

impl Bump {
    fn name(self) -> &'static str {
        match self {
            Bump::Major => "major",
            Bump::Minor => "minor",
            Bump::Patch => "patch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actual {
    None,
    Bump(Bump),
    Lower,
    Invalid,
}

impl Actual {
    fn name(self) -> &'static str {
        match self {
            Actual::None => "none",
            Actual::Bump(bump) => bump.name(),
            Actual::Lower => "lower",
            Actual::Invalid => "invalid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub bump: Option<Bump>,
    pub reason: String,
}

#[derive(Debug)]
pub struct CheckResult {
    pub ok: bool,
    pub release: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn parse_semver(value: &str) -> Option<[u64; 3]> {
    let mut parts = value.trim().split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

pub fn compare_semver(a: &str, b: &str) -> Ordering {
    parse_semver(a).cmp(&parse_semver(b))
}

pub fn next_version(base: &str, bump: Bump) -> String {
    let [major, minor, patch] = parse_semver(base).unwrap_or([0, 0, 0]);
    match bump {
        Bump::Major => format!("{}.0.0", major + 1),
        Bump::Minor => format!("{major}.{}.0", minor + 1),
        Bump::Patch => format!("{major}.{minor}.{}", patch + 1),
    }
}

pub fn parse_labels(raw: &str) -> Vec<String> {
    let text = raw.trim();
    if text.starts_with('[')
        && let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(text)
    {
        return items
            .iter()
            .map(|item| match item {
                serde_json::Value::String(s) => s.trim().to_string(),
                other => other.to_string().trim().to_string(),
            })
            .filter(|s| !s.is_empty())
            .collect();
    }
    text.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

struct ConventionalTitle {
    kind: String,
    breaking: bool,
}

fn parse_conventional_title(title: &str) -> Option<ConventionalTitle> {
    let type_len = title
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        .count();
    if type_len == 0 {
        return None;
    }
    let kind = title[..type_len].to_string();
    let mut rest = &title[type_len..];
    if let Some(after_paren) = rest.strip_prefix('(') {
        let close = after_paren.find(')')?;
        if close == 0 {
            return None;
        }
        rest = &after_paren[close + 1..];
    }
    let breaking = rest.starts_with('!');
    if breaking {
        rest = &rest[1..];
    }
    let description = rest.strip_prefix(':')?.trim_start();
    if description.is_empty() || description.contains('\n') {
        return None;
    }
    Some(ConventionalTitle { kind, breaking })
}

fn has_breaking_footer(body: &str) -> bool {
    body.lines().any(|line| {
        ["BREAKING CHANGE:", "BREAKING-CHANGE:"]
            .iter()
            .any(|prefix| line.starts_with(prefix))
    })
}

pub fn suggest_bump(title: &str, body: &str, labels: &str) -> Result<Suggestion, String> {
    if let Some(label) = parse_labels(labels)
        .into_iter()
        .find(|label| SKIP_LABELS.contains(&label.to_lowercase().as_str()))
    {
        return Ok(Suggestion {
            bump: None,
            reason: format!("PR label '{label}'"),
        });
    }

    let clean_title = title.trim();
    let parsed = parse_conventional_title(clean_title).ok_or_else(|| {
        format!(
            "PR title '{clean_title}' does not follow Conventional Commits '<type>(<scope>): <description>'."
        )
    })?;
    let kind = parsed.kind.to_lowercase();
    let suggest = |bump: Bump, reason: String| Suggestion {
        bump: Some(bump),
        reason,
    };
    if parsed.breaking {
        return Ok(suggest(Bump::Major, "'!' in PR title".into()));
    }
    if has_breaking_footer(body) {
        return Ok(suggest(
            Bump::Major,
            "BREAKING CHANGE footer in PR body".into(),
        ));
    }
    if MINOR_TYPES.contains(&kind.as_str()) {
        return Ok(suggest(Bump::Minor, format!("type '{kind}'")));
    }
    if PATCH_TYPES.contains(&kind.as_str()) {
        return Ok(suggest(Bump::Patch, format!("type '{kind}'")));
    }
    if SKIP_TYPES.contains(&kind.as_str()) {
        return Ok(Suggestion {
            bump: None,
            reason: format!("type '{kind}' does not release"),
        });
    }
    Err(format!("Unknown Conventional Commits type '{kind}'."))
}

pub fn classify_bump(base: &str, version: &str) -> Actual {
    if parse_semver(base).is_none() || parse_semver(version).is_none() {
        return Actual::Invalid;
    }
    match compare_semver(version, base) {
        Ordering::Equal => Actual::None,
        Ordering::Less => Actual::Lower,
        Ordering::Greater => BUMPS
            .iter()
            .find(|bump| next_version(base, **bump) == version)
            .map_or(Actual::Invalid, |bump| Actual::Bump(*bump)),
    }
}

pub fn check_version(base: &str, version: &str, suggestion: &Suggestion) -> CheckResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let actual = classify_bump(base, version);

    if parse_semver(version).is_none() {
        errors.push(format!(
            "Version '{version}' is not valid SemVer (expected X.Y.Z)."
        ));
    } else if actual == Actual::Lower {
        errors.push(format!(
            "Version {version} is lower than the latest release {base}."
        ));
    } else if actual == Actual::Invalid {
        let valid = [Bump::Patch, Bump::Minor, Bump::Major]
            .iter()
            .map(|bump| next_version(base, *bump))
            .collect::<Vec<_>>()
            .join(", ");
        errors.push(format!(
            "Version {version} is not a single step from {base}. Valid next versions: {valid}."
        ));
    } else if actual == Actual::None {
        if let Some(needed) = suggestion.bump {
            errors.push(format!(
                "Version was not bumped from {base}, but this PR needs a {} release ({}). Bump the version, or add the 'skip-release' label.",
                needed.name(),
                suggestion.reason
            ));
        }
    } else if suggestion.bump == Some(Bump::Major) && actual != Actual::Bump(Bump::Major) {
        errors.push(format!(
            "This PR is a breaking change ({}) but the bump is {}. Bump major to {}.",
            suggestion.reason,
            actual.name(),
            next_version(base, Bump::Major)
        ));
    } else if let Some(suggested) = suggestion.bump
        && actual != Actual::Bump(suggested)
    {
        warnings.push(format!(
            "Bump is {} but the PR title suggests {} ({}). Keep it if the scope really is {}.",
            actual.name(),
            suggested.name(),
            suggestion.reason,
            actual.name()
        ));
    }

    let ok = errors.is_empty();
    CheckResult {
        ok,
        release: ok && matches!(actual, Actual::Bump(_)),
        errors,
        warnings,
    }
}

pub fn format_report(
    base: &str,
    version: &str,
    suggestion: &Suggestion,
    result: &CheckResult,
) -> String {
    let suggested_line = match suggestion.bump {
        None => format!("- Suggested bump: none ({})", suggestion.reason),
        Some(bump) => format!(
            "- Suggested bump: **{}** to `{}` ({})",
            bump.name(),
            next_version(base, bump),
            suggestion.reason
        ),
    };
    let mut lines = vec![
        format!(
            "### Version check: {}",
            if result.ok { "Passed" } else { "Failed" }
        ),
        String::new(),
        format!("- Latest release: `{base}`"),
        format!("- Version in this PR: `{version}`"),
        suggested_line,
    ];
    if result.ok {
        lines.push(if result.release {
            format!("- On merge: release `{version}` on GitHub")
        } else {
            "- On merge: no release".to_string()
        });
    }
    lines.extend(result.errors.iter().map(|e| format!("- :x: {e}")));
    lines.extend(result.warnings.iter().map(|w| format!("- :warning: {w}")));
    lines.extend([
        String::new(),
        "Bump the version on your branch in rust/Cargo.toml, then commit.".to_string(),
    ]);
    lines.join("\n") + "\n"
}

/// Highest X.Y.Z among tags named `X.Y.Z` or `vX.Y.Z`.
pub fn latest_tag_version(tags: &[&str]) -> Option<String> {
    tags.iter()
        .filter_map(|tag| {
            let tag = tag.trim();
            let version = tag.strip_prefix('v').unwrap_or(tag);
            parse_semver(version).map(|_| version.to_string())
        })
        .max_by(|a, b| compare_semver(a, b))
}

pub fn resolve_base(
    tag_version: Option<&str>,
    base_branch_version: Option<&str>,
) -> Result<String, String> {
    [tag_version, base_branch_version]
        .into_iter()
        .flatten()
        .filter(|v| parse_semver(v).is_some())
        .max_by(|a, b| compare_semver(a, b))
        .map(str::to_string)
        .ok_or_else(|| "No release tag and no valid version on the base branch.".to_string())
}

pub fn cargo_package_version(toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in toml.lines() {
        if line.starts_with('[') {
            in_package = line.trim_end() == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some(rest) = line.strip_prefix("version") else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start().strip_prefix('"')?;
        let end = value.find('"')?;
        if end > 0 {
            return Some(value[..end].to_string());
        }
    }
    None
}

fn read_cargo_version(path: &Path) -> Result<Option<String>, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(cargo_package_version(&text))
}

fn git_tags(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git tag -l failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_string)
        .collect())
}

fn evaluate(
    flags: &std::collections::HashMap<String, String>,
    report: &mut String,
) -> Result<bool, String> {
    let base_root = PathBuf::from(flags.get("base-root").map_or(".", String::as_str));
    let base_cargo = base_root.join("rust/Cargo.toml");
    let pr_cargo = flags
        .get("pr-cargo")
        .map_or_else(|| base_cargo.clone(), PathBuf::from);

    let tags = git_tags(&base_root)?;
    let tag_refs: Vec<&str> = tags.iter().map(String::as_str).collect();
    let base_branch_version = read_cargo_version(&base_cargo)?;
    let base = resolve_base(
        latest_tag_version(&tag_refs).as_deref(),
        base_branch_version.as_deref(),
    )?;
    let version = read_cargo_version(&pr_cargo)?
        .ok_or_else(|| "rust/Cargo.toml has no [package] version.".to_string())?;

    let from_flag_or_env = |flag: &str, env: &str| {
        flags
            .get(flag)
            .cloned()
            .or_else(|| std::env::var(env).ok())
            .unwrap_or_default()
    };
    let suggestion = suggest_bump(
        &from_flag_or_env("title", "PR_TITLE"),
        &from_flag_or_env("body", "PR_BODY"),
        &from_flag_or_env("labels", "PR_LABELS"),
    )?;
    let result = check_version(&base, &version, &suggestion);
    *report = format_report(&base, &version, &suggestion, &result);
    Ok(result.ok)
}

pub fn run(argv: &[String]) -> ExitCode {
    let flags = match parse_flags(argv) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("[ERROR] {message}");
            return ExitCode::from(2);
        }
    };
    let write_report = |text: &str| {
        if let Some(path) = flags.get("report-file") {
            let _ = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
        }
    };

    let mut report = String::new();
    match evaluate(&flags, &mut report) {
        Ok(ok) => {
            println!("{report}");
            write_report(&report);
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("[ERROR] {message}");
            write_report(&format!("### Version check: Failed\n\n- :x: {message}\n"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minor() -> Suggestion {
        Suggestion {
            bump: Some(Bump::Minor),
            reason: "type 'feat'".into(),
        }
    }

    fn skip() -> Suggestion {
        Suggestion {
            bump: None,
            reason: "type 'docs'".into(),
        }
    }

    #[test]
    fn suggest_bump_maps_conventional_titles() {
        for (title, bump) in [
            ("feat(cli): add list --json", Some(Bump::Minor)),
            ("fix: handle 403", Some(Bump::Patch)),
            ("refactor: split modules", Some(Bump::Patch)),
            ("docs: update README", None),
            ("ci: add release workflow", None),
            ("feat!: drop node 20", Some(Bump::Major)),
        ] {
            assert_eq!(suggest_bump(title, "", "").unwrap().bump, bump, "{title}");
        }
    }

    #[test]
    fn treats_a_breaking_change_footer_as_major() {
        let got = suggest_bump("fix: x", "BREAKING CHANGE: removed flag", "").unwrap();
        assert_eq!(got.bump, Some(Bump::Major));
    }

    #[test]
    fn ignores_breaking_change_in_the_middle_of_a_sentence() {
        let body = "This is not a BREAKING CHANGE: old flags still work.";
        assert_eq!(
            suggest_bump("feat: x", body, "").unwrap().bump,
            Some(Bump::Minor)
        );
    }

    #[test]
    fn skips_on_a_skip_release_label() {
        let got = suggest_bump("feat: x", "", r#"["skip-release"]"#).unwrap();
        assert_eq!(got.bump, None);
    }

    #[test]
    fn rejects_a_title_that_is_not_conventional_commits() {
        let err = suggest_bump("Add reviewers", "", "").unwrap_err();
        assert!(err.contains("Conventional Commits"));
    }

    #[test]
    fn parses_labels_from_json_or_comma_separated_text() {
        assert_eq!(parse_labels(r#"["a", " b "]"#), ["a", "b"]);
        assert_eq!(parse_labels("a, b,,c"), ["a", "b", "c"]);
        assert!(parse_labels("").is_empty());
    }

    #[test]
    fn check_passes_a_matching_bump_and_marks_it_for_release() {
        let result = check_version("1.2.0", "1.3.0", &minor());
        assert!(result.ok);
        assert!(result.release);
    }

    #[test]
    fn check_fails_when_a_releasing_pr_keeps_the_version() {
        let result = check_version("1.2.0", "1.2.0", &minor());
        assert!(!result.ok);
        assert!(result.errors[0].contains("not bumped"));
    }

    #[test]
    fn check_passes_an_unchanged_version_for_a_non_releasing_pr() {
        let result = check_version("1.2.0", "1.2.0", &skip());
        assert!(result.ok);
        assert!(!result.release);
    }

    #[test]
    fn check_fails_a_version_that_skips_ahead_or_goes_back() {
        assert!(!check_version("1.2.0", "1.4.0", &minor()).ok);
        assert!(!check_version("1.2.0", "1.1.9", &minor()).ok);
    }

    #[test]
    fn check_fails_a_non_major_bump_for_a_breaking_change() {
        let breaking = Suggestion {
            bump: Some(Bump::Major),
            reason: "x".into(),
        };
        assert!(!check_version("1.2.0", "1.3.0", &breaking).ok);
    }

    #[test]
    fn check_only_warns_when_the_bump_differs_from_the_suggestion() {
        let result = check_version("1.2.0", "1.2.1", &minor());
        assert!(result.ok);
        assert_eq!(result.warnings.len(), 1);
    }

    #[test]
    fn reads_tags_with_or_without_a_v_prefix() {
        let tags = ["1.0.2", "v1.1.0", "foo", "1.0.10"];
        assert_eq!(latest_tag_version(&tags).as_deref(), Some("1.1.0"));
        assert_eq!(latest_tag_version(&["foo"]), None);
    }

    #[test]
    fn resolve_base_uses_the_base_branch_version_when_it_is_ahead_of_the_tags() {
        assert_eq!(resolve_base(Some("1.1.0"), Some("1.2.0")).unwrap(), "1.2.0");
        assert_eq!(resolve_base(Some("1.3.0"), Some("1.2.0")).unwrap(), "1.3.0");
        assert_eq!(resolve_base(None, Some("0.1.0")).unwrap(), "0.1.0");
        assert!(resolve_base(None, None).is_err());
    }

    #[test]
    fn cargo_version_reads_the_package_table_only() {
        let toml = "[package]\nname = \"jira\"\nversion = \"0.5.4\"\n\n[dependencies]\nfoo = { version = \"1.0.0\" }\n";
        assert_eq!(cargo_package_version(toml).as_deref(), Some("0.5.4"));
    }

    #[test]
    fn cargo_version_ignores_versions_in_other_tables_before_package() {
        let toml = "[workspace.package]\nversion = \"9.9.9\"\n\n[package]\r\nname = \"jira\"\r\nversion = \"1.2.3\"\r\n";
        assert_eq!(cargo_package_version(toml).as_deref(), Some("1.2.3"));
    }

    #[test]
    fn cargo_version_is_none_without_a_package_version() {
        assert_eq!(
            cargo_package_version("[dependencies]\nversion = \"1.0.0\"\n"),
            None
        );
    }

    #[test]
    fn report_names_the_release_on_merge() {
        let result = check_version("1.2.0", "1.3.0", &minor());
        let report = format_report("1.2.0", "1.3.0", &minor(), &result);
        assert!(report.contains("Passed"));
        assert!(report.contains("release `1.3.0`"));
    }
}
