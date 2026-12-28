pub const USAGE: &str = r"Usage:
  jira auth login --site <name>.atlassian.net --email <email> [--allow-silent-read]
  jira auth status
  jira auth logout
  jira list <KEY> [--json]
  jira get <KEY> [--out <dir>] [--filter <text>] [--max-size <MB>] [--json]
  jira upload <KEY> <file>... [--json]
  jira update [--check] [<version>] [--force]
  jira --version

The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): npx skills add hungnb94/jira-cli --skill jira-attachments";
