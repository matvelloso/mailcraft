//! Read-only calendar, reminders, tasks, contacts, notes, and people tools for AI agents.

use mailcraft_model::ical::ShowAs;
use serde_json::{Value, json};

use super::{DAYS_MAX, MESSAGES_MAX, PEOPLE_MAX, count, flag, text};
use crate::{EventWhen, Session};

const FREE_DAYS_MAX: i64 = 60;
const FREE_SLOTS_MAX: usize = 100;
const CONTACTS_MAX: usize = 500;
const NOTES_MAX: usize = 500;

impl Session {
    pub(super) fn agent_calendars(&self, args: &Value) -> Value {
        let only_account = text(args, "account");
        let mut out = Vec::new();
        for a in &self.accounts {
            if !self.agent_sees(&a.config.id) || only_account.is_some_and(|o| o != a.config.id) {
                continue;
            }
            if let Some(p) = self.pim.get(&a.config.id) {
                let default_id = p.default_calendar().map(|c| c.id.as_str());
                for c in &p.calendars {
                    out.push(json!({
                        "account": a.config.id,
                        "calendarId": c.id,
                        "name": c.name,
                        "color": c.color,
                        "default": default_id == Some(c.id.as_str()),
                        "readOnly": c.read_only,
                        "shown": !self.prefs.hidden_calendars.iter().any(|h| h == &format!("{}|{}", a.config.id, c.id)),
                        "foreign": c.foreign,
                        "freeBusy": c.free_busy,
                    }));
                }
            }
        }
        json!({ "calendars": out })
    }

    pub(super) fn agent_events(&mut self, args: &Value) -> Result<Value, String> {
        let day = |name: &str| -> Result<Option<i64>, String> {
            text(args, name)
                .map(|d| mailcraft_model::dates::read_day(d, self.clock.style.order).ok_or_else(|| format!("{name}: `{d}` isn't a day (YYYY-MM-DD)")))
                .transpose()
        };
        let today = self.clock.local_day(self.clock.now);
        let first = day("from")?.unwrap_or(today);
        let last = day("to")?.unwrap_or_else(|| first.saturating_add(6));
        if last < first || last.saturating_sub(first) >= DAYS_MAX {
            return Err("from one day to another, a year at most".into());
        }
        let only_account = text(args, "account").map(str::to_string);
        if let Some(a) = &only_account {
            self.agent_account(a)?;
        }
        let only_calendar = text(args, "calendar").map(str::to_lowercase);
        let (from, to) = (self.local_midnight(first), self.local_midnight(last.saturating_add(1)));
        let mine = self.my_addresses();
        let events: Vec<Value> = self
            .agenda(from, to)
            .into_iter()
            .filter(|i| !i.task && self.agent_sees(&i.account))
            .filter(|i| only_account.as_deref().is_none_or(|a| a == i.account))
            .filter(|i| {
                only_calendar.as_deref().is_none_or(|want| {
                    let cal_name = self
                        .pim
                        .get(&i.account)
                        .and_then(|p| p.calendars.iter().find(|c| c.id == i.calendar))
                        .map(|c| c.name.to_lowercase())
                        .unwrap_or_default();
                    i.calendar.to_lowercase() == want || cal_name == want
                })
            })
            .take(1000)
            .map(|i| {
                let stored = self.pim.get(&i.account).and_then(|p| {
                    p.events
                        .iter()
                        .find(|e| e.event.uid == i.uid && e.event.recurrence_id == Some(i.occurrence))
                        .or_else(|| p.events.iter().find(|e| e.event.uid == i.uid && e.event.recurrence_id.is_none()))
                });
                let calendar = self.pim.get(&i.account).and_then(|p| p.calendars.iter().find(|c| c.id == i.calendar)).map(|c| c.name.clone());
                let mut v = json!({
                    "uid": i.uid,
                    "account": i.account,
                    "calendar": calendar.unwrap_or_else(|| i.calendar.clone()),
                    "calendarId": i.calendar,
                    "title": i.summary,
                    "location": i.location,
                    "start": i.start,
                    "end": i.end,
                    "when": mailcraft_model::dates::full_time(i.start, &self.clock),
                    "allDay": i.all_day,
                    "recurring": i.recurring,
                    "occurrence": i.occurrence,
                    "status": i.status,
                    "showAs": format!("{:?}", i.show_as),
                    "busyOnly": i.busy_only,
                });
                if let Some(e) = stored.map(|s| &s.event).filter(|_| !i.busy_only) {
                    v["organizer"] = json!(e.organizer.as_ref().map(|o| o.email.clone()));
                    v["guests"] =
                        json!(e.attendees.iter().map(|a| json!({"email": a.email, "name": a.name, "answer": a.partstat})).collect::<Vec<_>>());
                    v["yourAnswer"] =
                        json!(e.attendees.iter().find(|a| mine.iter().any(|m| m.eq_ignore_ascii_case(&a.email))).map(|a| a.partstat.clone()));
                    v["notes"] = json!(e.description.chars().take(4000).collect::<String>());
                }
                v
            })
            .collect();
        Ok(json!({"from": from, "to": to, "events": events}))
    }

