#![cfg(unix)]

use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const INSTALL_SH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../install.sh");
const RELEASES: &str = "https://github.com/hungnb94/jira-cli/releases";
const RAW: &str = "https://raw.githubusercontent.com/hungnb94/jira-cli";
const UNIX_TARGETS: [&str; 4] = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
];
const TOOLS: [&str; 16] = [
    "sh",
    "mkdir",
    "mktemp",
    "rm",
    "awk",
    "cut",
    "shasum",
    "sha256sum",
    "perl",
    "tar",
    "chmod",
    "cp",
    "mv",
    "cat",
    "gzip",
    "tail",
];
const SKILL_BODY: &str = "---\nname: jira\n---\n";
const SKILL_FILES: [&str; 3] = ["SKILL.md", "reading.md", "writing.md"];

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "{prefix}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn asset_name(target: &str) -> String {
    format!("jira-{target}.tar.gz")
}

fn tar_gz(name: &str, data: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut header = tar::Header::new_ustar();
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_mtime(0);
    header.set_entry_type(tar::EntryType::Regular);
    builder.append_data(&mut header, name, data).unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

fn fixtures(dir: &Path, version: &str, corrupt_sums: bool, empty_sums: bool) {
    fs::create_dir_all(dir).unwrap();
    let jira = format!("#!/bin/sh\necho \"jira {version}\"\n");
    let mut sums = String::new();
    for target in UNIX_TARGETS {
        let name = asset_name(target);
        let archive = tar_gz("jira", jira.as_bytes());
        fs::write(dir.join(&name), &archive).unwrap();
        let hex = if corrupt_sums {
            "0".repeat(64)
        } else {
            Sha256::digest(&archive)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        };
        sums.push_str(&format!("{hex}  {name}\n"));
    }
    fs::write(dir.join("SHA256SUMS"), if empty_sums { "" } else { &sums }).unwrap();
    for file in SKILL_FILES {
        fs::write(dir.join(file), SKILL_BODY).unwrap();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Downloader {
    Curl,
    Wget,
    None,
}

struct Opts<'a> {
    env: Vec<(&'a str, String)>,
    version: &'a str,
    corrupt: bool,
    empty_sums: bool,
    home: Option<PathBuf>,
    in_path: bool,
    downloader: Option<Downloader>,
    fail_copy: bool,
    tty_file: Option<PathBuf>,
    missing_file: Option<&'a str>,
}

impl Default for Opts<'_> {
    fn default() -> Self {
        Opts {
            env: Vec::new(),
            version: "1.2.3",
            corrupt: false,
            empty_sums: false,
            home: None,
            in_path: false,
            downloader: None,
            fail_copy: false,
            tty_file: None,
            missing_file: None,
        }
    }
}

struct Run {
    status: Option<i32>,
    out: String,
    home: PathBuf,
    dir: PathBuf,
    urls: Vec<String>,
    claude_dir: PathBuf,
}

fn run(os: &str, cpu: &str, opts: Opts) -> Run {
    let root = temp_dir("install-sh");
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let files = root.join("files");
    fixtures(&files, opts.version, opts.corrupt, opts.empty_sums);
    if let Some(file) = opts.missing_file {
        fs::remove_file(files.join(file)).unwrap();
    }
    let log = root.join("urls.log");
    executable(
        &bin.join("uname"),
        &format!("#!/bin/sh\ncase \"$1\" in -s) echo {os} ;; -m) echo {cpu} ;; esac\n"),
    );
    let downloader = opts.downloader.unwrap_or(Downloader::Curl);
    if downloader == Downloader::Wget {
        executable(
            &bin.join("wget"),
            &format!(
                "#!/bin/sh
if [ \"$1\" = -S ]; then
  echo \"$4\" >> '{log}'
  printf 'HTTP/1.1 302 Found\\n  Location: {RELEASES}/tag/{version}\\n' >&2
  exit 8
fi
echo \"$3\" >> '{log}'
src='{files}'/${{3##*/}}
[ -f \"$src\" ] || exit 8
cp \"$src\" \"$2\"
",
                log = log.display(),
                files = files.display(),
                version = opts.version
            ),
        );
    }
    if downloader == Downloader::Curl {
        executable(
            &bin.join("curl"),
            &format!(
                "#!/bin/sh
if [ \"$1\" = -sI ]; then
  echo \"$2\" >> '{log}'
  printf 'HTTP/2 302\\r\\nlocation: {RELEASES}/tag/{version}\\r\\n\\r\\n'
  exit 0
fi
out=
while [ $# -gt 1 ]; do
  [ \"$1\" = -o ] && {{ out=$2; shift; }}
  shift
done
echo \"$1\" >> '{log}'
src='{files}'/${{1##*/}}
[ -f \"$src\" ] || exit 22
cp \"$src\" \"$out\"
",
                log = log.display(),
                files = files.display(),
                version = opts.version
            ),
        );
    }
    if opts.fail_copy {
        executable(
            &bin.join("cp"),
            "#!/bin/sh\ncase \"$2\" in\n  *jira.new) echo partial > \"$2\"; exit 1 ;;\nesac\nexec /bin/cp \"$@\"\n",
        );
    }
    let home = opts.home.unwrap_or_else(|| root.join("home"));
    fs::create_dir_all(&home).unwrap();
    let claude_dir = root.join("claude");
    let dir = opts
        .env
        .iter()
        .find(|(key, _)| *key == "JIRA_INSTALL_DIR")
        .map(|(_, value)| PathBuf::from(value))
        .unwrap_or_else(|| home.join(".local").join("bin"));
    let isolated = opts.downloader.is_some();
    if isolated {
        for tool in TOOLS {
            if let Some(found) = ["/usr/bin", "/bin"]
                .iter()
                .map(|d| Path::new(d).join(tool))
                .find(|p| p.exists())
            {
                symlink(found, bin.join(tool)).unwrap();
            }
        }
    }
    let mut path = bin.display().to_string();
    if opts.in_path {
        path.push_str(&format!(":{}", dir.display()));
    }
    if !isolated {
        path.push_str(":/usr/bin:/bin:/usr/sbin:/sbin");
    }
    let tty = opts.tty_file.unwrap_or_else(|| root.join("no-such-tty"));
    let mut command = Command::new("sh");
    command
        .arg(INSTALL_SH)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", path)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .env("JIRA_INSTALL_TTY", tty);
    for (key, value) in &opts.env {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    let urls = fs::read_to_string(&log)
        .map(|text| text.trim().lines().map(String::from).collect())
        .unwrap_or_default();
    Run {
        status: output.status.code(),
        out: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        home,
        dir,
        urls,
        claude_dir,
    }
}

fn version(path: &Path) -> String {
    let output = Command::new(path).output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn skill_path(r: &Run) -> PathBuf {
    r.claude_dir.join("skills").join("jira").join("SKILL.md")
}

fn tty_answering(answer: &str) -> PathBuf {
    let file = temp_dir("install-tty").join("tty");
    fs::write(&file, answer).unwrap();
    file
}

#[test]
fn maps_each_platform_to_its_target_from_the_resolved_latest_tag() {
    let cases = [
        ("Darwin", "arm64", "aarch64-apple-darwin"),
        ("Darwin", "x86_64", "x86_64-apple-darwin"),
        ("Linux", "x86_64", "x86_64-unknown-linux-musl"),
        ("Linux", "aarch64", "aarch64-unknown-linux-musl"),
        ("Linux", "arm64", "aarch64-unknown-linux-musl"),
    ];
    for (os, cpu, target) in cases {
        let r = run(os, cpu, Opts::default());
        assert_eq!(r.status, Some(0), "{os} {cpu}: {}", r.out);
        let mut urls = r.urls.clone();
        urls.sort();
        let mut expected = vec![
            format!("{RELEASES}/latest"),
            format!("{RELEASES}/download/1.2.3/{}", asset_name(target)),
            format!("{RELEASES}/download/1.2.3/SHA256SUMS"),
        ];
        expected.sort();
        assert_eq!(urls, expected, "{os} {cpu}");
        assert_eq!(version(&r.home.join(".local/bin/jira")), "jira 1.2.3");
    }
}

#[test]
fn downloads_the_pinned_jira_version() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![("JIRA_VERSION", "0.5.4".into())],
            version: "0.5.4",
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(
        r.urls
            .iter()
            .all(|u| u.starts_with(&format!("{RELEASES}/download/0.5.4/"))),
        "{:?}",
        r.urls
    );
    assert_eq!(version(&r.dir.join("jira")), "jira 0.5.4");
}

#[test]
fn installs_into_jira_install_dir() {
    let dir = temp_dir("install-dir").join("tools");
    let r = run(
        "Darwin",
        "arm64",
        Opts {
            env: vec![("JIRA_INSTALL_DIR", dir.display().to_string())],
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert_eq!(version(&dir.join("jira")), "jira 1.2.3");
    assert!(!r.home.join(".local/bin/jira").exists());
}

#[test]
fn refuses_a_checksum_mismatch_and_leaves_the_install_dir_untouched() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            corrupt: true,
            ..Opts::default()
        },
    );
    assert_ne!(r.status, Some(0));
    assert!(r.out.to_lowercase().contains("checksum"), "{}", r.out);
    assert!(!r.dir.join("jira").exists());
}

#[test]
fn refuses_a_sha256sums_without_a_line_for_the_asset() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            empty_sums: true,
            ..Opts::default()
        },
    );
    assert_ne!(r.status, Some(0));
    assert!(r.out.contains("SHA256SUMS has no line"), "{}", r.out);
    assert!(!r.dir.join("jira").exists());
}

#[test]
fn downloads_with_wget_when_curl_is_missing() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            downloader: Some(Downloader::Wget),
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert_eq!(r.urls.len(), 3, "{:?}", r.urls);
    assert_eq!(version(&r.dir.join("jira")), "jira 1.2.3");
}

#[test]
fn fails_with_a_message_when_neither_curl_nor_wget_exists() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            downloader: Some(Downloader::None),
            ..Opts::default()
        },
    );
    assert_ne!(r.status, Some(0));
    assert!(r.out.contains("need curl or wget"), "{}", r.out);
    assert!(!r.dir.join("jira").exists());
}

#[test]
fn removes_its_temp_dir_when_the_install_fails() {
    let tmp = temp_dir("install-tmp");
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            corrupt: true,
            env: vec![("TMPDIR", tmp.display().to_string())],
            ..Opts::default()
        },
    );
    assert_ne!(r.status, Some(0));
    assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
}

#[test]
fn removes_the_partial_jira_new_when_copying_into_the_install_dir_fails() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            fail_copy: true,
            ..Opts::default()
        },
    );
    assert_ne!(r.status, Some(0));
    assert!(r.out.contains("could not install"), "{}", r.out);
    assert!(!r.dir.join("jira.new").exists());
    assert!(!r.dir.join("jira").exists());
}

