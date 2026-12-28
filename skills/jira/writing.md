# Changing Jira

## Contents

- Rules
- Rich text
- Tickets
- Transitions
- Comments and worklogs
- Links
- Upload attachments

## Rules

- Change Jira only when the user asks for it or clearly agrees. Everyone who can see the ticket sees the change,
  and `jira` has no command to delete or undo.
- Run the command with `--dry-run` first and show the user what it would send. It needs no login and sends
  nothing. Then run it without `--dry-run`.
- A write is never retried by `jira`. After `the change may have been applied; check first`, or any lost answer,
  read the ticket to see what happened before you do anything else. Running the command again can create a
  duplicate.
- Look ids up first: `jira transition list <KEY>` for a transition, `jira user search <text>` or `jira user me`
  for an accountId, `jira project types <PROJECT>` for issue type names, `jira link types` for link type names.
- No secrets in any text or file you send.

## Rich text

- `--body "<text>"` or `--body-file <file>` (`-` reads stdin). The text is Markdown. A value starting with `-`
  is written `--body=<value>`.
- When reading the ticket warned that `some content has no Markdown form`, writing the Markdown back would lose
  content. Read it with `--json --adf`, change the ADF document, and send it with `--adf`, which makes the body
  an ADF JSON document.
- `--fields-json`, `--update-json` and `--history-json` take a file or `-` holding a JSON object, sent as is.
  Rich text inside them must be ADF. Only one option can read stdin.

## Tickets

```bash
jira issue create --project PROJ --type Bug --summary "Crash on start" --body-file steps.md --dry-run
jira issue edit PROJ-123 --summary "New title" --dry-run
```

- `create` also takes `--assignee <accountId>`, `--parent <KEY>`, `--transition <ID>` and `--fields-json`. It
  prints the key and URL. `jira project fields <PROJECT> <TYPE_ID>` shows the required fields.
- `edit` takes `--summary`, `--body`/`--body-file`, `--assignee`, `--parent` and `--fields-json`; in the JSON,
  `null` clears a field. A field cannot be set both by a flag and by `--fields-json`.

## Transitions

```bash
jira transition list PROJ-123
jira transition run PROJ-123 31 --dry-run
```

`run` takes the id, never the name, plus `--fields-json`, `--update-json` and `--history-json`.

## Comments and worklogs

```bash
jira comment add PROJ-123 --body "Fixed in build 42" --dry-run
jira comment edit PROJ-123 <comment-id> --body-file note.md --dry-run
jira worklog add PROJ-123 --time 2h --started 2026-12-28T09:00+07:00 --dry-run
jira worklog edit PROJ-123 <worklog-id> --time 3h --dry-run
```

- `--visibility group:<name>` or `role:<name>` limits who sees a comment or worklog.
- To edit a restricted comment or worklog, pass `--visibility` again. Leaving it out may remove the restriction.
- `--started` needs a time zone (`Z`, `+07:00` or `+0700`).
- `jira issue get <KEY> --fields comment` shows comment ids.

## Links

```bash
jira link add --type Blocks --inward PROJ-2 --outward PROJ-1 --dry-run
```

The inward issue is the blocker: "PROJ-1 is blocked by PROJ-2" is `--inward PROJ-2 --outward PROJ-1`. A comment
can go with it through `--body`.

## Upload attachments

1. Say which files go to which key before running the command.
2. Check each file:
   - No secrets: never upload `.env`, keys, credential files, or the config directory of `jira`. Skim logs for
     tokens, passwords, cookies, or personal data and tell the user if you find any.
   - Do not upload files you downloaded from another ticket or the internet unless the user asks for that file.
3. Upload:

   ```bash
   jira attachment upload PROJ-123 "<path>/crash.log" "<path>/screen.png" --json
   ```

   - All files go in one request, at most 60 per command. Every path must be an existing regular file; a bad
     path stops the command before anything is sent.
   - Output: the created attachments, the same shape as `jira attachment list --json`. Report the filenames and
     ids to the user.
   - Jira keeps duplicates, so do not run it again after a success.
4. On failure, the message names the likely cause: 401, the token lacks `write:jira-work` or was revoked; 403,
   the account lacks the *Browse Projects* or *Create attachments* permission; 404, the key is wrong or hidden
   from the account; 413, a file is over the size limit or the ticket is full.
