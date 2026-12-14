//! `mailcraft-cli mcp` (issue #255): MailCraft's MCP server, newline-delimited JSON-RPC on stdin
//! and stdout (the Craft apps' `craft-mcp-server`), for AI assistants on this computer (Claude
//! Desktop, Claude Code…).
//!
//! Before each tool call it looks for the MailCraft that has the same data folder open and lets
//! agents in (File › Options › AI agents): its control channel's connection file and token in
//! the data folder (`craft-control`'s agents). There it reads the mail, calendar, tasks, contacts,
//! notes, drafts, rules and storage status as the window has them, runs local semantic/hybrid
//! search off the UI thread, runs typed action tools or `execute_command` once the user allowed
//! them in the window, and inspects the window. With no such MailCraft, and agents let in by its
//! settings, it opens the data folder (including encrypted at-rest storage) for that one read or
//! local semantic search call with the user's settings (hidden accounts respected) and closes it
//! immediately afterward. Logs go to stderr; stdout carries the protocol alone.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use craft_control::Effect;
use craft_control::agents::find_window;
use craft_control::client::{CallError, Connection, Request, Waits};
use craft_mcp_server::{Info, Server, Tools, text_result};
use mailcraft_engine::store::Store;
use mailcraft_engine::{Prefs, Session};
use serde_json::{Value, json};

mod actions;
mod semantic;
#[cfg(test)]
mod tests;

const INFO: Info = Info { name: "mailcraft", title: "MailCraft", version: env!("CARGO_PKG_VERSION"), max_line: 4 << 20 };

/// How long a command waits for the user's answer in the window: a minute past the ten minutes
/// the window waits for it, so the window's own answer (refused, unanswered) comes back.
const ANSWER_WAIT: Duration = Duration::from_secs(660);
/// The largest settings file read.
const SETTINGS_MAX: u64 = 64 << 20;
/// How long the data folder is waited for when it looks open elsewhere, and how often it's tried.
const OPEN_WAIT: Duration = Duration::from_secs(2);
const OPEN_POLL: Duration = Duration::from_millis(100);

/// Said when MailCraft's settings don't let agents in.
const NOT_LET_IN: &str =
    "MailCraft doesn't let AI agents in: the user turns that on in MailCraft, File › Options › AI agents › Let AI agents use MailCraft";

fn app() -> craft_control::auth::App {
    craft_control::auth::App {
        name: "MailCraft",
        data_dir: || None,
        env: |name| std::env::var_os(format!("MAILCRAFT_{name}")),
        utc: |secs| secs.to_string(),
        default_port: 0,
    }
}

