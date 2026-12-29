# jat — Jira ATtachments

Download and upload Jira Cloud attachments without exposing the API token. A standalone Rust binary for macOS, Windows and Linux.

## Security model

- The token is never written to an env var or argv, and never into a file in the project. Where it lives depends on the OS:

  | OS | Store | Silent read? |
  |---|---|---|
  | macOS | Keychain item `jat-jira-token` | No by default: the item trusts no application (`-T ""`), so every read shows a macOS dialog. `--allow-silent-read` removes the dialog, but then any process that runs `security` can read the token. |
  | Windows | `token.dpapi.json` in the jat config directory, encrypted with DPAPI for the current Windows user | Yes: any program running as your user can decrypt it. |
  | Linux | Secret Service keyring (GNOME Keyring, KWallet …) through `secret-tool` | Yes, once the keyring is unlocked. |
  | Linux without a keyring (servers, WSL, no `libsecret-tools`) | `token.json` in the jat config directory, plaintext, mode `0600` in a `0700` directory | Yes. Login warns when it falls back to this file. |

  Only macOS can stop an AI agent or script from reading the token without you. On Windows and Linux, `--allow-silent-read` is accepted but changes nothing, and login always prints a warning.
- Login records the store it used in the config, and every later command reads only from that store. `jat auth status` shows the store and whether reads are silent.
- The `Authorization` header is sent only to the API origin. The redirect to the signed media URL is followed by hand, restricted to HTTPS `*.atlassian.net` / `*.atlassian.com`, and goes without credentials.
- Downloads go to `0600` files (the output directory is created as `0700`; an existing `--out` directory keeps its own permissions). Names are sanitised (no traversal), existing files are never overwritten, and size is capped (`--max-size`, default 200 MB).
- Uploads go in one `multipart/form-data` request to the API origin only, with redirects refused. Every path is checked (it must exist and be a regular file, at most 60 per command) before anything is sent, and files are streamed from disk.
- Error messages never include the token or signed query strings.

## Setup

On macOS or Linux, install the standalone binary:

```bash
curl -fsSL https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh | sh
jat auth login --site your-site.atlassian.net --email you@company.com
```

`install.sh` picks the asset for your OS and CPU, checks it against `SHA256SUMS`, and installs `jat` to `~/.local/bin` without sudo. It prints a hint when that directory is not on your `PATH`. Run it again to upgrade.

- `JAT_INSTALL_DIR=/some/dir` installs somewhere else: `curl -fsSL .../install.sh | JAT_INSTALL_DIR=~/bin sh`.
- `JAT_VERSION=0.5.4` installs that release instead of the latest.
- To uninstall, delete the binary: `rm ~/.local/bin/jat` (or `$JAT_INSTALL_DIR/jat`).

To read the script before running it:

```bash
curl -fsSLO https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh
less install.sh
sh install.sh
```

The script checks only the SHA-256 sum. To also check the build provenance, download the asset and run `gh attestation verify <asset> --repo hungnb94/jira-cli` (see below).

### Prebuilt binaries

Each GitHub Release ships a standalone build of `jat` under fixed names, so `releases/latest/download/<asset>` always points at the newest one:

| Platform | Asset |
|---|---|
| macOS (Apple silicon) | `jat-aarch64-apple-darwin.tar.gz` |
| macOS (Intel) | `jat-x86_64-apple-darwin.tar.gz` |
| Linux x86_64 (static, musl) | `jat-x86_64-unknown-linux-musl.tar.gz` |
| Linux arm64 (static, musl) | `jat-aarch64-unknown-linux-musl.tar.gz` |
| Windows x86_64 | `jat-x86_64-pc-windows-msvc.zip` |

Each archive holds one `jat` (`jat.exe` on Windows) at its root. Download it with `SHA256SUMS`, check both, then unpack:

```bash
asset=jat-x86_64-unknown-linux-musl.tar.gz
base=https://github.com/hungnb94/jira-cli/releases/latest/download
curl -fLO "$base/$asset" -fLO "$base/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS   # macOS: shasum -a 256 -c --ignore-missing SHA256SUMS
gh attestation verify "$asset" --repo hungnb94/jira-cli
tar -xzf "$asset" && install -m 755 jat ~/.local/bin/jat
```

The jat config directory is `$XDG_CONFIG_HOME/jat/` or `~/.config/jat/`. `JAT_CONFIG` moves only `config.json`; token files always stay in the jat config directory, so they never end up in a project folder. On Linux, install `secret-tool` first (`libsecret-tools` on Debian/Ubuntu) to keep the token in the keyring instead of a file.

### API token

Prefer a scoped token with an expiry date:

1. Open https://id.atlassian.com/manage-profile/security/api-tokens and choose **Create API token with scopes**.
2. Give it a name and an expiry date, and pick **Jira** as the app.
3. Pick the scopes for the commands you need:

   | Commands | Scopes |
   |---|---|
   | `jat list`, `jat get` | `read:jira-work`, `read:jira-user` |
   | `jat upload` | also `write:jira-work` (or the granular `write:attachment:jira`) |

4. Copy the token and run `jat auth login`. To add scopes later, create a new token and log in again; the old one is replaced.

Login checks the site URL first and falls back to the `api.atlassian.com` gateway that scoped tokens require. Through the gateway, a token without the scope for a call gets **HTTP 401**, not 403, so a read-only token can list and download but `jat upload` fails with 401. Uploading also needs the *Browse Projects* and *Create attachments* permissions in the project.

