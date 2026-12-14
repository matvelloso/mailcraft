//! JSON Schemas and metadata for MailCraft's read-only agent tools.

use serde_json::{Value, json};

/// A tool: its name, title, what it does, and its arguments (a JSON schema).
pub struct AgentTool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
}

fn none() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

fn object(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// Every read-only tool served directly by the engine (works both with MailCraft open and closed).
pub const AGENT_TOOLS: &[AgentTool] = &[
    AgentTool {
        name: "list_accounts",
        title: "Accounts and folders",
        description: "The mail accounts in MailCraft, each with its folders: their paths (to name a folder in other tools), names, roles (inbox, sent, drafts…) and how many messages and unread ones they hold.",
        schema: none,
    },
    AgentTool {
        name: "list_messages",
        title: "Messages in a folder",
        description: "The messages in one folder, newest first: each one's key (for read_message, read_thread, reply_draft, organize_messages), date, sender, recipients, subject, preview, categories, and flags. Reading them changes nothing.",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "The account's id (list_accounts); default: the first account."},
                    "folder": {"type": "string", "description": "The folder's path (list_accounts); default: the account's Inbox."},
                    "unreadOnly": {"type": "boolean", "description": "Only unread messages (default false)."},
                    "flaggedOnly": {"type": "boolean", "description": "Only flagged messages (default false)."},
                    "limit": {"type": "integer", "description": "How many, at most (default 50, 200 at most)."},
                    "offset": {"type": "integer", "description": "How many of the newest to skip (default 0)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "search_mail",
        title: "Search mail",
        description: "Search messages across visible accounts and folders. Supports full MailCraft query syntax (from:, to:, subject:, has:attachment, is:unread, is:flagged, received:2026-11, before:/after:, category:, -word, \"phrase\"), plus optional `mode`: \"keyword\" (default), \"semantic\" (offline local E5 embeddings by meaning), or \"hybrid\" (RRF fusion of keyword + semantic).",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "What to search for: keyword query, natural-language concept, or structured filters combined with text."},
                    "mode": {"type": "string", "enum": ["keyword", "semantic", "hybrid"], "description": "Search mode: keyword (default), semantic (by meaning via local model), or hybrid (fused keyword + semantic)."},
                    "account": {"type": "string", "description": "Only this account (its id)."},
                    "folder": {"type": "string", "description": "Only this folder (its path; requires account)."},
                    "limit": {"type": "integer", "description": "How many, at most (default 50, 200 at most)."}
                }),
                &["query"],
            )
        },
    },
    AgentTool {
        name: "read_message",
        title: "Read a message",
        description: "One message by its key (from list_messages or search_mail): sender, recipients, date, subject, Message-ID, threading headers, categories, decoded text, and attached files. Never marks the message read.",
        schema: || object(json!({"key": {"type": "string", "description": "The message's key."}}), &["key"]),
    },
    AgentTool {
        name: "read_thread",
        title: "Read a conversation thread",
        description: "All visible messages belonging to the same conversation thread as `key`, ordered oldest to newest, with their decoded text and attachment metadata. Never marks messages read.",
        schema: || {
            object(
                json!({
                    "key": {"type": "string", "description": "The key of any message in the thread."},
                    "limit": {"type": "integer", "description": "Maximum messages to include (default 50, max 100)."}
                }),
                &["key"],
            )
        },
    },
    AgentTool {
        name: "preview_attachment",
        title: "Preview an attachment as text",
        description: "Extract a read-only plain text preview of a message attachment (text, HTML, CSV, JSON, code, PDF, Word, Excel, OpenDocument, or attached .eml message) by message `key` and attachment `index` (from read_message).",
        schema: || {
            object(
                json!({
                    "key": {"type": "string", "description": "The message's key."},
                    "index": {"type": "integer", "description": "The attachment's index (from read_message's attachments list)."}
                }),
                &["key", "index"],
            )
        },
    },
    AgentTool {
        name: "list_drafts",
        title: "List drafts",
        description: "List saved drafts across visible accounts' Drafts folders, plus any open unsent compose windows.",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "limit": {"type": "integer", "description": "Maximum saved drafts to return (default 50, max 200)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_outbox",
        title: "List Outbox",
        description: "List messages queued in the Outbox across visible accounts (pending send, scheduled Delay Delivery, or refused/failed items).",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "Only this account (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_calendars",
        title: "List calendars",
        description: "List all calendars across visible accounts with id, name, color, default flag, readOnly status, and visibility.",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "Only this account (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_events",
        title: "Calendar events",
        description: "Events in the user's calendars from one day to another (each occurrence of a series expanded): uid, title, start/end, location, allDay, organizer, guests, yourAnswer, notes, and calendarId. Default: today and the six days after.",
        schema: || {
            object(
                json!({
                    "from": {"type": "string", "description": "First day, YYYY-MM-DD (default: today)."},
                    "to": {"type": "string", "description": "Last day, YYYY-MM-DD (default: six days after `from`; a year at most)."},
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "calendar": {"type": "string", "description": "Only this calendar id or name (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "search_events",
        title: "Search calendar events",
        description: "Search calendar events across visible accounts using MailCraft's calendar search syntax (words, \"phrases\", location:, subject:, notes:, organizer:/from:, attendee:/to:, category:, is:private, is:recurring, after:/before: YYYY-MM-DD).",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "Calendar search query (empty returns matching events by `when`)."},
                    "when": {"type": "string", "enum": ["all", "upcoming", "past"], "description": "Filter by time relative to now (default: all)."},
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "calendar": {"type": "string", "description": "Only this calendar id or name (optional)."},
                    "limit": {"type": "integer", "description": "Maximum events to return (default 50, max 200)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "find_free_time",
        title: "Find free time slots",
        description: "Find available free time slots across visible calendars within a date range, respecting working hours and excluding busy/tentative/out-of-office events.",
        schema: || {
            object(
                json!({
                    "from": {"type": "string", "description": "First day, YYYY-MM-DD (default: today)."},
                    "to": {"type": "string", "description": "Last day, YYYY-MM-DD (default: 6 days after `from`; max 60 days)."},
                    "minutes": {"type": "integer", "description": "Minimum slot length in minutes (default 30, 15 to 480)."},
                    "workHoursOnly": {"type": "boolean", "description": "Restrict slots to the user's configured work days and work hours (default true)."},
                    "account": {"type": "string", "description": "Only check calendars of this account (optional)."},
                    "limit": {"type": "integer", "description": "Maximum free slots to return (default 20, max 100)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_reminders",
        title: "Due reminders",
        description: "List currently due calendar, task, and flagged-message reminders across visible accounts.",
        schema: none,
    },
    AgentTool {
        name: "list_tasks",
        title: "Tasks",
        description: "The user's tasks across visible accounts: uid, title, due day, status, percent, priority, categories, done flag, task list, and notes. A search narrows them.",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "Words in title, notes, or categories (default: all tasks)."},
                    "done": {"type": "boolean", "description": "Include completed tasks (default false)."},
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "list": {"type": "string", "description": "Only this task list id (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_task_lists",
        title: "Task lists",
        description: "List task lists across visible accounts (id, name, account, default, readOnly).",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "Only this account (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "find_people",
        title: "Find people",
        description: "People whose name or address starts so, from the user's address books and the mail and meetings they've had with them, best known first: name and address.",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "The start of a name, a word of it, or of an address."},
                    "limit": {"type": "integer", "description": "How many, at most (default 10, 50 at most)."}
                }),
                &["query"],
            )
        },
    },
    AgentTool {
        name: "list_contacts",
        title: "Contacts",
        description: "List full contact cards from visible address books (uid, name, emails, phones, addresses, org, title, birthday, categories, note).",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "Filter by name, email, organization, or notes (optional)."},
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "limit": {"type": "integer", "description": "Maximum contacts to return (default 100, max 500)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_notes",
        title: "Notes",
        description: "List notes across visible accounts (uid, account, text, color, modified timestamp, attached files).",
        schema: || {
            object(
                json!({
                    "query": {"type": "string", "description": "Filter notes by text (optional)."},
                    "account": {"type": "string", "description": "Only this account (optional)."},
                    "limit": {"type": "integer", "description": "Maximum notes to return (default 100, max 500)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "everything_with",
        title: "Everything with one person",
        description: "Everything here with one person, by their address: conversations (each with its messages' keys), files and links in them, meetings they organize or are invited to, and the others on that mail. A search narrows it.",
        schema: || {
            object(
                json!({
                    "email": {"type": "string", "description": "Their address."},
                    "query": {"type": "string", "description": "A search narrowing every part, as search_mail's."}
                }),
                &["email"],
            )
        },
    },
    AgentTool {
        name: "list_rules",
        title: "Mail filters and rules",
        description: "List client-side mail filter rules (index, name, account, enabled, sent, stop, matchAll, conditions, actions) and any cached server rules for visible accounts.",
        schema: || {
            object(
                json!({
                    "account": {"type": "string", "description": "Filter rules applying to this account (optional)."}
                }),
                &[],
            )
        },
    },
    AgentTool {
        name: "list_search_folders",
        title: "Saved Search Folders",
        description: "List saved Search Folders (named dynamic search filters) with name and query.",
        schema: none,
    },
    AgentTool {
        name: "list_categories",
        title: "Categories and tags",
        description: "List all configured mail/calendar/task categories (name, keyword, color) plus unlisted IMAP keywords currently in use.",
        schema: none,
    },
    AgentTool {
        name: "list_junk_lists",
        title: "Blocked and safe senders",
        description: "List blocked senders/domains and safe (never-block) senders/domains.",
        schema: none,
    },
    AgentTool {
        name: "storage_status",
        title: "Local storage and encryption status",
        description: "Report local storage at-rest encryption status (enabled, unlocked, mode, algorithm, KDF) and per-visible-account local cache sizes.",
        schema: none,
    },
];

/// The tools' definitions as MCP lists them (`name`, `title`, `description`, `inputSchema`, read
/// only).
pub fn agent_tool_list() -> Vec<Value> {
    AGENT_TOOLS
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": {"title": t.title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
            })
        })
        .collect()
}
