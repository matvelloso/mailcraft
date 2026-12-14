//! Read-only mail tools for AI agents: listing messages, reading messages and conversation
//! threads, previewing attachments, searching mail, and inspecting drafts and the Outbox.

use std::collections::HashSet;

use mailcraft_model::FolderRole;
use mailcraft_model::summary::{MessageKey, SharedSummary};
use mailcraft_model::thread::{base_subject, norm_id};
use serde_json::{Value, json};

use super::{MESSAGES_MAX, TEXT_MAX, by_path, count, flag, text};
use crate::Session;

const THREAD_MAX: usize = 100;

impl Session {
    pub(super) fn agent_messages(&mut self, args: &Value) -> Result<Value, String> {
        let account = match text(args, "account") {
            Some(a) => self.agent_account(a)?,
            None => self.accounts.iter().find(|a| self.agent_sees(&a.config.id)).ok_or("no accounts yet")?,
        };
        let id = account.config.id.clone();
        let folder = match text(args, "folder") {
            Some(f) => by_path(&account.folders, f).map(|f| f.path.clone()).ok_or_else(|| format!("no folder `{f}` in {id}"))?,
            None => account.folder(FolderRole::Inbox).map(|f| f.path.clone()).ok_or("the account has no Inbox")?,
        };
        let unread_only = flag(args, "unreadOnly").unwrap_or(false);
        let flagged_only = flag(args, "flaggedOnly").unwrap_or(false);
        let (limit, offset) = (count(args, "limit", 50, MESSAGES_MAX), count(args, "offset", 0, usize::MAX));
        let mut list: Vec<SharedSummary> = self
            .folder_state(&id, &folder)
            .messages
            .iter()
            .filter(|m| !m.flags.deleted && (!unread_only || !m.flags.seen) && (!flagged_only || m.flags.flagged))
            .cloned()
            .collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.date));
        let total = list.len();
        let messages: Vec<Value> = list.iter().skip(offset).take(limit).map(|m| self.agent_summary(m)).collect();
        Ok(json!({"account": id, "folder": folder, "total": total, "messages": messages}))
    }

    pub(super) fn agent_message(&mut self, args: &Value) -> Result<Value, String> {
        let key = self.agent_message_key(args)?;
        self.read_one_message(&key, TEXT_MAX)
    }

    fn read_one_message(&mut self, key: &MessageKey, char_budget: usize) -> Result<Value, String> {
        let id = key.to_id();
        let summary = self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == *key).cloned();
        let Some(raw) = self.body_raw(key) else {
            let s = summary.ok_or_else(|| format!("no message `{id}`"))?;
            let mut v = self.agent_summary(&s);
            v["downloaded"] = json!(false);
            return Ok(v);
        };
        let m = mailcraft_mime::parse(&raw).ok_or("the message couldn't be read")?;
        let mut body: String = m.text.chars().take(char_budget).collect();
        if m.text.chars().nth(char_budget).is_some() {
            body.push_str("\n[…]");
        }
        let categories = summary.as_ref().map(|s| self.categories_of(s)).unwrap_or_default();
        Ok(json!({
            "key": id,
            "account": key.account,
            "folder": key.folder,
            "downloaded": true,
            "from": m.from.to_string(),
            "to": mailcraft_model::addr::format_list(&m.to),
            "cc": mailcraft_model::addr::format_list(&m.cc),
            "date": m.date,
            "when": mailcraft_model::dates::full_time(m.date, &self.clock),
            "subject": m.subject,
            "messageId": m.message_id,
            "inReplyTo": m.in_reply_to,
            "text": body,
            "attachments": m.attachments.iter().map(|a| json!({"index": a.index, "name": a.name, "mime": a.mime, "size": a.size})).collect::<Vec<_>>(),
            "unread": summary.as_ref().is_some_and(|s| !s.flags.seen),
            "flagged": summary.as_ref().is_some_and(|s| s.flags.flagged),
            "pinned": summary.as_ref().is_some_and(|s| s.flags.pinned()),
            "categories": categories,
        }))
    }

    pub(super) fn agent_thread(&mut self, args: &Value) -> Result<Value, String> {
        let key = self.agent_message_key(args)?;
        let limit = count(args, "limit", 50, THREAD_MAX).max(1);
        let seed = self
            .folder_state(&key.account, &key.folder)
            .messages
            .iter()
            .find(|m| m.key == key)
            .cloned()
            .ok_or_else(|| format!("no message `{}`", key.to_id()))?;

        // Collect all visible folders across this account (and other visible accounts if they share
        // Message-ID references).
        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id) && a.config.id == key.account)
            .flat_map(|a| {
                a.folders
                    .iter()
                    .filter(|f| f.selectable && !matches!(f.role, FolderRole::Junk | FolderRole::Trash))
                    .map(|f| (a.config.id.clone(), f.path.clone()))
            })
            .collect();

        // Build seed thread identifiers: normalized Message-ID, In-Reply-To, References, and
        // normalized subject fallback when Message-ID chain matches or subject is non-empty.
        let mut ids: HashSet<String> = HashSet::new();
        for raw_id in std::iter::once(seed.message_id.as_str())
            .chain(std::iter::once(seed.in_reply_to.as_str()))
            .chain(seed.references.iter().map(String::as_str))
        {
            let n = norm_id(raw_id);
            if !n.is_empty() {
                ids.insert(n);
            }
        }
        let seed_subj = base_subject(&seed.subject);

        let mut all_msgs: Vec<SharedSummary> = Vec::new();
        for (a, f) in &folders {
            all_msgs.extend(self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted).cloned());
        }
        // Two-pass fixed-point expansion on Message-ID / In-Reply-To / References links.
        for _ in 0..3 {
            let before = ids.len();
            for m in &all_msgs {
                let m_ids = msg_ids(m);
                if m_ids.iter().any(|id| ids.contains(id)) {
                    ids.extend(m_ids);
                }
            }
            if ids.len() == before {
                break;
            }
        }

        let mut matched: Vec<SharedSummary> = all_msgs
            .into_iter()
            .filter(|m| {
                if m.key == seed.key {
                    return true;
                }
                let m_ids = msg_ids(m);
                if !ids.is_empty() && m_ids.iter().any(|id| ids.contains(id)) {
                    return true;
                }
                !seed_subj.is_empty() && base_subject(&m.subject) == seed_subj
            })
            .collect();
        // Deduplicate by Message-ID if the same message sits in Inbox + Archive/Sent, preferring
        // the seed key when equal.
        matched.sort_by_key(|m| (m.date, m.key.uid));
        let mut seen_keys = HashSet::new();
        matched.retain(|m| seen_keys.insert(m.key.clone()));

        let total = matched.len();
        let take_count = matched.len().min(limit);
        let per_msg_budget = (TEXT_MAX / take_count.max(1)).max(2_000);
        let mut messages = Vec::with_capacity(take_count);
        for m in matched.into_iter().take(limit) {
            if let Ok(read) = self.read_one_message(&m.key, per_msg_budget) {
                messages.push(read);
            }
        }
        Ok(json!({
            "key": key.to_id(),
            "subject": seed.subject,
            "total": total,
            "messages": messages,
        }))
    }

    pub(super) fn agent_preview_attachment(&mut self, args: &Value) -> Result<Value, String> {
        let key = self.agent_message_key(args)?;
        let index = args
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or("`index` is required (attachment index from read_message)")?;
        let raw = self.body_raw(&key).ok_or_else(|| format!("message `{}` is not downloaded", key.to_id()))?;
        let parsed = mailcraft_mime::parse(&raw).ok_or("the message couldn't be read")?;
        let att = parsed.attachments.iter().find(|a| a.index == index).ok_or_else(|| format!("no attachment at index {index}"))?;
        let kind = mailcraft_mime::text_preview_kind(&att.mime, &att.name)
            .ok_or_else(|| format!("`{}` ({}) cannot be previewed as text", att.name, att.mime))?;

        if kind == "message" {
            let data = mailcraft_mime::attachment_data(&raw, index).ok_or("attached message could not be extracted")?;
            let inner = mailcraft_mime::parse(&data).ok_or("attached message could not be parsed")?;
            let mut body: String = inner.text.chars().take(TEXT_MAX).collect();
            let truncated = inner.text.chars().nth(TEXT_MAX).is_some();
            if truncated {
                body.push_str("\n[…]");
            }
            return Ok(json!({
                "key": key.to_id(),
                "index": index,
                "name": att.name,
                "mime": att.mime,
                "kind": "message",
                "from": inner.from.to_string(),
                "to": mailcraft_model::addr::format_list(&inner.to),
                "subject": inner.subject,
                "date": inner.date,
                "text": body,
                "truncated": truncated,
            }));
        }

        let full = mailcraft_mime::attachment_text(&raw, index).ok_or_else(|| format!("`{}` could not be extracted as text", att.name))?;
        let mut text: String = full.chars().take(TEXT_MAX).collect();
        let truncated = full.chars().nth(TEXT_MAX).is_some();
        if truncated {
            text.push_str("\n[…]");
        }
        Ok(json!({
            "key": key.to_id(),
            "index": index,
            "name": att.name,
            "mime": att.mime,
            "size": att.size,
            "kind": kind,
            "text": text,
            "truncated": truncated,
        }))
    }

    pub(super) fn agent_drafts(&mut self, args: &Value) -> Value {
        let only_account = text(args, "account").map(str::to_string);
        let limit = count(args, "limit", 50, MESSAGES_MAX);

        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id) && only_account.as_deref().is_none_or(|o| o == a.config.id))
            .filter_map(|a| a.folder(FolderRole::Drafts).map(|f| (a.config.id.clone(), f.path.clone())))
            .collect();

        let mut saved: Vec<SharedSummary> = Vec::new();
        for (a, f) in folders {
            saved.extend(self.folder_state(&a, &f).messages.iter().filter(|m| !m.flags.deleted).cloned());
        }
        saved.sort_by_key(|m| std::cmp::Reverse(m.date));
        let total = saved.len();
        let drafts: Vec<Value> = saved.into_iter().take(limit).map(|m| self.agent_summary(&m)).collect();

        let active_id = self.compose.as_ref().map(|c| c.id);
        let open_composes: Vec<Value> = self
            .all_composes()
            .filter(|c| self.agent_sees(&c.account) && only_account.as_deref().is_none_or(|o| o == c.account))
            .map(|c| {
                json!({
                    "id": c.id,
                    "account": c.account,
                    "from": c.from,
                    "to": c.to,
                    "cc": c.cc,
                    "bcc": c.bcc,
                    "subject": c.subject,
                    "active": Some(c.id) == active_id,
                    "draftKey": c.draft.as_ref().map(MessageKey::to_id),
                    "attachments": c.attachments.len(),
                })
            })
            .collect();

        json!({
            "total": total,
            "drafts": drafts,
            "openComposes": open_composes,
        })
    }

    pub(super) fn agent_outbox(&mut self, args: &Value) -> Value {
        let only_account = text(args, "account").map(str::to_string);
        let accounts: Vec<String> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id) && only_account.as_deref().is_none_or(|o| o == a.config.id))
            .map(|a| a.config.id.clone())
            .collect();

        let mut items = Vec::new();
        if let Some(store) = self.store.clone() {
            for account in accounts {
                for item in store.outbox(&account) {
                    let parsed = store.outbox_raw(&account, item.id).and_then(|raw| mailcraft_mime::parse(&raw));
                    items.push(json!({
                        "account": account,
                        "id": item.id,
                        "from": item.from,
                        "recipients": item.recipients,
                        "subject": parsed.as_ref().map(|p| p.subject.as_str()).unwrap_or_default(),
                        "queued": item.queued,
                        "queuedWhen": mailcraft_model::dates::full_time(item.queued, &self.clock),
                        "notBefore": item.not_before,
                        "attempts": item.attempts,
                        "refused": item.refused,
                        "error": item.error,
                    }));
                }
            }
        }
        json!({ "total": items.len(), "items": items })
    }

    pub(super) fn agent_search(&mut self, args: &Value) -> Result<Value, String> {
        let query = text(args, "query").ok_or("say what to search for")?;
        let folders = self.agent_search_folders_scope(args)?;
        let found = self.agent_search_in(query, &folders);
        let limit = count(args, "limit", 50, MESSAGES_MAX);
        let messages: Vec<Value> = found.hits.iter().take(limit).map(|m| self.agent_summary(m)).collect();
        Ok(json!({
            "query": query,
            "mode": "keyword",
            "found": found.hits.len(),
            "messages": messages,
            "textsRead": found.texts_read,
            "textsNotRead": found.texts_left,
        }))
    }

    pub(super) fn agent_search_folders_scope(&self, args: &Value) -> Result<Vec<(String, String)>, String> {
        match (text(args, "account"), text(args, "folder")) {
            (Some(a), Some(f)) => {
                let account = self.agent_account(a)?;
                let folder = by_path(&account.folders, f).ok_or_else(|| format!("no folder `{f}` in {a}"))?;
                Ok(vec![(a.to_string(), folder.path.clone())])
            }
            (Some(a), None) => {
                let account = self.agent_account(a)?;
                Ok(account.folders.iter().filter(|f| f.selectable).map(|f| (a.to_string(), f.path.clone())).collect())
            }
            (None, Some(_)) => Err("say the folder's account too".into()),
            (None, None) => {
                let mut all = self.scope_folders(crate::SearchScope::All);
                all.retain(|(a, _)| self.agent_sees(a));
                Ok(all)
            }
        }
    }
}

fn msg_ids(m: &SharedSummary) -> Vec<String> {
    std::iter::once(m.message_id.as_str())
        .chain(std::iter::once(m.in_reply_to.as_str()))
        .chain(m.references.iter().map(String::as_str))
        .map(norm_id)
        .filter(|s| !s.is_empty())
        .collect()
}