    pub(super) fn agent_search_events(&mut self, args: &Value) -> Result<Value, String> {
        let query = text(args, "query").unwrap_or_default();
        let when = match text(args, "when") {
            Some(w) => EventWhen::from_code(w).ok_or_else(|| format!("`{w}` is not all, upcoming or past"))?,
            None => EventWhen::All,
        };
        let account = text(args, "account");
        if let Some(a) = account {
            self.agent_account(a)?;
        }
        let calendar = text(args, "calendar");
        let limit = count(args, "limit", 50, MESSAGES_MAX);
        // Fetch slightly more when filtering hidden accounts, then truncate to limit.
        let fetch = if self.prefs.agents_hidden.is_empty() { limit } else { (limit * 2).min(crate::EVENT_HITS_MAX) };
        let hits = self.find_events(query, when, account, calendar, fetch).map_err(|e| e.to_string())?;
        let events: Vec<Value> = hits
            .into_iter()
            .filter(|h| self.agent_sees(&h.account))
            .take(limit)
            .map(|h| {
                json!({
                    "uid": h.uid,
                    "account": h.account,
                    "calendar": h.calendar,
                    "title": h.summary,
                    "location": h.location,
                    "start": h.start,
                    "end": h.end,
                    "when": mailcraft_model::dates::full_time(h.start, &self.clock),
                    "allDay": h.all_day,
                    "occurrence": h.occurrence,
                    "recurring": h.recurring,
                    "upcoming": h.upcoming,
                    "categories": h.categories,
                    "privacy": h.privacy,
                    "showAs": h.show_as,
                })
            })
            .collect();
        Ok(json!({ "query": query, "found": events.len(), "events": events }))
    }

    pub(super) fn agent_free_time(&mut self, args: &Value) -> Result<Value, String> {
        let day = |name: &str| -> Result<Option<i64>, String> {
            text(args, name)
                .map(|d| mailcraft_model::dates::read_day(d, self.clock.style.order).ok_or_else(|| format!("{name}: `{d}` isn't a day (YYYY-MM-DD)")))
                .transpose()
        };
        let today = self.clock.local_day(self.clock.now);
        let first = day("from")?.unwrap_or(today);
        let last = day("to")?.unwrap_or_else(|| first.saturating_add(6));
        if last < first || last.saturating_sub(first) >= FREE_DAYS_MAX {
            return Err("date range must be 1 to 60 days".into());
        }
        let minutes = args.get("minutes").and_then(Value::as_u64).unwrap_or(30);
        if !(15..=480).contains(&minutes) {
            return Err("`minutes` must be between 15 and 480".into());
        }
        let min_secs = i64::try_from(minutes).unwrap_or(30) * 60;
        let work_hours_only = flag(args, "workHoursOnly").unwrap_or(true);
        let limit = count(args, "limit", 20, FREE_SLOTS_MAX).max(1);
        let only_account = text(args, "account").map(str::to_string);
        if let Some(a) = &only_account {
            self.agent_account(a)?;
        }

        let range_start = self.local_midnight(first).max(self.clock.now);
        let range_end = self.local_midnight(last.saturating_add(1));

        // Gather busy intervals across visible calendars (excluding Free / WorkingElsewhere).
        let mut busy: Vec<(i64, i64)> = self
            .agenda(range_start, range_end)
            .into_iter()
            .filter(|i| !i.task && self.agent_sees(&i.account))
            .filter(|i| only_account.as_deref().is_none_or(|a| a == i.account))
            .filter(|i| !matches!(i.show_as, ShowAs::Free | ShowAs::WorkingElsewhere))
            .map(|i| (i.start, i.end.max(i.start)))
            .filter(|(s, e)| e > s)
            .collect();
        busy.sort_by_key(|&(s, _)| s);
        // Merge overlapping busy spans.
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (s, e) in busy {
            if let Some(last_span) = merged.last_mut()
                && s <= last_span.1
            {
                last_span.1 = last_span.1.max(e);
            } else {
                merged.push((s, e));
            }
        }

        let windows: Vec<(i64, i64)> = if work_hours_only {
            self.work_spans(range_start, range_end)
        } else {
            (first..=last).map(|d| (self.local_midnight(d).max(range_start), self.local_midnight(d.saturating_add(1)).min(range_end))).collect()
        };
        let mut slots = Vec::new();
        for (win_start, win_end) in windows {
            if slots.len() >= limit {
                break;
            }
            if win_end.saturating_sub(win_start) < min_secs {
                continue;
            }
            let mut cursor = win_start;
            for &(bs, be) in &merged {
                if be <= cursor {
                    continue;
                }
                if bs >= win_end {
                    break;
                }
                if bs.saturating_sub(cursor) >= min_secs {
                    slots.push(slot_json(cursor, bs, &self.clock));
                    if slots.len() >= limit {
                        break;
                    }
                }
                cursor = cursor.max(be);
            }
            if slots.len() < limit && win_end.saturating_sub(cursor) >= min_secs {
                slots.push(slot_json(cursor, win_end, &self.clock));
            }
        }

        Ok(json!({
            "from": range_start,
            "to": range_end,
            "minMinutes": minutes,
            "workHoursOnly": work_hours_only,
            "slots": slots,
        }))
    }

