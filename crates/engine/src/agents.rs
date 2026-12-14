//! What AI agents read here (issue #255): accounts, folders, messages, threads, attachment
//! previews, drafts, outbox, search (keyword & semantic snapshot), calendars, events, free time,
//! reminders, tasks, contacts, notes, rules, search folders, categories, junk lists, people,
//! everything with one person, and local storage status.
//!
//! Nothing here changes any mail or window state: no message is marked read, the window's folder,
//! search, selection, compose and reading pane stay untouched, and nothing is asked of a server.
//! Changes go through engine commands, which enforce MailCraft's user-consent and hidden-account
//! rules.

use mailcraft_model::summary::{MessageKey, Summary};
use serde_json::{Value, json};

use crate::Session;

mod mail;
mod organize;
mod pim;
mod schemas;
mod semantic;

pub use schemas::{AGENT_TOOLS, AgentTool, agent_tool_list};
pub use semantic::{AgentSemanticItem, AgentSemanticSnapshot, SemanticMode, SemanticSource};

/// The most messages one answer lists.
pub const MESSAGES_MAX: usize = 200;
/// The most characters of a message's or attachment's text one answer holds.
pub const TEXT_MAX: usize = 100_000;
/// The longest a span of days asked for the calendar may be.
pub(super) const DAYS_MAX: i64 = 366;
/// The most people one answer lists.
pub(super) const PEOPLE_MAX: usize = 50;

/// A number argument within `0..=most`, else `default`.
pub(super) fn count(args: &Value, name: &str, default: usize, most: usize) -> usize {
    args.get(name).and_then(Value::as_u64).map_or(default, |n| usize::try_from(n).unwrap_or(most).min(most))
}

/// The folder of `folders` at `path`.
pub(super) fn by_path<'a>(folders: &'a [mailcraft_model::Folder], path: &str) -> Option<&'a mailcraft_model::Folder> {
    folders.iter().find(|f| f.path == path)
}

pub(super) fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn flag(args: &Value, name: &str) -> Option<bool> {
    args.get(name).and_then(Value::as_bool)
}

