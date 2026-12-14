//! What Drafts says about the rest of the mail (issue #52): the messages a draft answers or
//! forwards, marked `[Draft]` in the list as Outlook marks a message whose reply or forward was
//! begun and left unsent.

use super::*;

/// Drafts read for the messages they answer, at most per account (a Drafts folder of years).
const MAX_DRAFTS_READ: usize = 5_000;

/// The messages a draft was begun to ([`Session::drafted`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Drafted {
    /// Those a draft answers, by account and Message-ID (without brackets): a reply names the
    /// message it answers by its In-Reply-To.
    answered: HashSet<(String, String)>,
    /// Those a draft forwards, by their place: a forward names it only in its own copy
    /// ([`mime::SOURCE_HEADER`], [`Summary::forward_of`]).
    forwarded: HashSet<MessageKey>,
}

impl Drafted {
    /// Whether a draft answers or forwards `m`: the list marks it `[Draft]`.
    pub fn marks(&self, m: &Summary) -> bool {
        self.forwarded.contains(&m.key) || {
            let id = mailcraft_model::thread::norm_id(&m.message_id);
            !id.is_empty() && self.answered.contains(&(m.key.account.clone(), id))
        }
    }

    /// Whether a draft answers the message with Message-ID `id` in `account`.
    pub fn answers(&self, account: &str, id: &str) -> bool {
        self.answered.contains(&(account.to_string(), mailcraft_model::thread::norm_id(id)))
    }

    /// Whether a draft forwards the message at `key`.
    pub fn forwards(&self, key: &MessageKey) -> bool {
        self.forwarded.contains(key)
    }

    fn add_reply(&mut self, account: &str, in_reply_to: &str) {
        let id = mailcraft_model::thread::norm_id(in_reply_to);
        if !id.is_empty() {
            self.answered.insert((account.to_string(), id));
        }
    }
}

/// What [`Session::drafted`] last found, and from which drafts: the list asks every frame, and
/// the set made again each time was thousands of strings a frame.
#[derive(Default)]
pub(crate) struct DraftedMemo(std::cell::RefCell<Option<(u64, Arc<Drafted>)>>);

