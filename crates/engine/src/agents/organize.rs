//! Read-only organization, filters, categories, junk lists, and storage encryption status tools
//! for AI agents.

use serde_json::{Value, json};

use super::text;
use crate::Session;

impl Session {
    pub(super) fn agent_rules(&self, args: &Value) -> Value {
        let only_account = text(args, "account");
        let rules: Vec<Value> = self
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.account.as_deref().is_none_or(|a| a.is_empty() || self.agent_sees(a)))
            .filter(|(_, r)| only_account.is_none_or(|a| r.account.as_deref().is_none_or(|ra| ra.is_empty() || ra == a)))
            .map(|(index, r)| {
                let mut v = serde_json::to_value(r).unwrap_or_else(|_| json!({}));
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("index".into(), json!(index));
                }
                v
            })
            .collect();

        // Include any cached server rules for visible accounts without triggering network calls.
        let mut server_rules = serde_json::Map::new();
        for a in &self.accounts {
            if !self.agent_sees(&a.config.id) || only_account.is_some_and(|o| o != a.config.id) {
                continue;
            }
            let sr = self.server_rules_json(&a.config.id);
            if sr.get("rules").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty()) {
                server_rules.insert(a.config.id.clone(), sr);
            }
        }

        json!({
            "rules": rules,
            "serverRules": server_rules,
        })
    }

    pub(super) fn agent_search_folders(&self) -> Value {
        json!({
            "searchFolders": self.prefs.search_folders,
        })
    }

    pub(super) fn agent_categories(&self) -> Value {
        let categories: Vec<Value> = self.prefs.categories.iter().map(|c| json!({"name": c.name, "keyword": c.keyword, "color": c.color})).collect();
        let unlisted: Vec<Value> = self
            .unlisted_keywords()
            .into_iter()
            .map(|(k, n)| {
                let c = Session::unlisted_category(&k);
                json!({"keyword": k, "name": c.name, "color": c.color, "messages": n})
            })
            .collect();
        json!({
            "categories": categories,
            "unlisted": unlisted,
        })
    }

    pub(super) fn agent_junk_lists(&self) -> Value {
        json!({
            "blocked": self.prefs.blocked_senders,
            "safe": self.prefs.safe_senders,
        })
    }

    pub(crate) fn agent_storage_status(&self) -> Value {
        let encryption = self.store.as_ref().map(mailcraft_store::Store::encryption_status).unwrap_or_default();
        let accounts: Vec<Value> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id))
            .map(|a| {
                let bytes = self.store.as_ref().map_or(0, |st| st.account_size(&a.config.id));
                let online_only = self.store.as_ref().is_some_and(|st| st.is_online_only(&a.config.id));
                json!({
                    "account": a.config.id,
                    "email": a.config.email,
                    "bytes": bytes,
                    "onlineOnly": online_only,
                })
            })
            .collect();
        json!({
            "encryption": encryption,
            "accounts": accounts,
        })
    }
}
