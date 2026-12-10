use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use crate::args::parse_flags;
use crate::version_check::{Bump, cargo_package_version, next_version, suggest_bump};

#[derive(Clone, Debug)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub body: String,
    pub labels: Vec<String>,
}

#[derive(Debug)]
pub struct Change {
    pub sha: String,
    pub subject: String,
    pub bump: Bump,
}

fn bump_of(commit: &Commit) -> Option<Bump> {
    let labels = serde_json::to_string(&commit.labels).unwrap_or_default();
    suggest_bump(&commit.subject, &commit.body, &labels)
        .ok()
        .and_then(|suggestion| suggestion.bump)
}

pub fn unreleased_changes(commits: &[Commit]) -> Vec<Change> {
    commits
        .iter()
        .filter_map(|commit| {
            bump_of(commit).map(|bump| Change {
                sha: commit.sha.clone(),
                subject: commit.subject.clone(),
                bump,
            })
        })
        .collect()
}

fn bump_rank(bump: Bump) -> u8 {
    match bump {
        Bump::Patch => 0,
        Bump::Minor => 1,
        Bump::Major => 2,
    }
}

pub fn required_bump(changes: &[Change]) -> Bump {
    changes
        .iter()
        .map(|change| change.bump)
        .max_by_key(|bump| bump_rank(*bump))
        .unwrap_or(Bump::Patch)
}

pub fn format_failure(version: &str, changes: &[Change]) -> String {
    let bump = required_bump(changes);
    let mut lines = vec![format!(
        "These commits reached main after {version} was set, so they are not released:"
    )];
    lines.extend(changes.iter().map(|change| {
        format!(
            "- {} {}",
            &change.sha[..change.sha.len().min(7)],
            change.subject
        )
    }));
    lines.push(String::new());
    lines.push(format!(
        "Open a PR that bumps the version in rust/Cargo.toml to {} ({}).",
        next_version(version, bump),
        bump_name(bump)
    ));
    lines.join("\n")
}

fn bump_name(bump: Bump) -> &'static str {
    match bump {
        Bump::Major => "major",
        Bump::Minor => "minor",
        Bump::Patch => "patch",
    }
}

pub fn parse_git_log(output: &str) -> Vec<Commit> {
    output
        .split('\0')
        .map(|record| record.trim_start_matches('\n'))
        .filter(|record| !record.is_empty())
        .map(|record| {
            let mut fields = record.splitn(3, '\t');
            Commit {
                sha: fields.next().unwrap_or_default().to_string(),
                subject: fields.next().unwrap_or_default().to_string(),
                body: fields.next().unwrap_or_default().to_string(),
                labels: Vec::new(),
            }
        })
        .collect()
}