#[test]
fn names_the_os_and_cpu_when_the_platform_is_unsupported() {
    let r = run("FreeBSD", "riscv64", Opts::default());
    assert_ne!(r.status, Some(0));
    assert!(r.out.contains("FreeBSD"), "{}", r.out);
    assert!(r.out.contains("riscv64"), "{}", r.out);
    assert!(!r.dir.exists());
}

#[test]
fn replaces_an_existing_binary_on_rerun() {
    let first = run(
        "Linux",
        "x86_64",
        Opts {
            version: "1.0.0",
            ..Opts::default()
        },
    );
    assert_eq!(first.status, Some(0), "{}", first.out);
    let second = run(
        "Linux",
        "x86_64",
        Opts {
            version: "2.0.0",
            home: Some(first.home.clone()),
            ..Opts::default()
        },
    );
    assert_eq!(second.status, Some(0), "{}", second.out);
    assert_eq!(version(&first.dir.join("jira")), "jira 2.0.0");
}

#[test]
fn prints_a_path_hint_only_when_the_install_dir_is_not_on_path() {
    assert!(
        run("Linux", "x86_64", Opts::default())
            .out
            .contains("export PATH=")
    );
    let on_path = run(
        "Linux",
        "x86_64",
        Opts {
            in_path: true,
            ..Opts::default()
        },
    );
    assert!(!on_path.out.contains("export PATH="));
}