### Agent skill

The `jira-attachments` skill teaches Claude Code, Cursor, Codex and other agents to use `jat` without touching the token. `install.sh` asks whether to install it for Claude Code (set `JAT_INSTALL_SKILL=1` to install without asking, `0` to skip). To install it for other agents, or to remove it, use [skills.sh](https://skills.sh) (optional, needs Node 22.20+):

```bash
npx skills add hungnb94/jira-cli --skill jira-attachments      # asks which agents; add -g -a claude-code -y to skip the questions
npx skills remove jira-attachments
```

## Usage

```bash
jat list PROJ-5140
jat get PROJ-5140                       # into ./PROJ-5140/
jat get PROJ-5140 --filter mp4 --out ~/Downloads/PROJ-5140 --json
jat upload PROJ-5140 crash.log screen.png   # prints id, size, type and name of each new attachment
jat upload PROJ-5140 build.zip --json       # same shape as jat list --json
jat update                              # install the latest release
jat --version                           # installed version, e.g. 0.3.0
```

### Updating

`jat update` replaces the `jat` binary (from `install.sh` or the prebuilt archives) with the latest GitHub Release, after checking its SHA-256 against `SHA256SUMS`.

```bash
jat update                  # install the latest release
jat update --check          # only look; exit 0 = up to date, 10 = update available, 1 = error
jat update 0.3.0            # install a specific version
jat update 0.2.0 --force    # needed to go to a lower version than the installed one
```

## Contributing

- PR titles follow Conventional Commits (`feat:`, `fix:`, `docs:` …); CI checks this.
- A PR that changes behaviour bumps `version` in `rust/Cargo.toml` itself (`feat` → minor, `fix`/`perf`/`refactor`/`revert` → patch, `!` or `BREAKING CHANGE` → major), then runs `cargo build` in `rust/` so `Cargo.lock` follows. `docs`/`chore`/`ci`/`test`/`style`/`build` PRs, or PRs labelled `skip-release`, keep it. The Version Check workflow (`cargo xtask version-check`) writes the suggested bump to its job summary and fails when the bump is wrong.
- CI runs on Ubuntu, macOS and Windows with only the Rust toolchain, and scans for secrets with Gitleaks. Branch protection requires the `CI result` job, which passes only when every platform passed. macOS jobs use Intel runners, because GitHub often has no Apple silicon runner free. The release build runs after a merge, not on PRs. Every credential store is tested through a fake command runner, so no runner needs a real Keychain, keyring or Windows.
- Merging to `main` tags the `rust/Cargo.toml` version as `<version>` (no `v` prefix) when that tag does not exist yet, and creates a GitHub Release. The Release workflow then calls `release-assets.yml`, which builds the binary for the five targets above from the release commit and uploads the archives, `SHA256SUMS` and build provenance attestations to that Release only. The Apple silicon binary is cross-built on Intel, where only its architecture and signature can be checked; `apple-silicon-check.yml` installs and runs it after each release and daily. Archives that built are uploaded even when another target fails, and `SHA256SUMS` lists the archives on the Release. The last job fails the run and lists every missing asset in the job summary.
- `release-assets-repair.yml` runs daily and checks the latest Release (the one `install.sh` and `jat update` download); it builds and uploads only what is missing, from the commit of its tag. It never tags or creates a Release.
- To fix a release by hand: `gh run rerun <id> --failed` retries only the failed jobs of a run, and `gh workflow run release-assets-repair.yml` repairs the latest Release at once. Run the Release workflow by hand to retry a release that failed before its Release existed.

### Development

The source lives in `rust/`.

```bash
cd rust
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked   # includes the contract tests (tests/contract.rs) and the xtask tests
cargo build --release --locked # rust/target/release/jat (jat.exe on Windows)
cargo xtask version-check      # also: release-guard, package (see rust/xtask)
```

- `rust/tests/contract.rs` runs the CLI as a black box against the built binary as part of `cargo test`.
- `rust/tests/keychain_real.rs` checks on macOS that a token stored by `jat` reads back through `security find-generic-password ... -w` and that `jat` reads an item stored that way. It uses the real login Keychain, so it is ignored by default; run it by hand with `cargo test --test keychain_real -- --ignored`. It creates and then deletes `jat-smoke-*@example.com` items and stores them with silent read, so no Keychain prompt appears.
- Dependency policy: use `std` first. Allowed crates are `serde` (with `derive`) and `serde_json` for JSON; they pull in `itoa`, `memchr`, `proc-macro2`, `quote`, `serde_core`, `serde_derive`, `syn`, `unicode-ident` and `zmij` (see `rust/Cargo.lock`). HTTP uses `ureq` (default features off, only `rustls`): a blocking client with no async runtime, so `auth login` can verify the token over TLS without OpenSSL on any OS. Its `rustls` feature brings `rustls` with the `aws-lc-rs` crypto provider (the provider rustls recommends; `ring` is deprecated there) and `webpki-roots` for the CA list, plus `base64`, `http`, `httparse`, `log`, `percent-encoding`, `ureq-proto`, `utf8-zero` and their own small dependencies (see `rust/Cargo.lock`). `aws-lc-sys` compiles C during the build, so building needs a C compiler (Xcode command line tools, `build-essential`, or MSVC). Any other crate needs a reason in the PR, few transitive dependencies and active maintenance, and the updated `Cargo.lock` is committed with it.
