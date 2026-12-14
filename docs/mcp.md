# MailCraft's MCP server

`mailcraft-cli mcp` lets an AI assistant on this computer (Claude Desktop, Claude Code, any
[Model Context Protocol](https://modelcontextprotocol.io) client) search (both keyword and offline
Multilingual E5 Small semantic/hybrid), read, and — with MailCraft open and your approval — act
across your entire mailbox: mail, threads, attachments, drafts, sending, mail organization,
folders, calendar, scheduling, reminders, filters/rules, search folders, categories, junk lists,
vacation auto-replies, tasks, contacts, notes, and encrypted local storage status.

It speaks newline-delimited JSON-RPC 2.0 on stdin and stdout (protocol `2025-06-18`; `2025-03-26`
and `2024-11-05` clients are answered in theirs); its own logs go to stderr.

## Turning it on

Nothing reaches MailCraft until you let agents in: **File › Options › AI agents › Let AI agents use
MailCraft**. While it's on, MailCraft listens on a loopback port of its own (never the network),
behind a token made afresh each time in an owner-only file, and publishes its endpoint in the data
folder (`agent-connection.json`: the port, its process id and the token file; no secret). Turned
off, or as MailCraft closes, it stops listening and those files go.

Agents start read-only. To let them ask to run commands and typed action tools too, turn on
**Let AI agents ask to run commands** beside it. With several accounts, **Accounts AI agents read**
has a switch for each: an account turned off there is left out of everything agents read (mail,
folders, threads, drafts, outbox, calendars, events, free time, reminders, tasks, contacts, notes,
rules, storage breakdown, and offline semantic/hybrid search), `inspect` omits what the window
shows of it, and no `screenshot` is taken while one is hidden. No command or action tool runs that
names a hidden account, or while the window shows its mail, and while one is hidden action tools
return only confirmation that they ran rather than arbitrary command output.

## Connecting an assistant

Claude Code:

```sh
claude mcp add mailcraft -- mailcraft-cli mcp
```

Claude Desktop and other clients (`mcpServers` in their settings):

```json
{
  "mcpServers": {
    "mailcraft": { "command": "mailcraft-cli", "args": ["mcp"] }
  }
}
```

When building from source with local offline semantic search enabled for closed-window MCP calls:

```sh
cargo build --release --locked -p mailcraft-cli --features semantic
```

The client's settings hold no port and no token: before each tool call, `mailcraft-cli mcp` looks
for the MailCraft that has the same data folder open and lets agents in. For another data folder
(`--data` when MailCraft was started with one): `"args": ["--data", "D:\\Mail", "mcp"]`. A
portable copy's `mailcraft-cli` (beside `portable.txt`) uses the `MailCraftData` folder beside it.

### Encrypted local storage

If local storage encryption (AES-256-GCM) is enabled on the profile:

- **MailCraft open:** the window is already unlocked and answers MCP calls transparently.
- **MailCraft closed:** `mailcraft-cli mcp` resolves the key automatically from the OS keychain
  (`keychain` mode), `MAILCRAFT_STORAGE_KEY` (`env` mode), or `MAILCRAFT_STORAGE_PASSPHRASE`
  (`passphrase` mode). If no valid key is available, calls fail cleanly as locked without altering
  any files on disk.

## Where a call goes

| MailCraft | What the tools do |
|---|---|
| Open, agents let in | All read tools, off-thread semantic/hybrid search (`agents.semantic`), typed action tools, and window tools (`list_commands`, `execute_command`, `inspect`, `screenshot`). Mutating tools wait for your approval in the window unless always allowed. |
| Open, agents not let in | Nothing: the data folder is MailCraft's, and the tools explain how to enable AI agents. |
| Closed, agents let in | All 24 read-only tools plus offline `semantic_search` / semantic `search_mail` (when built with `--features semantic` and the E5 Small model bundle is installed) open the data folder for that single call with your settings (hidden accounts and encrypted storage respected) and release it immediately afterward so MailCraft can open freely. Mutating tools and window tools refuse and explain to open MailCraft. |
| Closed, agents not let in | Nothing. |

## Tools (60 total)

### Read-only tools (25 — work open or closed, never modify state or mark mail read)

#### Mail, search & semantic search

| Tool | Arguments | Does |
|---|---|---|
| `list_accounts` | | Accounts and folders: paths, names, roles, message counts and unread counts. |
| `list_messages` | `account?`, `folder?`, `unreadOnly?`, `flaggedOnly?`, `limit?`, `offset?` | Messages in a folder (Inbox by default), newest first, with flags, categories, preview, and attachment indicator. |
| `search_mail` | `query`, `account?`, `folder?`, `mode?` (`keyword`\|`semantic`\|`hybrid`), `limit?` | Searches mail using the local full-text search index (`from:`, `to:`, `subject:`, `has:attachment`, `attachment:`, `is:unread`, `is:flagged`, `received:`, `before:`/`after:`, `category:`, `-word`, `"phrase"`). Pass `mode: "semantic"` or `"hybrid"` to rank by offline Multilingual E5 Small meaning similarity. |
| `semantic_search` | `query`, `filter?`, `mode?` (`hybrid`\|`semantic`), `sources?` (`all`\|`mail`\|`events`\|`tasks`\|`notes`), `account?`, `folder?`, `limit?` | Meaning-based offline Multilingual E5 Small vector + keyword RRF search across mail, calendar events, tasks, and notes. Supports combining structured mail filters (`filter`) with natural-language queries, and excludes hidden accounts, Trash, Junk, and S/MIME-encrypted bodies. |
| `read_message` | `key` | Full message headers, text (HTML converted cleanly), flags, categories, and attachment list. |
| `read_thread` | `key`, `limit?` | Entire conversation thread for a message in chronological order across visible folders, with per-message text and attachments. |
| `preview_attachment` | `key`, `index` | Text preview of an attachment (plain text, code, ICS, CSV, PDF/Office/attached `.eml` where supported) without altering UI state. |
| `list_drafts` | `account?`, `limit?` | Drafts saved in Drafts folders (plus active in-memory composes when MailCraft is open). |
| `list_outbox` | `account?` | Messages queued in the Outbox (delayed delivery, Undo send, or waiting to send offline). |

#### Calendar, tasks, contacts & notes

| Tool | Arguments | Does |
|---|---|---|
| `list_calendars` | `account?` | Calendars per account with `calendarId`, name, colour, default flag, read-only, visibility, foreign, and free/busy status. |
| `list_events` | `from?`, `to?` (`YYYY-MM-DD`), `account?`, `calendar?` | Expanded calendar occurrences (today + 6 days by default; up to a year): times, location, organizer, guests, your RSVP, notes, `calendarId`. |
| `search_events` | `query?`, `when?` (`all`\|`upcoming`\|`past`), `account?`, `calendar?`, `limit?` | Search events offline by text, location, attendee, or category. |
| `find_free_time` | `from?`, `to?`, `minutes?`, `workHoursOnly?`, `account?`, `limit?` | Finds available free time slots across visible calendars respecting your configured work hours. |
| `list_reminders` | | Currently due event and follow-up reminders with their reminder keys. |
| `list_tasks` | `query?`, `done?`, `account?`, `list?` | Tasks with title, due date, priority, status, list, categories, and notes. |
| `list_task_lists` | `account?` | Task lists per account (`id`, `name`, `readOnly`, `default`). |
| `find_people` | `query` | People from address books, mail history, and meetings (never contacts remote directories). |
| `list_contacts` | `query?`, `account?`, `limit?` | Full address-book contact entries (`uid`, emails, phones, addresses, org, title, birthday, categories, note). |
| `list_notes` | `query?`, `account?`, `limit?` | Local/synced notes (`uid`, text, colour, modified timestamp). |
| `everything_with` | `email`, `query?` | Cross-mailbox dossier for one person: conversations, files, links, meetings, and co-participants. |

#### Filters, rules, categories, junk & storage

| Tool | Arguments | Does |
|---|---|---|
| `list_rules` | `account?` | Local mail filter rules (with their `index`) plus any cached server rules for visible accounts. |
| `list_search_folders` | | Saved virtual Search Folders (name and query). |
| `list_categories` | | Configured colour categories and any unlisted IMAP keywords present in mail. |
| `list_junk_lists` | | Blocked senders and safe senders lists. |
| `storage_status` | | Local storage encryption status (AES-256-GCM enabled/mode/unlocked/algorithm) and per-account storage size. |

### Typed action tools (31 — require MailCraft open with AI agents allowed)

All typed action tools route through `engine.execute` in the open window with the same approval
dialog, hidden-account checks, and audit log as `execute_command`.

#### Drafts & sending (atomic — never clobber user's active compose)

| Tool | Engine command | Does |
|---|---|---|
| `create_draft` | `draft.create` | Create and save a new draft (`to`, `cc`, `bcc`, `subject`, `body`, `marks`, `from`, `replyTo`, `importance`, `readReceipt`, `sendAfter`, `open?`). |
| `reply_draft` | `draft.reply` | Create and save a `reply`, `replyAll`, or `forward` draft for any message `key`, inserting `body` above the quoted original. |
| `update_draft` | `draft.update` | Edit and re-save an existing draft in Drafts by `key`. |
| `delete_draft` | `draft.delete` | Move a draft to Trash, or expunge with `permanent: true` *(always asks)*. |
| `send_mail` | `draft.send` | Send an existing draft (`key`) or a freshly composed message *(always asks)*. |

#### Mail organization & folders

| Tool | Engine command | Does |
|---|---|---|
| `organize_messages` | `mail.organize` | Act on arbitrary message `keys` across any visible folder without changing the user's view, selection, or reading pane: `markRead`, `markUnread`, `flag` (with optional follow-up `due`/`reminder`/`complete`), `unflag`, `pin`, `unpin`, `archive`, `delete` *(permanent or in-Trash always asks)*, `junk`, `notJunk`, `move`, `copy`, `categorize`, `snooze`, `unsnooze`. |
| `manage_folder` | `folder.create` / `rename` / `delete` / `empty` / `mail.markAllRead` | Create, rename, delete, empty, or mark all messages read in a folder *(permanent delete / empty Trash or Junk always asks)*. |

#### Calendar & reminders

| Tool | Engine command | Does |
|---|---|---|
| `create_event` | `event.create` | Create a calendar event or meeting *(inviting attendees always asks)*. |
| `update_event` | `event.update` | Edit an event, one `occurrence` of a series, or move to another `calendar` *(notifying guests always asks)*. |
| `delete_event` | `event.delete` | Delete an event or single `occurrence` *(notifying guests always asks)*. |
| `respond_to_invite` | `event.respond` | Accept, tentatively accept, or decline a calendar invitation (`uid`) *(always asks)*. |
| `manage_reminder` | `reminders.dismiss` / `reminders.snooze` | Dismiss one/all due reminders or snooze by `minutes` or `beforeStart`. |

#### Filters, rules, search folders, categories, junk & vacation

| Tool | Engine command | Does |
|---|---|---|
| `create_rule` | `rules.add` | Create a local mail filter rule. |
| `update_rule` | `rules.update` | Replace a rule at `index` and/or toggle `enabled`. |
| `delete_rule` | `rules.delete` | Delete a local mail filter rule at `index`. |
| `run_rules` | `rules.run` | Run enabled rules (or one `index`) on the current list or `inbox: true`. |
| `manage_search_folder` | `searchFolder.create` / `edit` / `delete` | Create, customize, or delete a saved Search Folder. |
| `manage_category` | `category.create` / `edit` / `delete` | Create, edit, or delete a colour category. |
| `update_junk_list` | `junk.edit` | Add or remove an address or `@domain` in blocked or safe senders. |
| `get_vacation` | `account.vacation` | Fetch automatic out-of-office reply settings from the server. |
| `set_vacation` | `account.setVacation` | Configure or turn off automatic out-of-office replies *(enabling always asks)*. |

#### Tasks, contacts & notes

| Tool | Engine command | Does |
|---|---|---|
| `create_task`, `update_task`, `complete_task`, `delete_task` | `task.*` | Full task lifecycle across task lists. |
| `create_contact`, `update_contact`, `delete_contact` | `contact.*` | Full address-book contact management. |
| `create_note`, `update_note`, `delete_note` | `note.*` | Full sticky-note management. |

### Window & escape-hatch tools (4 — require MailCraft open)

| Tool | Arguments | Does |
|---|---|---|
| `list_commands` | `search?` | Lists every MailCraft engine command with id, label, location, params, enabled state, and whether it runs without asking. |
| `execute_command` | `command`, `params?` | Escape hatch to invoke any engine command directly (e.g. `account.importPst`, `rules.server`, `invite.propose`, `mail.react`, `dataFile.compact`). |
| `inspect` | | Current window state: active module, folder, search, selection, open message/compose/dialog, and pending approval prompts. |
| `screenshot` | | Current window screenshot (PNG; refused when any account is hidden from AI agents). |

## You decide

Each action an agent wants to run opens a compact prompt in MailCraft above the rest (keeping any
dialog you're filling in), bringing MailCraft forward with a desktop notification showing the
command, human-readable details (subject, sender, recipients, action, folder, event/task name,
account), and expandable raw JSON under **Details**, with **Allow**, **Always allow**, or
**Deny**. Calls wait up to ten minutes for your decision.

Even with **Always allow every command** turned on, MailCraft **still asks** before:
- Sending email or meeting responses/invitations (`draft.send`, `compose.send`, `mail.react`,
  `event.respond`, `invite.respond`, `account.setVacation`, events that email guests).
- Deleting permanently (`mail.organize` with `delete` permanent or on Trash messages,
  `draft.delete` with `permanent: true`, emptying Deleted Items/Junk, deleting folders permanently).
- Changing accounts, servers, passwords, certificates, encryption keys, or writing/attaching local
  files from disk.

**File › Info › What AI agents did** logs every read, semantic search, command, `inspect`, and
`screenshot` with its outcome.

## The control channel

For custom clients connecting directly to the Craft control channel (`craft-control`) advertised in
`agent-connection.json` (JSON lines, `{"id": 1, "method": "…", "params": {…}}`, first line with
`"token"`):

| Method | Params | Does |
|---|---|---|
| `agents.read` | `{tool, args}` | Any of the 24 engine read-only tools. |
| `agents.semantic` | `{args, defaultAll?}` | Off-thread local Multilingual E5 Small semantic/hybrid search over visible mail, events, tasks, and notes. |
| `engine.commands` | `{search?}` | Same as `list_commands`. |
| `engine.execute` | `{command, params}` | Runs an engine command (waits for user decision when required). |
| `ui.inspect` | | Same as `inspect`. |
| `ui.screenshot` | | `{png, width, height}` (base64 PNG). |