#[test]
fn case_arms_cover_exactly_the_non_windows_release_targets() {
    let script = fs::read_to_string(INSTALL_SH).unwrap();
    let arms: BTreeSet<&str> = script
        .lines()
        .filter_map(|line| line.split_once(") echo "))
        .filter_map(|(_, rest)| rest.strip_suffix(" ;;"))
        .map(str::trim)
        .collect();
    let targets: BTreeSet<&str> = UNIX_TARGETS.into_iter().collect();
    assert_eq!(arms, targets);
}

#[test]
fn jira_install_skill_1_installs_the_skill_for_the_installed_tag_without_asking() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![("JIRA_INSTALL_SKILL", "1".into())],
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert_eq!(fs::read_to_string(skill_path(&r)).unwrap(), SKILL_BODY);
    assert!(
        r.urls
            .contains(&format!("{RAW}/1.2.3/skills/jira/SKILL.md")),
        "{:?}",
        r.urls
    );
    assert!(!r.out.contains("[y/N]"));
}

#[test]
fn jira_install_skill_1_uses_the_pinned_jira_version_as_the_tag() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![
                ("JIRA_INSTALL_SKILL", "1".into()),
                ("JIRA_VERSION", "0.5.4".into()),
            ],
            version: "0.5.4",
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(
        r.urls
            .contains(&format!("{RAW}/0.5.4/skills/jira/SKILL.md")),
        "{:?}",
        r.urls
    );
    assert!(skill_path(&r).exists());
}

#[test]
fn jira_install_skill_0_skips_the_skill_without_asking() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![("JIRA_INSTALL_SKILL", "0".into())],
            tty_file: Some(tty_answering("y\n")),
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(!skill_path(&r).exists());
    assert!(!r.out.contains("[y/N]"));
}

#[test]
fn without_a_tty_the_skill_is_skipped_and_nothing_is_asked() {
    let r = run("Linux", "x86_64", Opts::default());
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(!skill_path(&r).exists());
    assert!(!r.out.contains("[y/N]"));
    assert_eq!(r.urls.len(), 3, "{:?}", r.urls);
}