    pub(super) fn agent_reminders(&self) -> Value {
        let now = self.clock.now;
        let reminders: Vec<Value> = self
            .due_reminders(now)
            .into_iter()
            .filter(|r| self.agent_sees(&r.account))
            .map(|r| {
                json!({
                    "key": r.key,
                    "uid": r.uid,
                    "account": r.account,
                    "title": r.summary,
                    "location": r.location,
                    "start": r.start,
                    "end": r.end,
                    "when": mailcraft_model::dates::full_time(r.start, &self.clock),
                    "allDay": r.all_day,
                    "occurrence": r.occurrence,
                    "due": r.due,
                    "task": r.task,
                })
            })
            .collect();
        json!({ "reminders": reminders })
    }

    pub(super) fn agent_tasks(&self, args: &Value) -> Value {
        let done = flag(args, "done").unwrap_or(false);
        let only_account = text(args, "account");
        let only_list = text(args, "list");
        let tasks: Vec<Value> = self
            .tasks(text(args, "query").unwrap_or(""))
            .into_iter()
            .filter(|t| (done || !t.task.is_done()) && self.agent_sees(t.account))
            .filter(|t| only_account.is_none_or(|a| a == t.account))
            .filter(|t| only_list.is_none_or(|l| l == t.list))
            .take(500)
            .map(|t| {
                json!({
                    "uid": t.task.uid,
                    "account": t.account,
                    "list": t.list,
                    "title": t.task.title,
                    "due": t.task.due,
                    "done": t.task.is_done(),
                    "status": t.task.status.code(),
                    "percent": t.task.percent,
                    "priority": t.task.priority.code(),
                    "categories": t.task.categories,
                    "reminder": t.task.reminder,
                    "repeat": t.task.rrule,
                    "notes": t.task.notes.chars().take(4000).collect::<String>(),
                })
            })
            .collect();
        json!(tasks)
    }

    pub(super) fn agent_task_lists(&self, args: &Value) -> Value {
        let only_account = text(args, "account");
        let lists: Vec<Value> = self
            .task_lists()
            .into_iter()
            .filter(|(account, _)| self.agent_sees(account) && only_account.is_none_or(|o| o == *account))
            .map(|(account, l)| {
                let default = self.pim.get(account).and_then(|p| p.default_task_list()).is_some_and(|d| d.id == l.id);
                json!({
                    "account": account,
                    "id": l.id,
                    "name": l.name,
                    "readOnly": l.read_only,
                    "default": default,
                })
            })
            .collect();
        json!({ "lists": lists })
    }

    pub(super) fn agent_find_people(&mut self, args: &Value) -> Result<Value, String> {
        let q = text(args, "query").ok_or("say whom to look for")?;
        let limit = count(args, "limit", 10, PEOPLE_MAX);
        // Nothing asked of a directory's server. With an account kept from agents, those
        // only it knows of (its mail, its address book) aren't told of, nor its
        // organisation's directory: the most asked for, then those the others know.
        let kept = !self.prefs.agents_hidden.is_empty();
        let mut people = self.suggest_contacts_here(q, if kept { PEOPLE_MAX } else { limit }, !kept);
        if kept {
            let known = self.agent_known_people();
            people.retain(|c| known.contains(&c.address.email.trim().to_lowercase()));
            people.truncate(limit);
        }
        Ok(json!(people.iter().map(|c| json!({"name": c.address.name, "email": c.address.email})).collect::<Vec<_>>()))
    }

