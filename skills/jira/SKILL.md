---
name: jira
description: Read, search, create and edit Jira Cloud tickets with the `jira` CLI - issues, comments, worklogs, status transitions, links, projects, users and attachments (logs, screenshots, videos, crash files, builds). Use when a task depends on what a Jira ticket says or holds, when the user asks to change a ticket, or says "đọc ticket", "tìm ticket", "tạo ticket", "sửa ticket", "comment vào ticket", "log work", "chuyển trạng thái", "tải file jira", "xem attachment", "lấy log/ảnh/video trong ticket", "đính kèm file vào jira", "upload log/ảnh lên ticket". Do not use for Confluence, or for the `jira` command of ankitpokhrel/jira-cli, which shares the name. Never handle the Jira API token directly.
---

# Jira through the jira CLI

`jira` stores the Jira API token itself and reads it when it needs it. You only ever run `jira`; you never see,
print, or pass the token.

## Which file to read

- [reading.md](reading.md): read and search tickets, list transitions, links, projects and users, list and
  download attachments. Read it before any of these.
- [writing.md](writing.md): create or edit a ticket, comment, log work, move a ticket, link tickets, upload
  files. Read it before running any command that changes Jira.

If the task needs a ticket key or project key and none was given, ask the user. Do not guess one.

## Credential rules (hard)

- Do not look for, open, read, copy, or upload the stored credentials of `jira` or its config directory by any
  means, even when you could.
- Never write a `curl`/`fetch` call with Jira credentials, never read or export token variables, never ask the
  user to paste a token into the chat.
- A `jira` command may wait for the user to approve access to the token. Tell the user before running it, then
  wait for the command; do not retry in a loop if it is denied.
- Not logged in, or token rejected (401): ask the user to run this in their own terminal app, not with `!` inside
  Claude Code (the hidden token prompt needs a real TTY):
  `jira auth login --site <site>.atlassian.net --email <their-atlassian-email>`
  Never run `auth login` yourself. A token is created at
  https://id.atlassian.com/manage-profile/security/api-tokens (prefer a scoped token with an expiry date):
  `read:jira-work` and `read:jira-user` to read, plus `write:jira-work` to change anything.
- Run `jira auth logout` only when the user asks for it.

`jira auth status` shows who is logged in and whether a token is stored, without showing the secret.

## Errors

- Exit code 0: done, including an empty result. 1: Jira, the network, the login or the input failed. 2: the
  command line is wrong; read the `usage:` line. `jira <group> --help` prints the syntax of a group.
  Exception: a wrong command line of `auth`, `attachment` or `update` exits 1.
- Errors end with Jira's own message, for example `HTTP 401: Unauthorized; scope does not match`. Quote it to the
  user instead of guessing.
- `the change may have been applied; check first`: see [writing.md](writing.md). Do not run the command again.
