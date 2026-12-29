use std::fs;
use std::path::Path;

fn workflow(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows")
        .join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

fn job<'a>(text: &'a str, name: &str) -> &'a str {
    let header = format!("\n  {name}:\n");
    let start = text
        .find(&header)
        .unwrap_or_else(|| panic!("job {name} not found"))
        + header.len();
    let rest = &text[start..];
    let is_job_header = |line: &str| {
        line.starts_with("  ") && !line.starts_with("   ") && line.trim_end().ends_with(':')
    };
    let mut end = rest.len();
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if is_job_header(line) {
            end = offset;
            break;
        }
        offset += line.len();
    }
    &rest[..end]
}

#[test]
fn release_assets_is_a_reusable_workflow_taking_tag_and_sha() {
    let text = workflow("release-assets.yml");
    assert!(text.contains("\non:\n  workflow_call:"));
    for input in ["tag", "sha"] {
        let block = text.split(&format!("      {input}:\n")).nth(1).unwrap();
        assert!(block.contains("required: true"), "{input} must be required");
    }
}

#[test]
fn verify_assets_always_runs_and_fails_on_missing_assets() {
    let text = workflow("release-assets.yml");
    let verify = job(&text, "verify-assets");
    assert!(verify.contains("if: ${{ always()"));
    assert!(verify.contains("exit 1"));
}

#[test]
fn publish_assets_runs_after_a_failed_build_leg() {
    let text = workflow("release-assets.yml");
    let publish = job(&text, "publish-assets");
    assert!(publish.contains("if: ${{ !cancelled()"));
    assert!(!publish.contains("needs.build.result == 'success'"));
}

#[test]
fn release_download_happens_only_after_finding_jira_assets_there() {
    let text = workflow("release-assets.yml");
    let publish = job(&text, "publish-assets");
    let guard = publish.find("grep -q '^jira-'").expect("guard missing");
    let download = publish
        .find("gh release download")
        .expect("download missing");
    assert!(download > guard);
    assert!(publish.contains("shopt -s nullglob"));
}

#[test]
fn publish_assets_serializes_uploads_per_tag_without_cancelling() {
    let text = workflow("release-assets.yml");
    let publish = job(&text, "publish-assets");
    assert!(
        publish
            .contains("group: release-assets-${{ inputs.tag }}\n      cancel-in-progress: false")
    );
}

#[test]
fn every_release_upload_and_download_targets_the_input_tag() {
    let text = workflow("release-assets.yml");
    let commands: Vec<&str> = text
        .lines()
        .filter_map(|line| {
            let at = line
                .find("gh release upload ")
                .or_else(|| line.find("gh release download "))?;
            Some(&line[at..])
        })
        .collect();
    assert!(commands.len() >= 2);
    for command in commands {
        let target = command.splitn(4, ' ').nth(3).unwrap_or("");
        assert!(
            target.starts_with("\"${TAG}\""),
            "does not target \"${{TAG}}\": {command}"
        );
    }
    assert!(text.contains("TAG: ${{ inputs.tag }}"));
}

#[test]
fn release_calls_release_assets_and_has_no_build_job_of_its_own() {
    let text = workflow("release.yml");
    assert!(text.contains("uses: ./.github/workflows/release-assets.yml"));
    assert!(!text.contains("\n  build:"));
}

#[test]
fn repair_runs_on_a_schedule_and_by_hand() {
    let text = workflow("release-assets-repair.yml");
    assert!(text.contains("\n  schedule:\n    - cron:"));
    assert!(text.contains("\n  workflow_dispatch:"));
}

#[test]
fn repair_targets_the_latest_release_and_calls_release_assets() {
    let text = workflow("release-assets-repair.yml");
    assert!(text.contains("gh release view --repo \"${GITHUB_REPOSITORY}\" --json tagName"));
    assert!(text.contains("uses: ./.github/workflows/release-assets.yml"));
}

#[test]
fn repair_does_not_share_the_release_concurrency_group() {
    let text = workflow("release-assets-repair.yml");
    assert!(text.contains("\nconcurrency:\n  group: release-assets-repair\n"));
    assert!(!text.lines().any(|line| line.trim() == "group: release"));
}