    /// The addresses the accounts agents read know of, lower-case: their address books', and
    /// their Inbox's and Sent Items' (senders and recipients), as far as those are on this
    /// computer. Every folder of every account would be too much to load for one look-up.
    fn agent_known_people(&mut self) -> std::collections::HashSet<String> {
        let mut known = std::collections::HashSet::new();
        for (a, p) in &self.pim {
            if self.agent_sees(a) {
                known.extend(p.cards.iter().flat_map(|c| c.card.emails.iter().map(|e| e.value.trim().to_lowercase())));
            }
        }
        let folders: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|a| self.agent_sees(&a.config.id))
            .flat_map(|a| {
                [mailcraft_model::FolderRole::Inbox, mailcraft_model::FolderRole::Sent]
                    .into_iter()
                    .filter_map(|role| a.folder(role).map(|f| (a.config.id.clone(), f.path.clone())))
            })
            .collect();
        for (a, f) in folders {
            for m in &self.folder_state(&a, &f).messages {
                known.extend(std::iter::once(&m.from).chain(&m.to).chain(&m.cc).map(|x| x.email.trim().to_lowercase()));
            }
        }
        known
    }

    pub(super) fn agent_contacts(&self, args: &Value) -> Value {
        let q = text(args, "query").unwrap_or("");
        let only_account = text(args, "account");
        let limit = count(args, "limit", 100, CONTACTS_MAX);
        let contacts: Vec<Value> = self
            .people(q)
            .into_iter()
            .filter(|x| self.agent_sees(x.account) && only_account.is_none_or(|a| a == x.account))
            .take(limit)
            .map(|x| {
                json!({
                    "uid": x.card.uid,
                    "account": x.account,
                    "name": x.card.display(),
                    "emails": x.card.emails,
                    "phones": x.card.phones,
                    "addresses": x.card.addresses,
                    "org": x.card.org,
                    "department": x.card.department,
                    "title": x.card.title,
                    "birthday": x.card.birthday,
                    "categories": x.card.categories(),
                    "note": x.card.note.chars().take(4000).collect::<String>(),
                })
            })
            .collect();
        json!({ "total": contacts.len(), "contacts": contacts })
    }

    pub(super) fn agent_notes(&self, args: &Value) -> Value {
        let q = text(args, "query").unwrap_or("");
        let only_account = text(args, "account");
        let limit = count(args, "limit", 100, NOTES_MAX);
        let notes: Vec<Value> = self
            .notes(q)
            .into_iter()
            .filter(|n| self.agent_sees(n.account) && only_account.is_none_or(|a| a == n.account))
            .take(limit)
            .map(|n| {
                let files: Vec<Value> =
                    n.note.kept_files().iter().map(|f| json!({"name": f.file_name(), "type": f.mime, "size": f.size()})).collect();
                json!({
                    "uid": n.note.uid,
                    "account": n.account,
                    "text": n.note.text.chars().take(20_000).collect::<String>(),
                    "color": n.note.color,
                    "modified": n.note.modified,
                    "when": mailcraft_model::dates::full_time(n.note.modified, &self.clock),
                    "files": files,
                })
            })
            .collect();
        json!({ "total": notes.len(), "notes": notes })
    }

    pub(super) fn agent_person(&mut self, args: &Value) -> Result<Value, String> {
        let email = text(args, "email").ok_or("say whose (their address)")?;
        if !mailcraft_model::addr::is_valid_email(email) {
            return Err(format!("`{email}` isn't an address"));
        }
        // From the accounts agents read alone, before any limit or a message met twice is left out.
        let kept = self.prefs.agents_hidden.clone();
        let all = self.person_activity_in(email, &|a| !kept.iter().any(|k| k == a));
        let p = match text(args, "query") {
            Some(q) => all.refined(q),
            None => all,
        };
        let threads: Vec<Value> = p
            .threads
            .iter()
            .take(100)
            .map(|t| json!({"subject": t.subject, "latest": t.latest, "messages": t.messages.iter().take(50).map(|m| self.agent_summary(m)).collect::<Vec<_>>()}))
            .collect();
        Ok(json!({
            "email": email,
            "messages": p.message_count(),
            "conversations": threads,
            "files": p.files.iter().take(200).map(|f| json!({"name": f.name, "size": f.size, "key": f.key.to_id(), "index": f.index, "date": f.date, "fromThem": f.from_them})).collect::<Vec<_>>(),
            "links": p.links.iter().take(200).map(|l| json!({"url": l.url, "key": l.key.to_id(), "date": l.date})).collect::<Vec<_>>(),
            "meetings": p.meetings.iter().take(200).map(|m| json!({"uid": m.uid, "title": m.summary, "start": m.start, "theirs": m.theirs})).collect::<Vec<_>>(),
            "people": p.people.iter().take(100).map(|x| json!({"name": x.name, "email": x.email})).collect::<Vec<_>>(),
        }))
    }
}

fn slot_json(start: i64, end: i64, clock: &mailcraft_model::dates::Clock) -> Value {
    json!({
        "start": start,
        "end": end,
        "when": mailcraft_model::dates::full_time(start, clock),
        "endWhen": mailcraft_model::dates::full_time(end, clock),
        "minutes": end.saturating_sub(start) / 60,
    })
}
