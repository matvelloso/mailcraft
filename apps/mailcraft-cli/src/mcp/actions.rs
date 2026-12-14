//! Typed first-class MCP action tools covering mail drafts, sending, mail organization, folders,
//! calendar events, meeting invitations, reminders, filters/rules, search folders, categories,
//! junk lists, vacation auto-replies, tasks, contacts, and notes.
//!
//! Every action tool routes through the open MailCraft window's `engine.execute` control channel,
//! preserving every consent dialog, hidden-account isolation check, and audit log entry.

use serde_json::{Map, Value, json};

/// Whether `name` is one of the typed MCP action tools (which require MailCraft's open window).
pub(super) fn is_action_tool(name: &str) -> bool {
    ACTION_NAMES.contains(&name)
}

const ACTION_NAMES: &[&str] = &[
    // Mail & Drafts
    "create_draft",
    "reply_draft",
    "update_draft",
    "delete_draft",
    "send_mail",
    "organize_messages",
    "manage_folder",
    // Calendar & Reminders
    "create_event",
    "update_event",
    "delete_event",
    "respond_to_invite",
    "manage_reminder",
    // Filters, Rules, Categories, Junk & Vacation
    "create_rule",
    "update_rule",
    "delete_rule",
    "run_rules",
    "manage_search_folder",
    "manage_category",
    "update_junk_list",
    "get_vacation",
    "set_vacation",
    // Tasks
    "create_task",
    "update_task",
    "complete_task",
    "delete_task",
    // Contacts
    "create_contact",
    "update_contact",
    "delete_contact",
    // Notes
    "create_note",
    "update_note",
    "delete_note",
];

fn tool(name: &str, title: &str, description: &str, schema: Value, read_only: bool, destructive: bool, idempotent: bool, open_world: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": schema,
        "annotations": {
            "title": title,
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": open_world,
        }
    })
}

