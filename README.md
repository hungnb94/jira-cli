# jira — Jira Cloud from the terminal

Read, search and change Jira Cloud work items, comments, worklogs, links and attachments without exposing the API token. A standalone Rust binary for macOS, Windows and Linux, built so that an AI agent can use Jira through a CLI instead of an MCP server.

It shares the name `jira` with [ankitpokhrel/jira-cli](https://github.com/ankitpokhrel/jira-cli), which is a different tool. If both are installed, the one first on your `PATH` wins: check with `command -v jira`, or install this one elsewhere with `JIRA_INSTALL_DIR`.

## Security model

- The token is never written to an env var or argv, and never into a file in the project. Where it lives depends on the OS:

  | OS | Store | Silent read? |
  |---|---|---|
  | macOS | Keychain item `jira-api-token` | No by default: the item trusts no application (`-T ""`), so every read shows a macOS dialog. `--allow-silent-read` removes the dialog, but then any process that runs `security` can read the token. |
  | Windows | `token.dpapi.json` in the jira config directory, encrypted with DPAPI for the current Windows user | Yes: any program running as your user can decrypt it. |
  | Linux | Secret Service keyring (GNOME Keyring, KWallet …) through `secret-tool` | Yes, once the keyring is unlocked. |
  | Linux without a keyring (servers, WSL, no `libsecret-tools`) | `token.json` in the jira config directory, plaintext, mode `0600` in a `0700` directory | Yes. Login warns when it falls back to this file. |

  Only macOS can stop an AI agent or script from reading the token without you. On Windows and Linux, `--allow-silent-read` is accepted but changes nothing, and login always prints a warning.
- Login records the store it used in the config, and every later command reads only from that store. `jira auth status` shows the store and whether reads are silent.
- The `Authorization` header is sent only to the API origin. API requests follow no redirect. The redirect of an attachment download to the signed media URL is followed by hand, restricted to HTTPS `*.atlassian.net` / `*.atlassian.com`, and goes without credentials.
- Downloads go to `0600` files (the output directory is created as `0700`; an existing `--out` directory keeps its own permissions). Names are sanitised (no traversal), existing files are never overwritten, and size is capped (`--max-size`, default 200 MB).
- Uploads go in one `multipart/form-data` request to the API origin only, with redirects refused. Every path is checked (it must exist and be a regular file, at most 60 per command) before anything is sent, and files are streamed from disk.
- Text from Jira cannot send control characters to the terminal.
- Error messages never include the token or signed query strings.

## Setup

On macOS or Linux, install the standalone binary:

```bash
curl -fsSL https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh | sh
jira auth login --site your-site.atlassian.net --email you@company.com
```

`install.sh` picks the asset for your OS and CPU, checks it against `SHA256SUMS`, and installs `jira` to `~/.local/bin` without sudo. It prints a hint when that directory is not on your `PATH`. Run it again to upgrade.

- `JIRA_INSTALL_DIR=/some/dir` installs somewhere else: `curl -fsSL .../install.sh | JIRA_INSTALL_DIR=~/bin sh`.
- `JIRA_VERSION=1.0.0` installs that release instead of the latest.
- To uninstall, delete the binary: `rm ~/.local/bin/jira` (or `$JIRA_INSTALL_DIR/jira`).

To read the script before running it:

```bash
curl -fsSLO https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh
less install.sh
sh install.sh
```

The script checks only the SHA-256 sum. To also check the build provenance, download the asset and run `gh attestation verify <asset> --repo hungnb94/jira-cli` (see below).

### Moving from `jat`

`jira` 1.0.0 replaces `jat`. Install it as above; you do not need to log in again.

- The first command that needs the login (`auth status`, `auth logout`, `site list` or any Jira call) moves your `jat` token and config to `jira` and prints `moved your jat login to jira`. macOS may ask you once to allow reading the old Keychain item. If anything fails, the `jat` login stays as it was and the message gives the `jira auth login` command. `--dry-run`, `--help`, `--version` and `update` move nothing.
- `list`, `get` and `upload` moved under `attachment`: `jira attachment list PROJ-123`.
- `JAT_CONFIG`, `JAT_INSTALL_DIR`, `JAT_VERSION` and `JAT_INSTALL_SKILL` are now `JIRA_CONFIG`, `JIRA_INSTALL_DIR`, `JIRA_VERSION` and `JIRA_INSTALL_SKILL`.
- `install.sh` leaves the old binary in place and prints the command that removes it. `jat update` cannot upgrade to `jira` and fails with HTTP 404.
- If you ran `jira auth login` before any other command, nothing is moved and the old login stays. Remove it by hand: delete the `jat` config directory (`~/.config/jat`) and, on macOS, `security delete-generic-password -s jat-jira-token`; on Linux with a keyring, `secret-tool clear service jat-jira-token account <email>`.

### Prebuilt binaries

Each GitHub Release ships a standalone build of `jira` under fixed names, so `releases/latest/download/<asset>` always points at the newest one:

| Platform | Asset |
|---|---|
| macOS (Apple silicon) | `jira-aarch64-apple-darwin.tar.gz` |
| macOS (Intel) | `jira-x86_64-apple-darwin.tar.gz` |
| Linux x86_64 (static, musl) | `jira-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 (static, musl) | `jira-aarch64-unknown-linux-musl.tar.gz` |
| Windows x86_64 | `jira-x86_64-pc-windows-msvc.zip` |

Each archive holds one `jira` (`jira.exe` on Windows) at its root. Download it with `SHA256SUMS`, check both, then unpack:

```bash
asset=jira-x86_64-unknown-linux-musl.tar.gz
base=https://github.com/hungnb94/jira-cli/releases/latest/download
curl -fLO "$base/$asset" -fLO "$base/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS   # macOS: shasum -a 256 -c --ignore-missing SHA256SUMS
gh attestation verify "$asset" --repo hungnb94/jira-cli
tar -xzf "$asset" && install -m 755 jira ~/.local/bin/jira
```

The jira config directory is `$XDG_CONFIG_HOME/jira/` or `~/.config/jira/`. `JIRA_CONFIG` moves only `config.json`; token files always stay in the jira config directory, so they never end up in a project folder. On Linux, install `secret-tool` first (`libsecret-tools` on Debian/Ubuntu) to keep the token in the keyring instead of a file.

### API token

Prefer a scoped token with an expiry date:

1. Open https://id.atlassian.com/manage-profile/security/api-tokens and choose **Create API token with scopes**.
2. Give it a name and an expiry date, and pick **Jira** as the app.
3. Pick the scopes for the commands you need:

   | Commands | Scopes |
   |---|---|
   | reading: `issue get/search`, `transition list`, `link types/remote`, `project`, `user`, `attachment list/get` | `read:jira-work`, `read:jira-user` |
   | changing: `issue create/edit`, `transition run`, `comment`, `worklog`, `link add`, `attachment upload` | also `write:jira-work` |

4. Copy the token and run `jira auth login`. To add scopes later, create a new token and log in again; the old one is replaced.

Login checks the site URL first and falls back to the `api.atlassian.com` gateway that scoped tokens require. Through the gateway, a token without the scope for a call gets **HTTP 401**, not 403, so a read-only token can read but every write fails with 401. Each command also needs the matching project permission, for example *Browse Projects* and *Create attachments* to upload.

### Agent skill

The `jira` skill teaches Claude Code, Cursor, Codex and other agents to use `jira` without touching the token, and to change Jira only when you ask. `install.sh` asks whether to install it for Claude Code (set `JIRA_INSTALL_SKILL=1` to install without asking, `0` to skip); installing it removes the old `jira-attachments` skill. To install it for other agents, or to remove it, use [skills.sh](https://skills.sh) (optional, needs Node 22.20+):

```bash
npx skills add hungnb94/jira-cli --skill jira      # asks which agents; add -g -a claude-code -y to skip the questions
npx skills remove jira
```

## Usage

`jira --help` lists the groups; `jira <group> --help` prints the syntax of each command.

```bash
jira issue get PROJ-123                                  # key, id or ARI
jira issue get PROJ-123 --fields summary,comment
jira issue search 'project = PROJ ORDER BY updated DESC' --limit 20
jira issue create --project PROJ --type Bug --summary "Crash on start" --body-file steps.md
jira issue edit PROJ-123 --summary "New title"
jira transition list PROJ-123
jira transition run PROJ-123 31
jira comment add PROJ-123 --body "Fixed in build 42"
jira worklog add PROJ-123 --time 2h --started 2026-12-28T09:00+07:00
jira link add --type Blocks --inward PROJ-2 --outward PROJ-1   # PROJ-1 is blocked by PROJ-2
jira attachment list PROJ-123
jira attachment get PROJ-123 --filter mp4 --out ~/Downloads/PROJ-123 --json
jira attachment upload PROJ-123 crash.log screen.png
jira update                                              # install the latest release
jira --version                                           # installed version, e.g. 1.0.0
```

- **Output** is compact text with rich text as Markdown. `--json` prints JSON; add `--adf` to keep Atlassian Document Format. ADF content that Markdown cannot express prints as a note such as `[image: login.png]`, with a warning to use `--json --adf` before editing it.
- **Input**: `--body <text>`, `--body-file <file>` or `--body-file -` take Markdown, or ADF with `--adf`. `--fields-json`, `--update-json` and `--history-json` take a JSON object from a file or `-`.
- **Writes** run at once and there is no undo. `--dry-run` prints what would be sent, without a login or a request.
- **Restricted entries**: when editing a restricted comment or worklog with `comment edit` or `worklog edit`, pass `--visibility` again. Leaving it out may remove the restriction.
- **Network**: connecting and waiting for an answer are limited to 30 seconds. A read is retried once on a network error, 429 or 503. A write is never sent twice; when its answer is lost the message says `the change may have been applied; check first`.
- **Exit codes**: 0 done, 1 failed, 2 wrong command line. Parse errors of `auth`, `attachment` and `update` exit 1.

### From the Atlassian MCP server

| MCP tool | `jira` command |
|---|---|
| `getJiraIssue`, `fetch` (issue ARI) | `issue get <KEY\|ID\|ARI>` |
| `searchJiraIssuesUsingJql` | `issue search <JQL>` (`--count`, `--with-total`) |
| `createJiraIssue` | `issue create` |
| `editJiraIssue` | `issue edit <KEY>` |
| `getTransitionsForJiraIssue` | `transition list <KEY>` |
| `transitionJiraIssue` | `transition run <KEY> <ID>` |
| `addCommentToJiraIssue` | `comment add <KEY>`, `comment edit <KEY> <ID>` |
| `addWorklogToJiraIssue` | `worklog add <KEY>`, `worklog edit <KEY> <ID>` |
| `createIssueLink` | `link add` |
| `getIssueLinkTypes` | `link types` |
| `getJiraIssueRemoteIssueLinks` | `link remote <KEY>` |
| `getVisibleJiraProjects` | `project list` |
| `getJiraProjectIssueTypesMetadata` | `project types <PROJECT>` |
| `getJiraIssueTypeMetaWithFields` | `project fields <PROJECT> <TYPE_ID>` |
| `lookupJiraAccountId` | `user search <text>` |
| `atlassianUserInfo` | `user me` |
| `getAccessibleAtlassianResources` | `site list` (the logged in site only) |

Confluence, Compass, Rovo search and Teamwork Graph tools have no command.

### Updating

`jira update` replaces the `jira` binary (from `install.sh` or the prebuilt archives) with the latest GitHub Release, after checking its SHA-256 against `SHA256SUMS`.

```bash
jira update                  # install the latest release
jira update --check          # only look; exit 0 = up to date, 10 = update available, 1 = error
jira update 1.0.0            # install a specific version
jira update 1.0.0 --force    # needed to go to a lower version than the installed one
```

## Contributing

- PR titles follow Conventional Commits (`feat:`, `fix:`, `docs:` …); CI checks this.
- A PR that changes behaviour bumps `version` in `rust/Cargo.toml` itself (`feat` → minor, `fix`/`perf`/`refactor`/`revert` → patch, `!` or `BREAKING CHANGE` → major), then runs `cargo build` in `rust/` so `Cargo.lock` follows. `docs`/`chore`/`ci`/`test`/`style`/`build` PRs, or PRs labelled `skip-release`, keep it. The Version Check workflow (`cargo xtask version-check`) writes the suggested bump to its job summary and fails when the bump is wrong.
- CI runs on Ubuntu, macOS and Windows with only the Rust toolchain, and scans for secrets with Gitleaks. Branch protection requires the `CI result` job, which passes only when every platform passed. macOS jobs use Intel runners, because GitHub often has no Apple silicon runner free. The release build runs after a merge, not on PRs. Every credential store is tested through a fake command runner, so no runner needs a real Keychain, keyring or Windows.
- Merging to `main` tags the `rust/Cargo.toml` version as `<version>` (no `v` prefix) when that tag does not exist yet, and creates a GitHub Release. The Release workflow then calls `release-assets.yml`, which builds the binary for the five targets above from the release commit and uploads the archives, `SHA256SUMS` and build provenance attestations to that Release only. The Apple silicon binary is cross-built on Intel, where only its architecture and signature can be checked; `apple-silicon-check.yml` installs and runs it after each release and daily. Archives that built are uploaded even when another target fails, and `SHA256SUMS` lists the archives on the Release. The last job fails the run and lists every missing asset in the job summary.
- `release-assets-repair.yml` runs daily and checks the latest Release (the one `install.sh` and `jira update` download); it builds and uploads only what is missing, from the commit of its tag. It never tags or creates a Release.
- To fix a release by hand: `gh run rerun <id> --failed` retries only the failed jobs of a run, and `gh workflow run release-assets-repair.yml` repairs the latest Release at once. Run the Release workflow by hand to retry a release that failed before its Release existed.

### Development

The source lives in `rust/`.

```bash
cd rust
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked   # includes the contract tests (tests/contract.rs) and the xtask tests
cargo build --release --locked # rust/target/release/jira (jira.exe on Windows)
cargo xtask version-check      # also: release-guard, package (see rust/xtask)
```

- `rust/tests/contract.rs` runs the CLI as a black box against the built binary as part of `cargo test`.
- `rust/tests/keychain_real.rs` checks on macOS that a token stored by `jira` reads back through `security find-generic-password ... -w` and that `jira` reads an item stored that way. It uses the real login Keychain, so it is ignored by default; run it by hand with `cargo test --test keychain_real -- --ignored`. It creates and then deletes `jat-smoke-*@example.com` items and stores them with silent read, so no Keychain prompt appears.
- Dependency policy: use `std` first. Allowed crates are `serde` (with `derive`) and `serde_json` for JSON; they pull in `itoa`, `memchr`, `proc-macro2`, `quote`, `serde_core`, `serde_derive`, `syn`, `unicode-ident` and `zmij` (see `rust/Cargo.lock`). HTTP uses `ureq` (default features off, only `rustls`): a blocking client with no async runtime, so `auth login` can verify the token over TLS without OpenSSL on any OS. Its `rustls` feature brings `rustls` with the `aws-lc-rs` crypto provider (the provider rustls recommends; `ring` is deprecated there) and `webpki-roots` for the CA list, plus `base64`, `http`, `httparse`, `log`, `percent-encoding`, `ureq-proto`, `utf8-zero` and their own small dependencies (see `rust/Cargo.lock`). `aws-lc-sys` compiles C during the build, so building needs a C compiler (Xcode command line tools, `build-essential`, or MSVC). `ureq` also has the `gzip` feature, because Jira compresses its large JSON answers and unpacking them saves transfer time; it brings `flate2` with `zlib-rs`. `pulldown-cmark` (default features off) converts Markdown to ADF, since nested lists and tables are not safe to parse by hand; it brings `bitflags`, `memchr` and `unicase`. Any other crate needs a reason in the PR, few transitive dependencies and active maintenance, and the updated `Cargo.lock` is committed with it.