impl Session {
    /// The messages a draft answers or forwards: those the drafts in each account's Drafts were
    /// begun to (kept on this computer too, while a server can't take them), and those whose
    /// drafts are on the way there ([`Session::saving`]). Made again only when those drafts
    /// changed.
    pub fn drafted(&self) -> Arc<Drafted> {
        use std::hash::{Hash, Hasher};
        let drafts: Vec<(&str, &FolderState)> = self
            .accounts
            .iter()
            .filter_map(|a| {
                let path = &a.folder(FolderRole::Drafts)?.path;
                self.cache.get(&(a.config.id.clone(), path.clone())).map(|st| (a.config.id.as_str(), st))
            })
            .collect();
        // Which drafts they are: what a message answers or forwards never changes under its UID.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (account, st) in &drafts {
            (account, st.validity, st.messages.len()).hash(&mut h);
            for m in st.messages.iter().take(MAX_DRAFTS_READ) {
                m.key.uid.hash(&mut h);
            }
        }
        for c in &self.saving {
            (&c.account, &c.in_reply_to, &c.source, c.mode == Some(ReplyMode::Forward)).hash(&mut h);
        }
        let key = h.finish();
        if let Ok(memo) = self.drafted.0.try_borrow()
            && let Some((at, found)) = memo.as_ref()
            && *at == key
        {
            return found.clone();
        }
        let mut out = Drafted::default();
        for (account, st) in &drafts {
            for m in st.messages.iter().take(MAX_DRAFTS_READ) {
                out.add_reply(account, &m.in_reply_to);
                if let Some(k) = MessageKey::from_id(&m.forward_of) {
                    out.forwarded.insert(k);
                }
            }
        }
        for c in &self.saving {
            out.add_reply(&c.account, &c.in_reply_to);
            if let (Some(k), Some(ReplyMode::Forward)) = (&c.source, c.mode) {
                out.forwarded.insert(k.clone());
            }
        }
        let found = Arc::new(out);
        if let Ok(mut memo) = self.drafted.0.try_borrow_mut() {
            *memo = Some((key, found.clone()));
        }
        found
    }

    /// Have the account's Drafts read, for the messages its drafts answer or forward: when its
    /// folders are known, and kept read while the cache lets other folders go
    /// ([`Session::trim_cache`]).
    pub(crate) fn read_drafts(&mut self, account: &str) {
        let Some(path) = self.account(account).and_then(|a| a.folder(FolderRole::Drafts)).map(|f| f.path.clone()) else { return };
        if let Err(e) = self.load_cached(account, &path) {
            log::info!("{account}: Drafts not read yet for its replies: {e}");
        }
    }

    /// Whether `k` is an account's Drafts.
    pub(crate) fn is_drafts(&self, k: &(String, String)) -> bool {
        self.folder(&k.0, &k.1).is_some_and(|f| f.role == FolderRole::Drafts)
    }

    /// Run `f` with `self.compose` isolated from any message the user is currently writing.
    /// When `open` is false (default for atomic draft commands), the user's active compose is
    /// restored untouched on both success and error. When `open` is true and `f` succeeds, the
    /// user's previous written/sending compose is moved into `self.composes` as a window, just
    /// as [`Session::open_compose`] does.
    fn with_isolated_compose<T>(&mut self, open: bool, f: impl FnOnce(&mut Session) -> Result<T, CmdError>) -> Result<T, CmdError> {
        let saved = self.compose.take();
        let res = f(self);
        match res {
            Ok(val) => {
                if open {
                    if let Some(mut old) = saved
                        && (self.written(&old) || old.sending)
                    {
                        old.window = true;
                        self.composes.push(old);
                    }
                } else {
                    self.compose = saved;
                }
                Ok(val)
            }
            Err(e) => {
                self.compose = saved;
                Err(e)
            }
        }
    }

    /// Apply draft field overrides (`to`, `cc`, `bcc`, `subject`, `body`, `marks`, `from`,
    /// `replyTo`, `importance`, `readReceipt`, `sendAfter`) to the active compose. When
    /// `prepend_body` is true, non-empty `body` is inserted before any existing signature/quote.
    fn apply_draft_fields(&mut self, v: &Value, prepend_body: bool) -> Result<(), CmdError> {
        let account = v.get("account").and_then(Value::as_str).map(str::to_string);
        if let Some(a) = &account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account `{a}`")));
        }
        let from = match v.get("from").and_then(Value::as_str) {
            Some(address) => {
                let of = account.clone().or_else(|| self.compose.as_ref().map(|c| c.account.clone())).unwrap_or_default();
                let config = self.account(&of).map(|a| &a.config).ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
                let resolved = match config.identity(address) {
                    Some(i) => Some(i.email.clone()),
                    None if address.trim().is_empty() || config.email.eq_ignore_ascii_case(address.trim()) => Some(String::new()),
                    None => config.shared(address).map(str::to_string),
                };
                Some(resolved.ok_or_else(|| CmdError::Params(format!("`{}` isn't one of this account's addresses", address.trim())))?)
            }
            None => None,
        };
        let new_mail_from = account.as_deref().and_then(|a| self.account(a)).map(|a| a.config.new_mail_from().to_string()).unwrap_or_default();
        let importance = match v.get("importance").and_then(Value::as_str) {
            None => None,
            Some("high") => Some(1),
            Some("low") => Some(-1),
            Some("normal") => Some(0),
            Some(other) => return Err(CmdError::Params(format!("importance `{other}` isn't high, normal or low"))),
        };
        let receipt_was = self.compose.as_ref().map(|c| self.read_receipt_from(&c.account));
        let receipt_now = account.as_deref().map(|a| self.read_receipt_from(a));

        let c = self.composing_mut()?;
        if c.sending {
            return Err(CmdError::Disabled("the message is being sent".into()));
        }
        let cap = |x: &str| x.chars().take(1 << 20).collect::<String>();
        for (k, field) in [("to", &mut c.to), ("cc", &mut c.cc), ("bcc", &mut c.bcc), ("subject", &mut c.subject)] {
            if let Some(x) = v.get(k).and_then(Value::as_str) {
                *field = cap(x);
            }
        }
        if let Some(x) = v.get("body").and_then(Value::as_str) {
            let marks = v.get("marks").and_then(Value::as_bool).unwrap_or(false);
            let capped = cap(x);
            if prepend_body && !c.body.is_empty() {
                if !capped.is_empty() {
                    let (text, styles) = if marks {
                        mime::rich::from_markup(&capped)
                    } else {
                        let st = mime::rich::Styles::plain(&capped);
                        (capped, st)
                    };
                    c.paste_parts(0..0, vec![mime::Pasted::Text(text, styles)]);
                }
            } else if marks {
                let (text, styles) = mime::rich::from_markup(&capped);
                c.body = text;
                c.styles = styles;
            } else {
                c.set_text(capped);
            }
        }
        if !c.bcc.is_empty() {
            c.show_bcc = true;
        }
        if let Some(i) = importance {
            c.importance = i;
        }
        if let Some(r) = v.get("readReceipt").and_then(Value::as_bool) {
            c.read_receipt = r;
        }
        if let Some(x) = v.get("replyTo").and_then(Value::as_str) {
            c.reply_to = cap(x);
        }
        if let Some(at) = v.get("sendAfter").and_then(Value::as_i64) {
            c.send_after = (at > 0).then_some(at);
        }
        if account.is_some() || from.is_some() {
            let (was, was_from) = (c.account.clone(), c.from.clone());
            if let Some(a) = account {
                if a != c.account {
                    c.from = if c.mode.is_none() { new_mail_from } else { String::new() };
                    if v.get("readReceipt").and_then(Value::as_bool).is_none()
                        && receipt_was == Some(c.read_receipt)
                        && let Some(r) = receipt_now
                    {
                        c.read_receipt = r;
                    }
                }
                c.account = a;
            }
            if let Some(f) = from {
                c.from = f;
            }
            self.follow_from(&was, &was_from);
            self.signing_follows_from(&was, &was_from);
        }
        Ok(())
    }

    /// Snapshot metadata of the active draft right after `save_draft`.
    fn draft_result_json(&self, open: bool) -> Value {
        let (compose_id, account, key, message_id, subject) = self
            .compose
            .as_ref()
            .map(|c| (c.id, c.account.clone(), c.draft.as_ref().map(MessageKey::to_id), c.draft_id.clone(), c.subject.clone()))
            .unwrap_or_default();
        serde_json::json!({
            "compose": compose_id,
            "account": account,
            "key": key,
            "messageId": message_id,
            "subject": subject,
            "open": open,
            "saved": true,
        })
    }

    /// Atomically create and save a new draft without disturbing any active compose (unless
    /// `open: true`).
    pub fn draft_create(&mut self, v: &Value) -> CmdResult {
        let open = v.get("open").and_then(Value::as_bool).unwrap_or(false);
        let account = v.get("account").and_then(Value::as_str);
        if let Some(a) = account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account `{a}`")));
        }
        self.with_isolated_compose(open, |s| {
            s.new_compose(account)?;
            s.apply_draft_fields(v, true)?;
            s.save_draft()?;
            let out = s.draft_result_json(open);
            if !open {
                s.let_go_saved();
            }
            Ok(out)
        })
    }

    /// Atomically create and save a reply, reply-all, or forward draft for `key` without
    /// changing `self.reading` or any active compose (unless `open: true`).
    pub fn draft_reply(&mut self, key: &MessageKey, mode: ReplyMode, v: &Value) -> CmdResult {
        let open = v.get("open").and_then(Value::as_bool).unwrap_or(false);
        let raw = self.readable_raw(key).ok_or_else(|| CmdError::Disabled("the message is still downloading".into()))?;
        if crate::session::security::is_sealed(&raw) {
            return Err(CmdError::Disabled("the message is encrypted: open and decrypt it first".into()));
        }
        let parsed = mime::parse(&raw).ok_or_else(|| CmdError::Failed("the message can't be read".into()))?;
        let security = self.reading.as_ref().filter(|r| r.key == *key).and_then(|r| r.security.clone());
        let reading = Reading {
            key: key.clone(),
            parsed: Some(Arc::new(parsed)),
            error: None,
            thread: Vec::new(),
            aside: Vec::new(),
            warning: None,
            security,
            text_first: false,
        };
        let window = self.prefs.reply_window;
        self.with_isolated_compose(open, |s| {
            s.reply_to(reading, mode, window)?;
            s.apply_draft_fields(v, true)?;
            s.save_draft()?;
            let out = s.draft_result_json(open);
            if !open {
                s.let_go_saved();
            }
            Ok(out)
        })
    }

    /// Atomically edit an existing draft in Drafts and re-save it without disturbing any active
    /// compose (unless `open: true`).
    pub fn draft_update(&mut self, key: &MessageKey, v: &Value) -> CmdResult {
        if !self.is_drafts(&(key.account.clone(), key.folder.clone())) {
            return Err(CmdError::Params("that message isn't in Drafts".into()));
        }
        let open = v.get("open").and_then(Value::as_bool).unwrap_or(false);
        // Check if this draft is already open as an active or background compose.
        let id = self
            .folder_state(&key.account, &key.folder)
            .messages
            .iter()
            .find(|m| m.key == *key && !m.flags.deleted)
            .map(|m| mailcraft_model::thread::norm_id(&m.message_id))
            .filter(|i| !i.is_empty());
        let matches_draft = |c: &Compose| {
            c.draft.as_ref() == Some(key)
                || (c.account == key.account && id.as_ref().is_some_and(|i| mailcraft_model::thread::norm_id(&c.draft_id) == *i))
        };
        let existing_id = self.all_composes().find(|c| matches_draft(c)).map(|c| c.id);
        if let Some(existing_id) = existing_id {
            let prev_active = self.compose.as_ref().map(|c| c.id);
            self.activate_compose(existing_id);
            let res = (|| -> CmdResult {
                self.apply_draft_fields(v, false)?;
                self.save_draft()?;
                Ok(self.draft_result_json(true))
            })();
            if !open
                && let Some(prev) = prev_active
                && prev != existing_id
            {
                self.activate_compose(prev);
            }
            return res;
        }
        self.with_isolated_compose(open, |s| {
            s.edit_draft(key)?;
            s.apply_draft_fields(v, false)?;
            s.save_draft()?;
            let out = s.draft_result_json(open);
            if !open {
                s.let_go_saved();
            }
            Ok(out)
        })
    }

    /// Delete a draft in Drafts (moving to Trash by default, or expunging if `permanent` or no
    /// Trash folder exists) without changing the current view, selection, or reading pane.
    pub fn draft_delete(&mut self, key: &MessageKey, permanent: bool) -> CmdResult {
        if !self.is_drafts(&(key.account.clone(), key.folder.clone())) {
            return Err(CmdError::Params("that message isn't in Drafts".into()));
        }
        let exists = self.folder_state(&key.account, &key.folder).messages.iter().any(|m| m.key == *key && !m.flags.deleted);
        if !exists {
            return Err(CmdError::Params(format!("no draft `{}`", key.to_id())));
        }
        let has_trash = self.account(&key.account).and_then(|a| a.folder(FolderRole::Trash)).is_some();
        self.with_target_keys(std::slice::from_ref(key), true, |s| {
            if permanent || !has_trash { s.expunge_selection() } else { s.move_selection(MoveTarget::Role(FolderRole::Trash)) }
        })
    }

    /// Atomically send either an existing draft (`key`) or a freshly composed message without
    /// clobbering any active compose.
    pub fn draft_send(&mut self, v: &Value) -> CmdResult {
        let allow_empty_subject = v.get("allowEmptySubject").and_then(Value::as_bool).unwrap_or(false);
        let checked = v.get("checked").and_then(Value::as_bool).unwrap_or(false);
        if let Some(raw_key) = v.get("key").and_then(Value::as_str) {
            let key = MessageKey::from_id(raw_key).ok_or_else(|| CmdError::Params(format!("`{raw_key}` isn't a message key")))?;
            if !self.is_drafts(&(key.account.clone(), key.folder.clone())) {
                return Err(CmdError::Params("that message isn't in Drafts".into()));
            }
            // If this draft is already open, send it in place and restore previous active compose.
            let id = self
                .folder_state(&key.account, &key.folder)
                .messages
                .iter()
                .find(|m| m.key == key && !m.flags.deleted)
                .map(|m| mailcraft_model::thread::norm_id(&m.message_id))
                .filter(|i| !i.is_empty());
            let matches_draft = |c: &Compose| {
                c.draft.as_ref() == Some(&key)
                    || (c.account == key.account && id.as_ref().is_some_and(|i| mailcraft_model::thread::norm_id(&c.draft_id) == *i))
            };
            let existing_id = self.all_composes().find(|c| matches_draft(c)).map(|c| c.id);
            if let Some(existing_id) = existing_id {
                let prev_active = self.compose.as_ref().map(|c| c.id);
                self.activate_compose(existing_id);
                let res = (|| -> CmdResult {
                    self.apply_draft_fields(v, false)?;
                    let sent = self.send_compose(allow_empty_subject, checked)?;
                    if sent.get("sending").is_some() || sent.get("protecting").is_some() {
                        self.let_go_compose();
                    }
                    Ok(sent)
                })();
                if let Some(prev) = prev_active
                    && prev != existing_id
                {
                    self.activate_compose(prev);
                }
                return res;
            }
            return self.with_isolated_compose(false, |s| {
                s.edit_draft(&key)?;
                s.apply_draft_fields(v, false)?;
                let sent = s.send_compose(allow_empty_subject, checked)?;
                if sent.get("sending").is_some() || sent.get("protecting").is_some() {
                    s.let_go_compose();
                }
                Ok(sent)
            });
        }
        let account = v.get("account").and_then(Value::as_str);
        if let Some(a) = account
            && self.account(a).is_none()
        {
            return Err(CmdError::Params(format!("no account `{a}`")));
        }
        self.with_isolated_compose(false, |s| {
            s.new_compose(account)?;
            s.apply_draft_fields(v, true)?;
            let sent = s.send_compose(allow_empty_subject, checked)?;
            if sent.get("sending").is_some() || sent.get("protecting").is_some() {
                s.let_go_compose();
            }
            Ok(sent)
        })
    }
}