/// All typed MCP action tool schemas.
pub(super) fn action_tool_list() -> Vec<Value> {
    let draft_fields = |extra_props: Vec<(&str, Value)>| -> Map<String, Value> {
        let mut p = Map::new();
        p.insert("account".into(), json!({"type": "string", "description": "Account id (defaults to active sending account)."}));
        p.insert("to".into(), json!({"type": "string", "description": "To recipients (e.g. `Ada <ada@example.com>, bob@example.com`)."}));
        p.insert("cc".into(), json!({"type": "string", "description": "Cc recipients."}));
        p.insert("bcc".into(), json!({"type": "string", "description": "Bcc recipients."}));
        p.insert("subject".into(), json!({"type": "string", "description": "Email subject line."}));
        p.insert("body".into(), json!({"type": "string", "description": "Email body text (or Markdown when `marks` is true)."}));
        p.insert("marks".into(), json!({"type": "boolean", "description": "Parse **bold**, *italic*, and lists in `body`."}));
        p.insert("from".into(), json!({"type": "string", "description": "Send-as identity or shared mailbox address belonging to the account."}));
        p.insert("replyTo".into(), json!({"type": "string", "description": "Reply-To address."}));
        p.insert("importance".into(), json!({"type": "string", "enum": ["high", "normal", "low"]}));
        p.insert("readReceipt".into(), json!({"type": "boolean"}));
        p.insert("sendAfter".into(), json!({"type": "integer", "description": "Delay delivery until Unix timestamp (0 sends immediately)."}));
        for (k, v) in extra_props {
            p.insert(k.into(), v);
        }
        p
    };

    let event_fields = |extra_props: Vec<(&str, Value)>| -> Map<String, Value> {
        let mut p = Map::new();
        p.insert("summary".into(), json!({"type": "string", "description": "Event title."}));
        p.insert("start".into(), json!({"type": "string", "description": "Start date or date-time (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`)."}));
        p.insert("end".into(), json!({"type": "string", "description": "End date or date-time."}));
        p.insert("allDay".into(), json!({"type": "boolean"}));
        p.insert("location".into(), json!({"type": "string"}));
        p.insert("description".into(), json!({"type": "string", "description": "Event notes/description."}));
        p.insert("repeat".into(), json!({"type": "string", "description": "`daily`, `weekly`, `monthly`, `yearly`, an RRULE, or `none`."}));
        p.insert(
            "attendees".into(),
            json!({"type": "string", "description": "Invited guests (e.g. `a@x, Name <b@y>`). Inviting guests sends email invitations."}),
        );
        p.insert("categories".into(), json!({"type": "array", "items": {"type": "string"}}));
        p.insert("reminder".into(), json!({"description": "Minutes before start (number) or `none`."}));
        p.insert("privacy".into(), json!({"type": "string", "enum": ["public", "private", "confidential"]}));
        p.insert("showAs".into(), json!({"type": "string", "enum": ["free", "workingElsewhere", "tentative", "busy", "oof"]}));
        p.insert("account".into(), json!({"type": "string"}));
        p.insert("calendar".into(), json!({"type": "string", "description": "Calendar id or name."}));
        for (k, v) in extra_props {
            p.insert(k.into(), v);
        }
        p
    };

    let task_fields = |extra_props: Vec<(&str, Value)>| -> Map<String, Value> {
        let mut p = Map::new();
        p.insert("title".into(), json!({"type": "string"}));
        p.insert("notes".into(), json!({"type": "string"}));
        p.insert("start".into(), json!({"type": "string", "description": "`YYYY-MM-DD` or empty string to clear."}));
        p.insert("due".into(), json!({"type": "string", "description": "`YYYY-MM-DD` or empty string to clear."}));
        p.insert("status".into(), json!({"type": "string", "enum": ["notStarted", "inProgress", "completed", "waiting", "deferred"]}));
        p.insert("percent".into(), json!({"type": "integer", "minimum": 0, "maximum": 100}));
        p.insert("priority".into(), json!({"type": "string", "enum": ["low", "normal", "high"]}));
        p.insert("categories".into(), json!({"type": "array", "items": {"type": "string"}}));
        p.insert("reminder".into(), json!({"type": "string", "description": "`YYYY-MM-DDTHH:MM` or `none`."}));
        p.insert("repeat".into(), json!({"type": "string", "description": "`daily`, `weekly`, `monthly`, `yearly`, RRULE, or `none`."}));
        p.insert("account".into(), json!({"type": "string"}));
        p.insert("list".into(), json!({"type": "string", "description": "Task list id (from `list_task_lists`)."}));
        p.insert("message".into(), json!({"type": "string", "description": "Optional Message-ID linking the task to an email."}));
        for (k, v) in extra_props {
            p.insert(k.into(), v);
        }
        p
    };

    let contact_fields = |extra_props: Vec<(&str, Value)>| -> Map<String, Value> {
        let mut p = Map::new();
        p.insert("name".into(), json!({"type": "string"}));
        p.insert("given".into(), json!({"type": "string"}));
        p.insert("family".into(), json!({"type": "string"}));
        p.insert("nickname".into(), json!({"type": "string"}));
        p.insert("emails".into(), json!({"type": "array", "items": {"type": "string"}}));
        p.insert("phones".into(), json!({"type": "array", "items": {"type": "string"}}));
        p.insert("org".into(), json!({"type": "string"}));
        p.insert("department".into(), json!({"type": "string"}));
        p.insert("title".into(), json!({"type": "string"}));
        p.insert("birthday".into(), json!({"type": "string", "description": "`YYYY-MM-DD` or empty string."}));
        p.insert("categories".into(), json!({"type": "array", "items": {"type": "string"}}));
        p.insert("note".into(), json!({"type": "string"}));
        p.insert("account".into(), json!({"type": "string"}));
        for (k, v) in extra_props {
            p.insert(k.into(), v);
        }
        p
    };

    let rule_schema = json!({
        "type": "object",
        "description": "Mail filter/rule object with `name`, `conditions` (`from`, `to`, `subject`, `anyText`, `hasAttachment`, `bulk`), `actions` (`moveTo`, `moveToAccount`, `moveToRole`, `categorize`, `markRead`, `flag`, `pin`, `delete`), optional `matchAll`, `account`, `stop`, `enabled`, `sent`.",
        "properties": {
            "name": {"type": "string"},
            "conditions": {"type": "array", "items": {"type": "object"}},
            "actions": {"type": "array", "items": {"type": "object"}},
            "matchAll": {"type": "boolean"},
            "account": {"type": "string"},
            "stop": {"type": "boolean"},
            "enabled": {"type": "boolean"},
            "sent": {"type": "boolean"}
        },
        "required": ["name", "conditions", "actions"]
    });

    vec![
        // Mail & Drafts
        tool(
            "create_draft",
            "Create email draft",
            "Create and save a new email draft in Drafts without disturbing any message the user is currently composing (pass `open: true` to open it in the compose pane). Requires MailCraft open with AI agents allowed.",
            json!({"type": "object", "properties": draft_fields(vec![("open", json!({"type": "boolean", "description": "Leave the new draft open in the compose pane (default false)."}))]), "additionalProperties": false}),
            false,
            false,
            false,
            false,
        ),
        tool(
            "reply_draft",
            "Create reply or forward draft",
            "Create and save a reply, reply-all, or forward draft for any message `key`, inserting `body` cleanly above the quoted original without changing what the user is reading or writing.",
            json!({
                "type": "object",
                "properties": draft_fields(vec![
                    ("key", json!({"type": "string", "description": "Message key to reply to or forward."})),
                    ("mode", json!({"type": "string", "enum": ["reply", "replyAll", "forward"], "description": "Default `reply`."})),
                    ("open", json!({"type": "boolean", "description": "Leave the draft open in MailCraft (default false)."})),
                ]),
                "required": ["key"],
                "additionalProperties": false
            }),
            false,
            false,
            false,
            false,
        ),
        tool(
            "update_draft",
            "Update email draft",
            "Edit an existing draft in Drafts (`key`) and re-save it without disturbing any other message being composed.",
            json!({
                "type": "object",
                "properties": draft_fields(vec![
                    ("key", json!({"type": "string", "description": "Draft message key (from `list_drafts` or `create_draft`)."})),
                    ("open", json!({"type": "boolean"})),
                ]),
                "required": ["key"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            false,
        ),
        tool(
            "delete_draft",
            "Delete email draft",
            "Delete a draft from Drafts (moves to Trash by default; `permanent: true` expunges immediately and always asks the user).",
            json!({
                "type": "object",
                "properties": {
                    "key": {"type": "string", "description": "Draft message key."},
                    "permanent": {"type": "boolean", "description": "Permanently expunge instead of moving to Trash (default false)."}
                },
                "required": ["key"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            false,
        ),
        tool(
            "send_mail",
            "Send email",
            "Send either an existing draft (`key`) or a freshly composed message (`to`, `subject`, `body`, ...). MailCraft ALWAYS asks the user for explicit approval in the window before sending.",
            json!({
                "type": "object",
                "properties": draft_fields(vec![
                    ("key", json!({"type": "string", "description": "Optional existing draft key to send."})),
                    ("allowEmptySubject", json!({"type": "boolean"})),
                    ("checked", json!({"type": "boolean", "description": "Confirm after reviewing send-check warnings (lookalike domains, many exposed recipients, missing attachment)."})),
                ]),
                "additionalProperties": false
            }),
            false,
            true,
            false,
            true,
        ),
        tool(
            "organize_messages",
            "Organize messages",
            "Perform mail organization actions on any message `keys` across any visible folder without changing the user's current folder, selection, or reading pane: mark read/unread, flag/unflag/follow-up, pin/unpin, archive, delete (Trash or permanent), junk/not-junk, move, copy, categorize, snooze, or unsnooze.",
            json!({
                "type": "object",
                "properties": {
                    "keys": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "Message keys to act on."},
                    "action": {
                        "type": "string",
                        "enum": ["markRead", "markUnread", "flag", "unflag", "pin", "unpin", "archive", "delete", "junk", "notJunk", "move", "copy", "categorize", "snooze", "unsnooze"]
                    },
                    "permanent": {"type": "boolean", "description": "For `delete`: permanently expunge (always asks the user)."},
                    "folder": {"type": "string", "description": "Destination folder path for `move` or `copy`."},
                    "targetAccount": {"type": "string", "description": "Destination account id for cross-account `move` or `copy`."},
                    "category": {"type": "string", "description": "Category name for `categorize`."},
                    "keyword": {"type": "string", "description": "Raw IMAP keyword for `categorize`."},
                    "on": {"type": "boolean", "description": "For `categorize`: true to add (default), false to remove."},
                    "due": {"type": "string", "description": "For `flag`: `today`, `tomorrow`, `thisWeek`, `nextWeek`, `none`, or `YYYY-MM-DD`."},
                    "reminder": {"type": "string", "description": "For `flag`: `YYYY-MM-DDTHH:MM` or `none`."},
                    "complete": {"type": "boolean", "description": "For `flag`: mark follow-up complete."},
                    "preset": {"type": "string", "enum": ["later", "tomorrow", "weekend", "nextWeek"], "description": "For `snooze`."},
                    "at": {"type": "string", "description": "For `snooze`: local date/time `YYYY-MM-DDTHH:MM` or `YYYY-MM-DD`."},
                    "until": {"type": "integer", "description": "For `snooze`: Unix timestamp."},
                    "always": {"type": "boolean", "description": "For `notJunk`: always trust sender."}
                },
                "required": ["keys", "action"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            false,
        ),
        tool(
            "manage_folder",
            "Manage mail folders",
            "Create, rename, delete, empty, or mark all messages read in a mail folder.",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["create", "rename", "delete", "empty", "markAllRead"]},
                    "account": {"type": "string"},
                    "folder": {"type": "string", "description": "Target folder path (for rename, delete, empty, markAllRead)."},
                    "name": {"type": "string", "description": "New folder name (for create or rename)."},
                    "parent": {"type": "string", "description": "Optional parent folder path (for create)."},
                    "permanent": {"type": "boolean", "description": "For `delete`: permanently delete instead of moving to Trash."},
                    "role": {"type": "string", "enum": ["trash", "junk"], "description": "For `empty`: empty Deleted Items or Junk by role."}
                },
                "required": ["action"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            false,
        ),
        // Calendar & Reminders
        tool(
            "create_event",
            "Create calendar event",
            "Create a new calendar event or meeting. Inviting `attendees` emails invitations and asks the user for approval.",
            json!({"type": "object", "properties": event_fields(vec![]), "required": ["summary", "start"], "additionalProperties": false}),
            false,
            false,
            false,
            true,
        ),
        tool(
            "update_event",
            "Update calendar event",
            "Edit an existing calendar event (or a single `occurrence` of a recurring series, or move it to another `calendar`).",
            json!({
                "type": "object",
                "properties": event_fields(vec![
                    ("uid", json!({"type": "string", "description": "Event UID (from `list_events` or `search_events`)."})),
                    ("occurrence", json!({"type": "integer", "description": "Unix timestamp of one occurrence in a recurring series."})),
                ]),
                "required": ["uid"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            true,
        ),
        tool(
            "delete_event",
            "Delete calendar event",
            "Delete a calendar event or one occurrence of a recurring series.",
            json!({
                "type": "object",
                "properties": {
                    "uid": {"type": "string"},
                    "account": {"type": "string"},
                    "occurrence": {"type": "integer", "description": "Delete only this occurrence (Unix seconds)."},
                    "notify": {"type": "boolean", "description": "Notify guests of cancellation (default true)."},
                    "message": {"type": "string", "description": "Optional cancellation note for guests."}
                },
                "required": ["uid"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            true,
        ),
        tool(
            "respond_to_invite",
            "Respond to meeting invitation",
            "Accept, tentatively accept, or decline a calendar meeting invitation (`uid`). Always asks the user before sending the RSVP.",
            json!({
                "type": "object",
                "properties": {
                    "uid": {"type": "string", "description": "Meeting UID (from `list_events`)."},
                    "answer": {"type": "string", "enum": ["accepted", "tentative", "declined"]},
                    "account": {"type": "string"},
                    "occurrence": {"type": "integer", "description": "Respond to a single occurrence of a recurring series."}
                },
                "required": ["uid", "answer"],
                "additionalProperties": false
            }),
            false,
            false,
            false,
            true,
        ),
        tool(
            "manage_reminder",
            "Dismiss or snooze reminder",
            "Dismiss one or all due reminders, or snooze a due reminder by minutes or time before start.",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["dismiss", "snooze"]},
                    "key": {"type": "string", "description": "Reminder key (from `list_reminders`; omit on `dismiss` to dismiss all due)."},
                    "minutes": {"type": "integer", "minimum": 1, "maximum": 40320, "description": "Minutes to snooze from now."},
                    "beforeStart": {"type": "integer", "minimum": 0, "maximum": 40320, "description": "Remind this many minutes before the event starts."}
                },
                "required": ["action"],
                "additionalProperties": false
            }),
            false,
            false,
            false,
            false,
        ),
        // Filters, Rules, Search Folders, Categories, Junk & Vacation
        tool(
            "create_rule",
            "Create mail filter rule",
            "Add a new local mail filter rule (auto-filing, categorizing, marking read, flagging, pinning, or deleting matching mail).",
            json!({"type": "object", "properties": {"rule": rule_schema.clone()}, "required": ["rule"], "additionalProperties": false}),
            false,
            false,
            false,
            false,
        ),
        tool(
            "update_rule",
            "Update or toggle mail rule",
            "Replace a local mail rule at `index` and/or enable/disable it.",
            json!({
                "type": "object",
                "properties": {
                    "index": {"type": "integer", "minimum": 0},
                    "rule": rule_schema,
                    "enabled": {"type": "boolean"}
                },
                "required": ["index"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            false,
        ),
        tool(
            "delete_rule",
            "Delete mail rule",
            "Remove a local mail filter rule by its `index` (from `list_rules`).",
            json!({"type": "object", "properties": {"index": {"type": "integer", "minimum": 0}}, "required": ["index"], "additionalProperties": false}),
            false,
            true,
            false,
            false,
        ),
        tool(
            "run_rules",
            "Run mail rules now",
            "Run all enabled mail rules (or one rule at `index`) over the current list or over Inbox/Sent (`inbox: true`).",
            json!({
                "type": "object",
                "properties": {
                    "index": {"type": "integer", "minimum": 0},
                    "inbox": {"type": "boolean", "description": "Run over Inbox (and Sent for sent-mail rules) instead of the current list."}
                },
                "additionalProperties": false
            }),
            false,
            false,
            false,
            false,
        ),
        tool(
            "manage_search_folder",
            "Manage saved search folders",
            "Create, edit, or delete a saved Search Folder (virtual folder backed by a search query).",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["create", "edit", "delete"]},
                    "name": {"type": "string"},
                    "newName": {"type": "string", "description": "For `edit`: rename the search folder."},
                    "query": {"type": "string", "description": "Search query (e.g. `is:unread has:attachment`). Required for `create`."}
                },
                "required": ["action", "name"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            false,
        ),
        tool(
            "manage_category",
            "Manage mail categories",
            "Create, edit, or delete a colour category (label/keyword).",
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["create", "edit", "delete"]},
                    "name": {"type": "string"},
                    "newName": {"type": "string"},
                    "color": {"type": "integer", "minimum": 0},
                    "keyword": {"type": "string", "description": "Optional IMAP keyword (e.g. `$label6`)."},
                    "at": {"type": "integer", "minimum": 0, "description": "Optional position in list (for `create`)."}
                },
                "required": ["action", "name"],
                "additionalProperties": false
            }),
            false,
            true,
            false,
            false,
        ),
        tool(
            "update_junk_list",
            "Update blocked or safe sender list",
            "Add or remove an email address or `@domain` from MailCraft's blocked or safe sender list.",
            json!({
                "type": "object",
                "properties": {
                    "list": {"type": "string", "enum": ["blocked", "safe"]},
                    "entry": {"type": "string", "description": "Email address or `@domain`."},
                    "on": {"type": "boolean", "description": "True to add (default), false to remove."}
                },
                "required": ["list", "entry"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            false,
        ),
        tool(
            "get_vacation",
            "Get out-of-office / automatic replies",
            "Fetch an account's current automatic reply (vacation / out-of-office) settings from its server.",
            json!({
                "type": "object",
                "properties": {
                    "account": {"type": "string"},
                    "refresh": {"type": "boolean", "description": "Ask the server for fresh settings (default true)."}
                },
                "additionalProperties": false
            }),
            true,
            false,
            true,
            true,
        ),
        tool(
            "set_vacation",
            "Set out-of-office / automatic replies",
            "Configure or turn off automatic out-of-office replies on the account's server. Enabling asks the user for approval.",
            json!({
                "type": "object",
                "properties": {
                    "account": {"type": "string"},
                    "enabled": {"type": "boolean"},
                    "subject": {"type": "string"},
                    "text": {"type": "string"},
                    "from": {"type": "string", "description": "Start date `YYYY-MM-DD`."},
                    "until": {"type": "string", "description": "End date `YYYY-MM-DD`."},
                    "fromTime": {"type": "string", "description": "Start time `HH:MM` or empty string for whole day."},
                    "untilTime": {"type": "string", "description": "End time `HH:MM` or empty string for whole day."},
                    "external": {"type": "string", "description": "Exchange: separate message for external senders."},
                    "outside": {"type": "string", "enum": ["all", "known", "none"], "description": "Exchange: who outside the org receives replies."}
                },
                "required": ["enabled"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            true,
        ),
        // Tasks
        tool(
            "create_task",
            "Create task",
            "Create a new to-do task in the default or named task list.",
            json!({"type": "object", "properties": task_fields(vec![]), "required": ["title"], "additionalProperties": false}),
            false,
            false,
            false,
            false,
        ),
        tool(
            "update_task",
            "Update task",
            "Edit an existing task (`uid`) or move it to another task `list`.",
            json!({"type": "object", "properties": task_fields(vec![("uid", json!({"type": "string"}))]), "required": ["uid"], "additionalProperties": false}),
            false,
            false,
            true,
            false,
        ),
        tool(
            "complete_task",
            "Complete or reopen task",
            "Mark a task completed (`done: true`, default) or reopen it (`done: false`).",
            json!({
                "type": "object",
                "properties": {
                    "uid": {"type": "string"},
                    "done": {"type": "boolean"}
                },
                "required": ["uid"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            false,
        ),
        tool(
            "delete_task",
            "Delete task",
            "Delete a task by its `uid`.",
            json!({"type": "object", "properties": {"uid": {"type": "string"}}, "required": ["uid"], "additionalProperties": false}),
            false,
            true,
            false,
            false,
        ),
        // Contacts
        tool(
            "create_contact",
            "Create contact",
            "Add a new contact to an address book.",
            json!({"type": "object", "properties": contact_fields(vec![]), "required": ["name"], "additionalProperties": false}),
            false,
            false,
            false,
            false,
        ),
        tool(
            "update_contact",
            "Update contact",
            "Edit an existing contact by `uid`.",
            json!({"type": "object", "properties": contact_fields(vec![("uid", json!({"type": "string"}))]), "required": ["uid"], "additionalProperties": false}),
            false,
            false,
            true,
            false,
        ),
        tool(
            "delete_contact",
            "Delete contact",
            "Delete a contact by `uid`.",
            json!({"type": "object", "properties": {"uid": {"type": "string"}}, "required": ["uid"], "additionalProperties": false}),
            false,
            true,
            false,
            false,
        ),
        // Notes
        tool(
            "create_note",
            "Create note",
            "Create a new sticky note (`color`: 0 blue, 1 green, 2 pink, 3 yellow, 4 white).",
            json!({
                "type": "object",
                "properties": {
                    "text": {"type": "string"},
                    "color": {"type": "integer", "minimum": 0, "maximum": 4},
                    "account": {"type": "string"}
                },
                "required": ["text"],
                "additionalProperties": false
            }),
            false,
            false,
            false,
            false,
        ),
        tool(
            "update_note",
            "Update note",
            "Edit an existing note's text or colour by `uid`.",
            json!({
                "type": "object",
                "properties": {
                    "uid": {"type": "string"},
                    "text": {"type": "string"},
                    "color": {"type": "integer", "minimum": 0, "maximum": 4}
                },
                "required": ["uid"],
                "additionalProperties": false
            }),
            false,
            false,
            true,
            false,
        ),
        tool(
            "delete_note",
            "Delete note",
            "Delete a note by `uid`.",
            json!({"type": "object", "properties": {"uid": {"type": "string"}}, "required": ["uid"], "additionalProperties": false}),
            false,
            true,
            false,
            false,
        ),
    ]
}

/// Map a typed MCP action tool call to `(engine_command_id, engine_params)`.
pub(super) fn map_action(name: &str, args: &Value) -> Option<Result<(&'static str, Value), String>> {
    let without_action = || -> Value {
        let mut obj = args.as_object().cloned().unwrap_or_default();
        obj.remove("action");
        Value::Object(obj)
    };
    let action_str = || args.get("action").and_then(Value::as_str).unwrap_or_default();
    match name {
        // Mail & Drafts
        "create_draft" => Some(Ok(("draft.create", args.clone()))),
        "reply_draft" => Some(Ok(("draft.reply", args.clone()))),
        "update_draft" => Some(Ok(("draft.update", args.clone()))),
        "delete_draft" => Some(Ok(("draft.delete", args.clone()))),
        "send_mail" => Some(Ok(("draft.send", args.clone()))),
        "organize_messages" => Some(Ok(("mail.organize", args.clone()))),
        "manage_folder" => Some(match action_str() {
            "create" => Ok(("folder.create", without_action())),
            "rename" => Ok(("folder.rename", without_action())),
            "delete" => Ok(("folder.delete", without_action())),
            "empty" => Ok(("folder.empty", without_action())),
            "markAllRead" => Ok(("mail.markAllRead", without_action())),
            other => Err(format!("unknown manage_folder action `{other}`")),
        }),
        // Calendar & Reminders
        "create_event" => Some(Ok(("event.create", args.clone()))),
        "update_event" => Some(Ok(("event.update", args.clone()))),
        "delete_event" => Some(Ok(("event.delete", args.clone()))),
        "respond_to_invite" => Some(Ok(("event.respond", args.clone()))),
        "manage_reminder" => Some(match action_str() {
            "dismiss" => Ok(("reminders.dismiss", without_action())),
            "snooze" => Ok(("reminders.snooze", without_action())),
            other => Err(format!("unknown manage_reminder action `{other}`")),
        }),
        // Filters, Rules, Search Folders, Categories, Junk & Vacation
        "create_rule" => Some(Ok(("rules.add", args.clone()))),
        "update_rule" => Some(Ok(("rules.update", args.clone()))),
        "delete_rule" => Some(Ok(("rules.delete", args.clone()))),
        "run_rules" => Some(Ok(("rules.run", args.clone()))),
        "manage_search_folder" => Some(match action_str() {
            "create" => Ok(("searchFolder.create", without_action())),
            "edit" => Ok(("searchFolder.edit", without_action())),
            "delete" => Ok(("searchFolder.delete", without_action())),
            other => Err(format!("unknown manage_search_folder action `{other}`")),
        }),
        "manage_category" => Some(match action_str() {
            "create" => Ok(("category.create", without_action())),
            "edit" => Ok(("category.edit", without_action())),
            "delete" => Ok(("category.delete", without_action())),
            other => Err(format!("unknown manage_category action `{other}`")),
        }),
        "update_junk_list" => Some(Ok(("junk.edit", args.clone()))),
        "get_vacation" => Some(Ok(("account.vacation", args.clone()))),
        "set_vacation" => Some(Ok(("account.setVacation", args.clone()))),
        // Tasks
        "create_task" => Some(Ok(("task.create", args.clone()))),
        "update_task" => Some(Ok(("task.update", args.clone()))),
        "complete_task" => Some(Ok(("task.complete", args.clone()))),
        "delete_task" => Some(Ok(("task.delete", args.clone()))),
        // Contacts
        "create_contact" => Some(Ok(("contact.create", args.clone()))),
        "update_contact" => Some(Ok(("contact.update", args.clone()))),
        "delete_contact" => Some(Ok(("contact.delete", args.clone()))),
        // Notes
        "create_note" => Some(Ok(("note.create", args.clone()))),
        "update_note" => Some(Ok(("note.update", args.clone()))),
        "delete_note" => Some(Ok(("note.delete", args.clone()))),
        _ => None,
    }
}