#[test]
fn a_tty_answer_y_installs_the_skill() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            tty_file: Some(tty_answering("y\n")),
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(
        r.out
            .contains("Cài agent skill jira cho Claude Code? [y/N]")
    );
    assert_eq!(fs::read_to_string(skill_path(&r)).unwrap(), SKILL_BODY);
}

#[test]
fn a_tty_answer_n_skips_the_skill_and_prints_the_npx_command() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            tty_file: Some(tty_answering("n\n")),
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(r.out.contains("[y/N]"));
    assert!(
        r.out
            .contains("npx skills add hungnb94/jira-cli --skill jira"),
        "{}",
        r.out
    );
    assert!(!skill_path(&r).exists());
}

#[test]
fn an_empty_tty_answer_skips_the_skill() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            tty_file: Some(tty_answering("\n")),
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    assert!(!skill_path(&r).exists());
    assert!(r.out.contains("npx skills add"));
}

#[test]
fn the_skill_and_the_binary_come_from_the_same_tag_resolved_once() {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![("JIRA_INSTALL_SKILL", "1".into())],
            version: "4.5.6",
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    let lookups = r
        .urls
        .iter()
        .filter(|u| *u == &format!("{RELEASES}/latest"));
    assert_eq!(lookups.count(), 1, "{:?}", r.urls);
    assert!(
        r.urls.iter().all(|u| !u.contains("/latest/download/")),
        "{:?}",
        r.urls
    );
    assert!(
        r.urls.contains(&format!(
            "{RELEASES}/download/4.5.6/{}",
            asset_name("x86_64-unknown-linux-musl")
        )),
        "{:?}",
        r.urls
    );
    assert!(
        r.urls
            .contains(&format!("{RAW}/4.5.6/skills/jira/SKILL.md")),
        "{:?}",
        r.urls
    );
    assert_eq!(version(&r.dir.join("jira")), "jira 4.5.6");
}

/// A Claude directory that still holds the skill of `jat`.
fn claude_with_old_skill() -> PathBuf {
    let claude = temp_dir("install-claude");
    let old = claude.join("skills").join("jira-attachments");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("SKILL.md"), "old").unwrap();
    claude
}

fn install_over(claude: &Path, skill: &str, missing_file: Option<&str>) -> Run {
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            env: vec![
                ("JIRA_INSTALL_SKILL", skill.into()),
                ("CLAUDE_CONFIG_DIR", claude.display().to_string()),
            ],
            missing_file,
            ..Opts::default()
        },
    );
    assert_eq!(r.status, Some(0), "{}", r.out);
    r
}

#[test]
fn installing_the_skill_adds_every_file_and_removes_the_old_skill() {
    let claude = claude_with_old_skill();
    install_over(&claude, "1", None);
    for file in SKILL_FILES {
        let installed = claude.join("skills/jira").join(file);
        assert_eq!(fs::read_to_string(installed).unwrap(), SKILL_BODY, "{file}");
    }
    assert!(!claude.join("skills/jira-attachments").exists());
}

#[test]
fn the_old_skill_stays_when_the_new_one_is_not_installed() {
    for (skill, missing_file) in [("0", None), ("1", Some("writing.md"))] {
        let claude = claude_with_old_skill();
        install_over(&claude, skill, missing_file);
        assert!(claude.join("skills/jira-attachments/SKILL.md").exists());
        assert!(!claude.join("skills/jira").exists());
    }
}

#[test]
fn a_symlinked_old_skill_loses_only_the_link() {
    let claude = temp_dir("install-claude");
    let target = temp_dir("install-skill-target");
    fs::write(target.join("SKILL.md"), "old").unwrap();
    fs::create_dir_all(claude.join("skills")).unwrap();
    let link = claude.join("skills/jira-attachments");
    symlink(&target, &link).unwrap();
    install_over(&claude, "1", None);
    assert!(fs::symlink_metadata(&link).is_err());
    assert!(target.join("SKILL.md").exists());
}

#[test]
fn an_old_jat_binary_is_pointed_out_and_left_alone() {
    let home = temp_dir("install-home");
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    executable(&bin.join("jat"), "#!/bin/sh\n");
    let r = run(
        "Linux",
        "x86_64",
        Opts {
            home: Some(home),
            ..Opts::default()
        },
    );
    let jat = bin.join("jat");
    let hint = format!(
        "the old jat binary is still at {0}; remove it with: rm \"{0}\"",
        jat.display()
    );
    assert!(r.out.contains(&hint), "{}", r.out);
    assert!(jat.exists());
}

#[test]
fn nothing_is_said_about_jat_when_there_is_none() {
    let r = run("Linux", "x86_64", Opts::default());
    assert!(!r.out.contains("old jat binary"), "{}", r.out);
}