fn run_command(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn commits_between(since: &str, until: &str) -> Result<Vec<Commit>, String> {
    let range = format!("{since}..{until}");
    let out = run_command("git", &["log", "--format=%H%x09%s%x09%b%x00", &range])?;
    Ok(parse_git_log(&out))
}

fn pr_labels(sha: &str) -> Result<Vec<String>, String> {
    let Ok(repo) = std::env::var("GITHUB_REPOSITORY") else {
        return Ok(Vec::new());
    };
    let endpoint = format!("repos/{repo}/commits/{sha}/pulls");
    let out = run_command("gh", &["api", &endpoint, "--jq", ".[].labels[].name"]).map_err(|e| {
        format!(
            "Could not read the PR labels of {}: {e}",
            &sha[..sha.len().min(7)]
        )
    })?;
    Ok(out
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn cargo_toml_path(flag: Option<&String>) -> Result<PathBuf, String> {
    if let Some(path) = flag {
        return Ok(PathBuf::from(path));
    }
    let top = run_command("git", &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(top.trim()).join("rust/Cargo.toml"))
}

fn find_changes(since: &str, until: &str) -> Result<Vec<Change>, String> {
    let candidates = commits_between(since, until)?;
    let needing_release: Vec<Commit> = candidates
        .into_iter()
        .filter(|commit| bump_of(commit).is_some())
        .collect();
    let mut labelled = Vec::with_capacity(needing_release.len());
    for mut commit in needing_release {
        commit.labels = pr_labels(&commit.sha)?;
        labelled.push(commit);
    }
    Ok(unreleased_changes(&labelled))
}

pub fn run(argv: &[String]) -> ExitCode {
    let flags = match parse_flags(argv) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("[ERROR] {message}");
            return ExitCode::from(2);
        }
    };
    let Some(since) = flags.get("since") else {
        eprintln!("[ERROR] --since <sha> is required.");
        return ExitCode::FAILURE;
    };
    let until = flags.get("until").map_or("HEAD", String::as_str);

    let version = match cargo_toml_path(flags.get("cargo")).and_then(|path| {
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        cargo_package_version(&text)
            .ok_or_else(|| format!("{} has no [package] version.", path.display()))
    }) {
        Ok(version) => version,
        Err(message) => {
            eprintln!("[ERROR] {message}");
            return ExitCode::FAILURE;
        }
    };

    match find_changes(since, until) {
        Err(message) => {
            eprintln!("[ERROR] {message}");
            ExitCode::FAILURE
        }
        Ok(changes) if changes.is_empty() => {
            println!("No unreleased changes after {version}.");
            ExitCode::SUCCESS
        }
        Ok(changes) => {
            eprintln!("{}", format_failure(&version, &changes));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(subject: &str, labels: &[&str]) -> Commit {
        Commit {
            sha: "abcdef1234567".into(),
            subject: subject.into(),
            body: String::new(),
            labels: labels.iter().map(|l| l.to_string()).collect(),
        }
    }

    fn subjects(changes: &[Change]) -> Vec<&str> {
        changes.iter().map(|c| c.subject.as_str()).collect()
    }

    #[test]
    fn lists_commits_whose_type_needs_a_release() {
        let changes = unreleased_changes(&[
            commit("feat(cli): add list --json (#18)", &[]),
            commit("docs: update README (#19)", &[]),
            commit("fix: handle 403 (#20)", &[]),
        ]);
        assert_eq!(
            subjects(&changes),
            ["feat(cli): add list --json (#18)", "fix: handle 403 (#20)"]
        );
    }

    #[test]
    fn returns_nothing_for_non_releasing_types_or_no_commits() {
        assert!(
            unreleased_changes(&[commit("ci: add workflow", &[]), commit("chore: tidy", &[])])
                .is_empty()
        );
        assert!(unreleased_changes(&[]).is_empty());
    }

    #[test]
    fn skips_a_commit_whose_pr_has_the_skip_release_label() {
        assert!(unreleased_changes(&[commit("feat: x", &["skip-release"])]).is_empty());
    }

    #[test]
    fn reads_a_breaking_change_footer_from_the_commit_body() {
        let mut breaking = commit("fix: drop flag (#20)", &[]);
        breaking.body = "* fix: drop flag\n\nBREAKING CHANGE: removed --x".into();
        let changes = unreleased_changes(&[breaking]);
        assert!(format_failure("1.2.0", &changes).contains("2.0.0 (major)"));
    }

    #[test]
    fn ignores_subjects_that_are_not_conventional_commits() {
        assert!(unreleased_changes(&[commit("Merge pull request #5 from x/y", &[])]).is_empty());
    }

    #[test]
    fn failure_suggests_the_largest_bump_needed() {
        let changes = unreleased_changes(&[commit("fix: a", &[]), commit("feat: b", &[])]);
        let message = format_failure("1.3.0", &changes);
        assert!(message.contains("abcdef1 feat: b"));
        assert!(message.contains("1.4.0 (minor)"));
    }

    #[test]
    fn failure_suggests_major_for_a_breaking_change() {
        let changes = unreleased_changes(&[commit("feat!: drop flag", &[])]);
        assert!(format_failure("1.3.0", &changes).contains("2.0.0 (major)"));
    }

    #[test]
    fn parses_git_log_records_with_multiline_bodies() {
        let out = "aaa\tfeat: x\tline1\nline2\n\0\nbbb\tfix: y\t\n\0";
        let commits = parse_git_log(out);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].sha, "aaa");
        assert_eq!(commits[0].body, "line1\nline2\n");
        assert_eq!(commits[1].subject, "fix: y");
    }
}
