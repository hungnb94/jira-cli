# jat — Jira ATtachments

Download and upload Jira Cloud attachments without exposing the API token. Written in TypeScript, zero runtime dependencies, Node 20+, macOS, Windows and Linux.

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

On macOS or Linux, install the standalone binary (no Node needed):

```bash
curl -fsSL https://raw.githubusercontent.com/hungnb94/jira-cli/main/install.sh | sh
jat auth login --site your-site.atlassian.net --email you@company.com
```

Or with npm:

```bash
npm install -g @hungnb94/jat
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

Each GitHub Release also ships a standalone Rust build of `jat` (no Node needed) under fixed names, so `releases/latest/download/<asset>` always points at the newest one:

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

The `jira-attachments` skill teaches Claude Code, Cursor, Codex and other agents to use `jat` without touching the token. Install or remove it with [skills.sh](https://skills.sh) (needs Node 22.20+):

```bash
npx skills add hungnb94/jira-cli --skill jira-attachments      # asks which agents; add -g -a claude-code -y to skip the questions
npx skills remove jira-attachments
```

From a clone instead: `npm ci && npm test && npm run build`, then `npm link` (or `ln -s "$PWD/dist/bin.js" ~/bin/jat`) and `npx skills add ./ --skill jira-attachments`.

## Usage

```bash
jat list PROJ-5140
jat get PROJ-5140                       # into ./PROJ-5140/
jat get PROJ-5140 --filter mp4 --out ~/Downloads/PROJ-5140 --json
jat upload PROJ-5140 crash.log screen.png   # prints id, size, type and name of each new attachment
jat upload PROJ-5140 build.zip --json       # same shape as jat list --json
jat update                              # standalone binary only: install the latest release
jat --version                           # installed version, e.g. 0.3.0
```

### Updating

`jat update` replaces the standalone `jat` binary (from `install.sh` or the prebuilt archives) with the latest GitHub Release, after checking its SHA-256 against `SHA256SUMS`.

```bash
jat update                  # install the latest release
jat update --check          # only look; exit 0 = up to date, 10 = update available, 1 = error
jat update 0.3.0            # install a specific version
jat update 0.2.0 --force    # needed to go to a lower version than the installed one
```

It works only for the binary installed with `install.sh` or the prebuilt archives. An npm install updates with `npm install -g @hungnb94/jat@latest`; `jat update` there prints that hint and exits 1.

## Contributing

- PR titles follow Conventional Commits (`feat:`, `fix:`, `docs:` …); CI checks this.
- A PR that changes behaviour bumps `version` itself: `npm version <patch|minor|major> --no-git-tag-version` (`feat` → minor, `fix`/`perf`/`refactor`/`revert` → patch, `!` or `BREAKING CHANGE` → major). `docs`/`chore`/`ci`/`test`/`style`/`build` PRs, or PRs labelled `skip-release`, keep it. The Version Check workflow writes the suggested bump to its job summary. Bump `version` in `rust/Cargo.toml` to the same value (then run `cargo build` in `rust/` so `Cargo.lock` follows); `npm test` and the Version Check workflow fail while the two differ.
- The source is TypeScript in `src/`, compiled to `dist/` by `npm run build` (run automatically before `npm pack` and `npm publish`). Tests run on the `.ts` files through `tsx`; `npm run typecheck` checks `src/` and `test/`.
- CI type-checks, runs `npm test` and builds on Ubuntu with Node 20, 22 and 24, and scans for secrets with Gitleaks. Every credential store is tested through a fake command runner, so no runner needs a real Keychain, keyring or Windows.
- Merging to `main` publishes the new version to npm (trusted publishing, no token), then tags it and creates a GitHub Release. The Release workflow then calls `release-assets.yml`, which builds the Rust binary for the five targets above from the release commit and uploads the archives, `SHA256SUMS` and build provenance attestations to that Release only. Archives that built are uploaded even when another target fails, and `SHA256SUMS` lists the archives on the Release. The last job fails the run and lists every missing asset in the job summary.
- `release-assets-repair.yml` runs daily and checks the latest Release (the one `install.sh` and `jat update` download); it builds and uploads only what is missing, from the commit of its tag. It never publishes to npm, tags or creates a Release.
- To fix a release by hand: `gh run rerun <id> --failed` retries only the failed jobs of a run, and `gh workflow run release-assets-repair.yml` repairs the latest Release at once. Run the Release workflow by hand to retry a release that failed before its Release existed.

### Rust port

The Rust build of `jat` lives in `rust/` and grows next to the Node build, one command at a time. It is not part of the npm package.

```bash
cd rust
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test            # tests/cli.rs compares the help text with USAGE in src/cli.ts byte for byte
cargo build --release # rust/target/release/jat (jat.exe on Windows)
```

- The contract tests in `test/contract/` run the CLI as a black box. `npm run test:contract` runs them against the Node build from source; `JAT_BIN="$PWD/rust/target/release/jat" npm run test:contract` runs them against the Rust binary. Cases of commands listed in `RUST_PORTED` (`test/contract/cases.ts`) run on Rust, the rest are skipped with the command name. When you port a command, add its name to `RUST_PORTED`.
- CI runs fmt, clippy, `cargo test`, the release build and the contract tests against the Rust binary on Ubuntu, macOS and Windows.
- `rust/tests/keychain_real.rs` checks on macOS that a token stored by the Rust build reads back the way Node reads it (`security find-generic-password ... -w`) and that the Rust build reads an item stored the way Node stores it. It uses the real login Keychain, so it is ignored by default; run it by hand with `cargo test --test keychain_real -- --ignored`. It creates and then deletes `jat-smoke-*@example.com` items and stores them with silent read, so no Keychain prompt appears.
- Dependency policy: use `std` first. Allowed crates are `serde` (with `derive`) and `serde_json` for JSON; they pull in `itoa`, `memchr`, `proc-macro2`, `quote`, `serde_core`, `serde_derive`, `syn`, `unicode-ident` and `zmij` (see `rust/Cargo.lock`). HTTP uses `ureq` (default features off, only `rustls`): a blocking client with no async runtime, so `auth login` can verify the token over TLS without OpenSSL on any OS. Its `rustls` feature brings `rustls` with the `aws-lc-rs` crypto provider (the provider rustls recommends; `ring` is deprecated there) and `webpki-roots` for the CA list, plus `base64`, `http`, `httparse`, `log`, `percent-encoding`, `ureq-proto`, `utf8-zero` and their own small dependencies (see `rust/Cargo.lock`). `aws-lc-sys` compiles C during the build, so building needs a C compiler (Xcode command line tools, `build-essential`, or MSVC). Any other crate needs a reason in the PR, few transitive dependencies and active maintenance, and the updated `Cargo.lock` is committed with it.