/// MailCraft's settings in `root` (`ui.json`), as JSON; nothing when there are none to read.
pub(crate) fn saved_settings(root: &Path) -> Value {
    let path = root.join("ui.json");
    let read = std::fs::metadata(&path).ok().filter(|m| m.len() < SETTINGS_MAX).and_then(|_| std::fs::read(&path).ok());
    read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// MailCraft's settings in `root`, when they let agents in. Which accounts are kept from them
/// must be read: settings that don't say are refused, never taken as none kept.
fn agents_prefs(root: &Path) -> Result<Prefs, String> {
    let saved = saved_settings(root);
    let saved = saved.get("prefs").filter(|p| p.get("agents").and_then(Value::as_bool) == Some(true)).ok_or(NOT_LET_IN)?;
    match Prefs::from_saved(saved) {
        Some((p, unread)) if !unread.iter().any(|n| n.starts_with("agents")) => Ok(p),
        _ => Err("MailCraft's settings for AI agents couldn't be read: the user sets them again in File › Options › AI agents".into()),
    }
}

/// The tools only the open window has (in addition to all typed action tools in [`actions`]).
const WINDOW_TOOLS: [&str; 4] = ["execute_command", "list_commands", "inspect", "screenshot"];

/// The open window's control channel, kept while it's the same window: port, token, process.
struct WindowLink {
    key: (u16, String, u32),
    connection: Connection,
}

/// MailCraft's MCP tool suite: engine read tools, local semantic/hybrid search, typed action
/// tools, and the open window's escape-hatch/inspection tools.
struct MailTools {
    root: PathBuf,
    files: PathBuf,
    window: Option<WindowLink>,
    /// The organisation's profile (issue #245), read once: its locks hold here too.
    organisation: mailcraft_engine::policy::Organisation,
    /// Cached offline semantic search engine (reuses loaded E5 Small model across calls).
    semantic: semantic::SemanticEngine,
    /// Optional explicit storage key (used in tests without touching process environment).
    #[cfg(test)]
    storage_key: Option<mailcraft_engine::store::StorageKey>,
}

impl MailTools {
    fn new(root: PathBuf, files: PathBuf) -> MailTools {
        MailTools {
            root,
            files,
            window: None,
            organisation: mailcraft_engine::policy::Organisation::default(),
            semantic: semantic::SemanticEngine::default(),
            #[cfg(test)]
            storage_key: None,
        }
    }

    /// The MailCraft that has this data folder open and lets agents in now, if one does: its
    /// control channel, made afresh when the window changed.
    fn find_window(&mut self) -> Result<Option<&mut Connection>, String> {
        let Some(w) = find_window(&self.root, "MailCraft")? else {
            self.window = None;
            return Ok(None);
        };
        let key = (w.port, w.token.clone(), w.pid);
        if self.window.as_ref().is_none_or(|l| l.key != key) {
            let mut connection = Connection::new(app(), &w.addr(), Some(&w.token)).with_document("mailbox");
            connection.set_waits(Waits { pending: ANSWER_WAIT, ..Waits::default() });
            self.window = Some(WindowLink { key, connection });
        }
        Ok(self.window.as_mut().map(|l| &mut l.connection))
    }

    /// Ask the open window `method` with `params`.
    fn ask_window(c: &mut Connection, method: &str, params: Value) -> Result<Value, String> {
        let changes = method == "engine.execute";
        let what = match params.get("command").and_then(Value::as_str) {
            Some(cmd) if changes => format!("`{method}` ({cmd})"),
            _ => format!("`{method}`"),
        };
        // A change is never sent twice: the window may have run it.
        let request =
            Request { method: method.into(), params, what, effect: if changes { Effect::Changes } else { Effect::ReadsOnly }, once: changes };
        c.call(request).map_err(|e| match e {
            // The library's own words name a way of starting a Craft app that MailCraft doesn't have.
            CallError::NotRunning(_) => "MailCraft closed, or stopped letting AI agents in, before this call: nothing ran".into(),
            CallError::Lost(_) => "MailCraft stopped answering during this call (it closed, or AI agents were turned off), after running it or not: look before trying a change again".into(),
            other => other.message().to_string(),
        })
    }

    /// Open a configured read-only session with user prefs and org policy enforced.
    fn open_configured_session(&self) -> Result<(Store, Session), String> {
        let prefs = agents_prefs(&self.root)?;
        let (store, mut s) = self.open_here()?;
        // Weeks from the first day chosen in the app (issue #444): `received:thisweek` as there.
        let first = prefs.first_day;
        s.prefs = prefs;
        s.set_first_day(first);
        // AI agents turned off by the organisation stay off, whatever the person's setting. Only
        // that is looked at: its profile put into the session would put in its signatures, and
        // write the accounts' settings, in a call that only reads.
        let domains: Vec<String> = s.accounts.iter().map(|a| mailcraft_engine::policy::domain_of(&a.config.email)).collect();
        let locked_off = self.organisation.effective(&domains).settings.get("agents").is_some_and(|g| g.locked && g.value == Value::Bool(false));
        if !s.prefs.agents || locked_off {
            return Err(NOT_LET_IN.into());
        }
        Ok((store, s))
    }

    /// Read the data folder here, for this one call: MailCraft isn't open on it with agents let in.
    fn here(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let (store, mut s) = self.open_configured_session()?;
        let read = s.agent_read(tool, args);
        // The session and the store close here: the files are MailCraft's again.
        drop((s, store));
        read
    }

    /// Run a local offline semantic or hybrid search when MailCraft isn't open.
    fn here_semantic(&mut self, args: &Value, default_all_sources: bool) -> Result<Value, String> {
        let (store, mut s) = self.open_configured_session()?;
        let snap = s.agent_semantic_snapshot(args, default_all_sources)?;
        // Drop the session before running inference, keeping only the store handle needed for body reads/cache.
        drop(s);
        let result = self.semantic.run(&store, &snap);
        drop(store);
        result
    }

    /// The data folder opened here, every account's mail with it: an account whose mail can't be
    /// read fails the call, rather than reading as if it had none. A store closed a moment ago may
    /// still be letting go of a data file (one being sealed as it closed), which looks like
    /// MailCraft having it: a moment's wait before saying so.
    fn open_here(&self) -> Result<(Store, Session), String> {
        let open_there =
            "MailCraft has its data folder open but isn't letting AI agents in at the moment: the user turns that on in File › Options › AI agents";
        #[cfg(test)]
        let storage_key = match &self.storage_key {
            Some(k) => Some(k.clone()),
            None => crate::storage::resolve_key(&self.root, false, false)?,
        };
        #[cfg(not(test))]
        let storage_key = crate::storage::resolve_key(&self.root, false, false)?;
        let mut waited = Duration::ZERO;
        loop {
            // The session reads each account's folders as it opens, and one it couldn't read it
            // takes as having none: what the store has now must be what the session took, or
            // it's opened again. (`Err(None)`: not read whole yet, for no reason said.)
            let opened = Store::open_packed_with_key(&self.root, &self.files, storage_key.as_ref()).map_err(Some).and_then(|store| {
                let s = Session::open(Some(store.clone()), crate::clock());
                for a in &s.accounts {
                    let folders = store.load_folders(&a.config.id).map_err(Some)?;
                    if folders.len() != a.folders.len() {
                        return Err(None);
                    }
                }
                Ok((store, s))
            });
            match opened {
                Ok(here) => return Ok(here),
                Err(Some(e)) if e.is_locked() => return Err(e.to_string()),
                Err(_) if waited < OPEN_WAIT => {
                    std::thread::sleep(OPEN_POLL);
                    waited += OPEN_POLL;
                }
                Err(Some(e)) if e.is_open_elsewhere() => return Err(open_there.into()),
                Err(Some(e)) => return Err(e.to_string()),
                Err(None) => return Err(open_there.into()),
            }
        }
    }

    fn run(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let search_mail_semantic = name == "search_mail" && matches!(args.get("mode").and_then(Value::as_str), Some("semantic" | "hybrid"));
        let is_semantic = name == "semantic_search" || search_mail_semantic;
        let default_all_sources = name == "semantic_search";

        let Some(w) = self.find_window()? else {
            if WINDOW_TOOLS.contains(&name) || actions::is_action_tool(name) {
                return Err(format!("{name} needs MailCraft's window: open MailCraft and let AI agents in there (File › Options › AI agents)"));
            }
            if is_semantic {
                return self.here_semantic(args, default_all_sources);
            }
            return self.here(name, args);
        };

        if is_semantic {
            return Self::ask_window(w, "agents.semantic", json!({"args": args, "defaultAll": default_all_sources}));
        }
        if let Some(mapped) = actions::map_action(name, args) {
            let (command, params) = mapped?;
            return Self::ask_window(w, "engine.execute", json!({"command": command, "params": params}));
        }
        match name {
            "execute_command" => {
                let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
                Self::ask_window(w, "engine.execute", json!({"command": text("command"), "params": params}))
            }
            "list_commands" => Self::ask_window(w, "engine.commands", json!({"search": text("search")})),
            "inspect" => Self::ask_window(w, "ui.inspect", json!({})),
            "screenshot" => Self::ask_window(w, "ui.screenshot", json!({})),
            tool => Self::ask_window(w, "agents.read", json!({"tool": tool, "args": args})),
        }
    }
}

impl Tools for MailTools {
    fn instructions(&self) -> String {
        "MailCraft is the user's local-first mail, calendar, tasks, contacts, and notes client (with optional AES-256-GCM encrypted local storage). \
         Read-only tools work whether MailCraft is open or closed and change nothing (messages are never marked read): \
         list_accounts, list_messages, search_mail (keyword, semantic, or hybrid), semantic_search (offline Multilingual E5 Small across mail, events, tasks, and notes), \
         read_message, read_thread, preview_attachment, list_drafts, list_outbox, list_calendars, list_events, search_events, find_free_time, \
         list_reminders, list_tasks, list_task_lists, find_people, list_contacts, list_notes, everything_with, list_rules, list_search_folders, \
         list_categories, list_junk_lists, and storage_status. \
         With MailCraft open and AI agents allowed to ask to run commands (File › Options › AI agents), typed action tools cover the full workflow: \
         drafts & sending (create_draft, reply_draft, update_draft, delete_draft, send_mail), mail & folder organization (organize_messages, manage_folder), \
         calendar & reminders (create_event, update_event, delete_event, respond_to_invite, manage_reminder), \
         filters & mailbox automation (create_rule, update_rule, delete_rule, run_rules, manage_search_folder, manage_category, update_junk_list, get_vacation, set_vacation), \
         tasks, contacts, and notes (create/update/complete/delete), plus list_commands, execute_command, inspect, and screenshot. \
         MailCraft asks the user for approval in its window before executing actions (sending mail, RSVP'ing, and permanent deletes always ask); respect Deny. \
         Accounts hidden from AI agents are excluded from all reads, semantic search, and actions."
            .into()
    }

    fn list(&mut self) -> Vec<Value> {
        let mut tools = mailcraft_engine::agents::agent_tool_list();
        tools.push(semantic::tool_schema());
        tools.extend(actions::action_tool_list());
        let read = |name: &str, title: &str, desc: &str, schema: Value| {
            json!({"name": name, "title": title, "description": desc, "inputSchema": schema,
                   "annotations": {"title": title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}})
        };
        let none = json!({"type": "object", "properties": {}, "additionalProperties": false});
        tools.push(json!({
            "name": "execute_command",
            "title": "Run a MailCraft command",
            "description": "Escape hatch to run any of MailCraft's engine commands (list_commands lists all of them and their params) in its open window. Prefer the dedicated typed tools when available. The user is asked in MailCraft's window first unless always allowed.",
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string", "description": "The command's id (`mail.flag`, `event.create`…)."},
                "params": {"type": "object", "description": "Its params, as list_commands describes them."}
            }, "required": ["command"], "additionalProperties": false},
            "annotations": {"title": "Run a MailCraft command", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true},
        }));
        tools.push(read(
            "list_commands",
            "MailCraft's commands",
            "Every command MailCraft has (those whose id, label or place has `search`): id, label, where it is in the window, its params, whether it can run now, and whether agents run it without the user being asked.",
            json!({"type": "object", "properties": {"search": {"type": "string", "description": "Words of the id, label or place."}}, "additionalProperties": false}),
        ));
        tools.push(read(
            "inspect",
            "What MailCraft shows",
            "What MailCraft's window shows now: Mail, Calendar, People, Tasks or Notes, the folder, the search, what's selected and open, the message being written, a dialog, and the commands waiting for the user.",
            none.clone(),
        ));
        tools.push(read("screenshot", "Picture of MailCraft", "A picture of MailCraft's window as it is now (PNG).", none));
        tools
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        match self.run(name, args) {
            Ok(v) if name == "screenshot" => match v.get("png").and_then(Value::as_str) {
                Some(png) => json!({"content": [
                    {"type": "image", "data": png, "mimeType": "image/png"},
                    {"type": "text", "text": format!("MailCraft's window, {}×{}", v["width"], v["height"])},
                ]}),
                None => text_result("the window sent no picture", true),
            },
            Ok(v) => text_result(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
            Err(e) => text_result(e, true),
        }
    }
}

/// Serve MCP on stdin and stdout until the client closes them.
pub(crate) fn serve(root: PathBuf, files: PathBuf) -> Result<(), String> {
    let mut tools = MailTools::new(root, files);
    tools.organisation = crate::organisation();
    let mut server = Server::new(INFO, tools);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let served = server.serve(stdin.lock(), stdout.lock());
    let _ = std::io::stdout().flush();
    served.map_err(|e| e.to_string())
}