#[test]
fn repair_never_tags_creates_a_release_or_runs_the_release_guard() {
    let text = workflow("release-assets-repair.yml");
    for forbidden in [
        "release-guard",
        "git tag",
        "action-gh-release",
        "gh release create",
    ] {
        assert!(!text.contains(forbidden), "contains {forbidden}");
    }
}

#[test]
fn no_workflow_uses_node_or_npm() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github");
    for name in [
        "workflows/ci.yml",
        "workflows/release.yml",
        "workflows/release-assets.yml",
        "workflows/release-assets-repair.yml",
        "workflows/version-check.yml",
        "dependabot.yml",
    ] {
        let text = fs::read_to_string(dir.join(name)).unwrap();
        for forbidden in ["setup-node", "npm ", "package.json", ".mjs"] {
            assert!(!text.contains(forbidden), "{name} contains {forbidden}");
        }
    }
}

#[test]
fn ci_installs_the_latest_release_only_when_it_has_jira_assets() {
    let text = workflow("ci.yml");
    let rust = job(&text, "rust");
    let lint = rust.find("shellcheck -s sh install.sh");
    let install = rust.find("uses: ./.github/actions/check-install");
    assert!(lint.expect("lint missing") < install.expect("install check missing"));
    let action = workflow("../actions/check-install/action.yml");
    assert!(action.contains(r#"any(startswith("jira-"))"#));
    let condition = "if: steps.release.outputs.has_jira == 'true'";
    assert_eq!(action.matches(condition).count(), 2);
}

#[test]
fn required_and_release_jobs_avoid_the_scarce_apple_silicon_runners() {
    for name in ["ci.yml", "release.yml", "release-assets.yml"] {
        let text = workflow(name);
        for scarce in ["macos-latest", "macos-15\n", "macos-26\n"] {
            assert!(!text.contains(scarce), "{name} uses {}", scarce.trim());
        }
    }
}

#[test]
fn ci_asks_for_one_macos_runner_per_run() {
    assert_eq!(workflow("ci.yml").matches("macos-").count(), 1);
}

#[test]
fn ci_result_fails_unless_every_platform_passed() {
    let text = workflow("ci.yml");
    let result = job(&text, "result");
    assert!(result.contains("name: CI result\n"));
    assert!(result.contains("if: always()"));
    assert!(result.contains("needs: rust\n"));
    assert!(result.contains(r#"test "${{ needs.rust.result }}" = success"#));
}

#[test]
fn ci_builds_the_release_binary_only_after_a_merge() {
    let text = workflow("ci.yml");
    let step = text
        .split("- name: Build the release binary\n")
        .nth(1)
        .unwrap();
    assert!(
        step.trim_start()
            .starts_with("if: github.event_name == 'push'\n")
    );
}

#[test]
fn only_ci_restores_a_build_cache() {
    assert!(workflow("ci.yml").contains("Swatinem/rust-cache@"));
    for name in ["release.yml", "release-assets.yml"] {
        let text = workflow(name);
        assert!(!text.contains("cache@"), "{name} restores a cache");
    }
}

#[test]
fn the_cross_built_apple_silicon_binary_is_checked_before_packaging() {
    let text = workflow("release-assets.yml");
    let build = job(&text, "build");
    let arch = build.find("lipo -archs").expect("arch check missing");
    let signature = build
        .find("codesign --verify")
        .expect("signature check missing");
    let pack = build.find("package pack").expect("packaging missing");
    assert!(arch < pack && signature < pack);
}

#[test]
fn the_apple_silicon_check_runs_apart_from_ci_and_release() {
    let text = workflow("apple-silicon-check.yml");
    assert!(text.contains("runs-on: macos-latest"));
    assert!(text.contains("uses: ./.github/actions/check-install"));
    for name in ["ci.yml", "release.yml", "release-assets.yml"] {
        assert!(!workflow(name).contains("uses: ./.github/workflows/apple-silicon-check.yml"));
    }
}