impl Session {
    /// Whether agents may ask to run the command `id` at all (the window asks the user about
    /// each, unless the user always allows it): one there is, and not one of the agents' own
    /// settings, which only the user changes. Its label, to ask about it by.
    pub fn agent_command(&self, id: &str) -> Result<&'static str, String> {
        let registry = self.registry();
        let label = registry.get(id).map(|spec| spec.label).ok_or_else(|| format!("no command `{id}` (list_commands has them)"))?;
        if id.starts_with("options.agents") {
            return Err("agents' own settings are the user's to change, in File › Options".into());
        }
        Ok(label)
    }

    /// Whether an agent may ask to run the command `id` with `params` now: commands let in
    /// (File › Options › AI agents), [`Session::agent_command`]'s, and nothing of an account kept
    /// from agents named in its params. Its label, to ask about it by.
    pub fn agent_may_run(&self, id: &str, params: &Value) -> Result<&'static str, String> {
        if !self.prefs.agents_run {
            return Err(
                "MailCraft lets AI agents read only: the user lets them ask to run commands in File › Options › AI agents › Let AI agents ask to run commands"
                    .into(),
            );
        }
        let label = self.agent_command(id)?;
        if let Some(a) = self.agent_hidden_in(params, 0) {
            return Err(format!("the account `{a}` is kept from AI agents"));
        }
        // Refused as things are: said now, not once the user has allowed it (issue #469).
        if let Some(check) = self.registry().get(id).and_then(|c| c.checks) {
            check(self, params).map_err(|e| e.to_string())?;
        }
        Ok(label)
    }

    /// Whether agents read the account `id`: not one kept from them.
    pub fn agent_sees(&self, id: &str) -> bool {
        !self.prefs.agents_hidden.iter().any(|a| a == id)
    }

    /// An account kept from agents that `v` names: its id, or a key of one of its messages,
    /// folders or items (`work:…`), anywhere in it.
    fn agent_hidden_in(&self, v: &Value, depth: usize) -> Option<String> {
        if depth > 32 {
            return self.prefs.agents_hidden.first().cloned();
        }
        match v {
            Value::String(s) => {
                self.prefs.agents_hidden.iter().find(|a| s == *a || s.strip_prefix(a.as_str()).is_some_and(|r| r.starts_with([':', '|']))).cloned()
            }
            Value::Array(a) => a.iter().find_map(|x| self.agent_hidden_in(x, depth + 1)),
            Value::Object(o) => o.values().find_map(|x| self.agent_hidden_in(x, depth + 1)),
            _ => None,
        }
    }

    /// Run the agents' read-only tool `tool` with `args`: what it read, or why it couldn't. An
    /// account kept from agents is left out of all of it, as if it weren't there.
    pub fn agent_read(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        match tool {
            "list_accounts" => {
                let mut v = self.run("account.list", &json!({})).map_err(|e| e.to_string())?;
                if let Value::Array(list) = &mut v {
                    list.retain(|a| a["account"].as_str().is_some_and(|id| self.agent_sees(id)));
                }
                Ok(v)
            }
            "list_messages" => self.agent_messages(args),
            "search_mail" => self.agent_search(args),
            "read_message" => self.agent_message(args),
            "read_thread" => self.agent_thread(args),
            "preview_attachment" => self.agent_preview_attachment(args),
            "list_drafts" => Ok(self.agent_drafts(args)),
            "list_outbox" => Ok(self.agent_outbox(args)),
            "list_calendars" => Ok(self.agent_calendars(args)),
            "list_events" => self.agent_events(args),
            "search_events" => self.agent_search_events(args),
            "find_free_time" => self.agent_free_time(args),
            "list_reminders" => Ok(self.agent_reminders()),
            "list_tasks" => Ok(self.agent_tasks(args)),
            "list_task_lists" => Ok(self.agent_task_lists(args)),
            "find_people" => self.agent_find_people(args),
            "list_contacts" => Ok(self.agent_contacts(args)),
            "list_notes" => Ok(self.agent_notes(args)),
            "everything_with" => self.agent_person(args),
            "list_rules" => Ok(self.agent_rules(args)),
            "list_search_folders" => Ok(self.agent_search_folders()),
            "list_categories" => Ok(self.agent_categories()),
            "list_junk_lists" => Ok(self.agent_junk_lists()),
            "storage_status" => Ok(self.agent_storage_status()),
            other => Err(format!("no tool `{other}`")),
        }
    }

    /// A message's summary as agents read it.
    pub fn agent_summary(&self, m: &Summary) -> Value {
        let folder = self.account(&m.key.account).and_then(|a| by_path(&a.folders, &m.key.folder)).map(|f| f.display_name()).unwrap_or_default();
        json!({
            "key": m.key.to_id(),
            "account": m.key.account,
            "folder": m.key.folder,
            "folderName": folder,
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "subject": m.subject,
            "preview": m.preview,
            "unread": !m.flags.seen,
            "flagged": m.flags.flagged,
            "pinned": m.flags.pinned(),
            "categories": self.categories_of(m),
            "attachments": m.has_attachments,
        })
    }

    /// The account `id` names, when agents read it; else as if there were none.
    pub(super) fn agent_account(&self, id: &str) -> Result<&crate::AccountState, String> {
        self.account(id).filter(|_| self.agent_sees(id)).ok_or_else(|| format!("no account `{id}`"))
    }

    /// Resolve a message key argument, refusing hidden accounts as if the message did not exist.
    pub(super) fn agent_message_key(&self, args: &Value) -> Result<MessageKey, String> {
        let id = text(args, "key").ok_or("say which message (its key)")?;
        let key = MessageKey::from_id(id).ok_or_else(|| format!("`{id}` isn't a message's key"))?;
        if !self.agent_sees(&key.account) {
            return Err(format!("no message `{id}`"));
        }
        Ok(key)
    }
}
