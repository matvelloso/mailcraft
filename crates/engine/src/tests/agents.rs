//! Issue #255: what AI agents read here (`crate::agents`), from the sample mailbox. Nothing of it
//! changes anything: the window's folder, list, search and reading pane stay, no message is
//! marked read, and nothing is asked of a server. And what they're still asked about (issue
//! #281) where the session decides it.

use super::*;

/// What the window shows, and whether each Inbox message is read: what reading must not change.
fn shown(s: &mut Session) -> (Option<(String, SearchScope)>, Vec<String>, Vec<mailcraft_model::MessageKey>, Option<String>, Vec<bool>) {
    let list = s.list.iter().map(|m| m.key.to_id()).collect();
    let seen = s.folder_state("sample", "INBOX").messages.iter().map(|m| m.flags.seen).collect();
    (s.search.clone(), list, s.selection.clone(), s.reading.as_ref().map(|r| r.key.to_id()), seen)
}

#[test]
fn agents_read_without_changing_anything() {
    let mut s = sample_session("agents-read");
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    let before = shown(&mut s);
    s.take_jobs();

    let accounts = s.agent_read("list_accounts", &json!({})).unwrap();
    let folders = accounts[0]["folders"].as_array().unwrap();
    assert!(folders.iter().any(|f| f["path"] == "INBOX" && f["role"] == "inbox"), "{accounts}");

    let inbox = s.agent_read("list_messages", &json!({"limit": 3})).unwrap();
    assert_eq!((inbox["folder"].as_str(), inbox["messages"].as_array().map(Vec::len)), (Some("INBOX"), Some(3)), "{inbox}");
    let dates: Vec<i64> = inbox["messages"].as_array().unwrap().iter().map(|m| m["date"].as_i64().unwrap()).collect();
    assert!(dates.windows(2).all(|w| w[0] >= w[1]), "newest first: {dates:?}");

    // Found by its sender, and by a word only its text has.
    let by_sender = s.agent_read("search_mail", &json!({"query": "from:ana"})).unwrap();
    assert!(by_sender["messages"].as_array().unwrap().iter().any(|m| m["subject"] == "Sound mix, version 3"), "{by_sender}");
    let by_text = s.agent_read("search_mail", &json!({"query": "ambience"})).unwrap();
    let [hit] = by_text["messages"].as_array().unwrap().as_slice() else { panic!("{by_text}") };
    assert!(by_text["textsRead"].as_u64().unwrap() > 0, "{by_text}");
    let key = hit["key"].as_str().unwrap().to_string();
    assert_eq!(hit["unread"], true);

    let message = s.agent_read("read_message", &json!({"key": key})).unwrap();
    assert!(message["text"].as_str().unwrap().contains("rain ambience"), "{message}");
    assert_eq!((message["downloaded"].as_bool(), message["attachments"][0]["name"].as_str()), (Some(true), Some("invite.ics")));
    assert_eq!(message["unread"], true, "still unread");

    let people = s.agent_read("find_people", &json!({"query": "zo"})).unwrap();
    assert_eq!(people[0]["email"], "zoe@studio.example", "{people}");
    let zoe = s.agent_read("everything_with", &json!({"email": "zoe@studio.example"})).unwrap();
    assert!(zoe["messages"].as_u64().unwrap() > 0 && !zoe["conversations"].as_array().unwrap().is_empty(), "{zoe}");

    let tasks = s.agent_read("list_tasks", &json!({})).unwrap();
    assert!(tasks.as_array().unwrap().iter().any(|t| t["title"] == "Book the sound stage"), "{tasks}");
    let day = |t: i64| {
        let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let (from, to) = (day(NOW), day(NOW + 3 * 86_400));
    let events = s.agent_read("list_events", &json!({"from": from, "to": to})).unwrap();
    let mix = events["events"].as_array().unwrap().iter().find(|e| e["title"] == "Sound mix playback").expect("the sample's meeting");
    assert!(mix["guests"].as_array().is_some_and(|g| !g.is_empty()) && mix["yourAnswer"].is_string(), "{mix}");
    // Its calendar by name, and by the id the calendar's commands take (issue #280): the id its
    // event is kept in, not a name a command would take too.
    let kept = s.find_event(mix["uid"].as_str().unwrap()).map(|(_, e)| e.calendar.clone());
    assert_eq!(mix["calendarId"].as_str(), kept.as_deref(), "{mix}");
    assert_ne!(mix["calendarId"], mix["calendar"], "{mix}");
    assert!(s.run("calendar.show", &json!({"account": mix["account"], "calendar": mix["calendarId"], "shown": true})).is_ok(), "{mix}");

    assert_eq!(shown(&mut s), before, "the window as it was, the mail as unread as it was");
    assert!(s.take_jobs().is_empty(), "nothing asked of a server");
}

#[test]
fn what_agents_ask_wrongly_is_said() {
    let mut s = sample_session("agents-wrong");
    for (tool, args) in [
        ("no_such_tool", json!({})),
        ("read_message", json!({"key": "not a key"})),
        ("read_message", json!({})),
        ("search_mail", json!({"query": "  "})),
        ("search_mail", json!({"query": "x", "folder": "INBOX"})),
        ("list_messages", json!({"account": "nobody"})),
        ("list_messages", json!({"folder": "No such folder"})),
        ("list_events", json!({"from": "yesterday"})),
        ("list_events", json!({"from": "2026-12-01", "to": "2026-11-01"})),
        ("list_events", json!({"from": "2026-01-01", "to": "2027-06-01"})),
        ("everything_with", json!({"email": "not an address"})),
    ] {
        assert!(s.agent_read(tool, &args).is_err(), "{tool} {args}");
    }
    // Numbers past the most are the most; junk where a number goes is the default.
    let r = s.agent_read("list_messages", &json!({"limit": 1_000_000, "offset": -4})).unwrap();
    assert!(r["messages"].as_array().unwrap().len() <= crate::agents::MESSAGES_MAX);
    // Every tool listed, read only, with a schema of its arguments.
    let tools = crate::agents::agent_tool_list();
    assert_eq!(tools.len(), crate::agents::AGENT_TOOLS.len());
    assert!(tools.iter().all(|t| t["annotations"]["readOnlyHint"] == true && t["inputSchema"]["type"] == "object"));
}

/// Looking someone up asks no organisation's directory (an Exchange account's): what agents read
/// is asked of no server, whatever they look for.
#[test]
fn agents_ask_no_directory_for_people() {
    let mut s = sample_session("agents-directory");
    s.run("account.add", &json!({"email": "riley@contoso.example", "password": "pw", "username": "CONTOSO\\riley", "ews": "mail.contoso.example"}))
        .unwrap();
    s.take_jobs();
    for q in ["zoe", "Morgan Lee", "ana@soundlab.example"] {
        s.agent_read("find_people", &json!({"query": q})).unwrap();
    }
    let asked: Vec<String> = s.take_jobs().iter().map(|j| format!("{j:?}")).filter(|j| j.contains("SearchDirectory")).collect();
    assert!(asked.is_empty(), "{asked:?}");
    // The window's own suggestions still ask it, as they did.
    s.suggest_contacts("Morgan Lee", 10);
    assert!(s.take_jobs().iter().any(|j| format!("{j:?}").contains("SearchDirectory")));
}

/// An account kept from agents (File › Options › AI agents) is left out of all they read, as if
/// it weren't there, and a command naming it isn't run. Commands at all only once the user lets
/// agents ask to run them: until then they read.
#[test]
fn an_account_kept_from_agents_is_left_out_of_all_they_read() {
    let mut s = sample_session("agents-kept");
    let other = s.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let inbox = s.agent_read("list_messages", &json!({"account": "sample"})).unwrap();
    let key = inbox["messages"][0]["key"].as_str().unwrap().to_string();
    let day = |t: i64| {
        let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let week = json!({"from": day(NOW), "to": day(NOW + 6 * 86_400)});
    assert!(!s.agent_read("list_events", &week).unwrap()["events"].as_array().unwrap().is_empty());
    // Read only first: no command, whatever it is.
    let read_only = s.agent_may_run("view.mail", &json!({})).unwrap_err();
    assert!(read_only.contains("read only"), "{read_only}");

    s.run("options.agentsAccount", &json!({"account": "sample", "on": false})).unwrap();
    let accounts = s.agent_read("list_accounts", &json!({})).unwrap();
    let ids: Vec<&str> = accounts.as_array().unwrap().iter().filter_map(|a| a["account"].as_str()).collect();
    assert_eq!(ids, [other.as_str()]);
    assert!(s.agent_read("list_messages", &json!({"account": "sample"})).unwrap_err().contains("no account"));
    assert!(s.agent_read("search_mail", &json!({"query": "x", "account": "sample"})).is_err());
    assert!(s.agent_read("read_message", &json!({"key": key})).is_err());
    for q in ["from:ana", "ambience"] {
        assert_eq!(s.agent_read("search_mail", &json!({"query": q})).unwrap()["found"], 0, "{q}");
    }
    assert!(s.agent_read("list_events", &week).unwrap()["events"].as_array().unwrap().is_empty());
    assert!(s.agent_read("list_tasks", &json!({"done": true})).unwrap().as_array().unwrap().is_empty());
    let people = s.agent_read("find_people", &json!({"query": "zo"})).unwrap();
    assert!(!people.to_string().contains("studio.example"), "{people}");
    let zoe = s.agent_read("everything_with", &json!({"email": "zoe@studio.example"})).unwrap();
    assert_eq!(zoe["messages"], 0, "{zoe}");
    for part in ["conversations", "files", "links", "meetings", "people"] {
        assert!(zoe[part].as_array().unwrap().is_empty(), "{part}: {zoe}");
    }

    // Let ask to run commands: one naming the account kept, anywhere in its params, isn't.
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    assert!(s.agent_may_run("view.mail", &json!({})).is_ok());
    for params in [json!({"keys": [key]}), json!({"account": "sample"}), json!({"deep": [{"x": {"key": "sample:1:1:INBOX"}}]})] {
        let refused = s.agent_may_run("mail.flag", &params).unwrap_err();
        assert!(refused.contains("kept from AI agents"), "{params}: {refused}");
    }
    assert!(s.agent_may_run("mail.flag", &json!({"note": "sampled"})).is_ok(), "a word that only starts like it");
    // A reminder's key names its account before a bar.
    assert!(s.agent_may_run("reminders.dismiss", &json!({"key": "sample|standup|1795000000"})).is_err());

    // Read again once let back in; an account there isn't can't be kept.
    s.run("options.agentsAccount", &json!({"account": "sample"})).unwrap();
    assert!(s.agent_read("search_mail", &json!({"query": "from:ana"})).unwrap()["found"].as_u64().unwrap() > 0);
    assert!(s.run("options.agentsAccount", &json!({"account": "nobody", "on": false})).is_err());
    assert!(s.prefs.agents_hidden.is_empty());
}

/// Issue #255: a command that acts on the selection takes the messages to act on (`keys`), as an
/// agent can't click: they're selected first, as clicks would. Only from the list shown; none, or
/// one not there, is refused with nothing done. The command list says which take them.
#[test]
fn a_selection_command_takes_the_messages_named() {
    let mut s = sample_session("agents-keys");
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.selection.clear();
    let keys: Vec<String> = s.list.iter().take(2).map(|m| m.key.to_id()).collect();
    let before = s.list.len();
    assert!(matches!(s.run("mail.delete", &json!({})), Err(CmdError::Disabled(_))), "nothing selected, none named");
    assert!(matches!(s.run("mail.delete", &json!({"keys": []})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("mail.delete", &json!({"keys": ["sample:1:999999:INBOX"]})), Err(CmdError::Params(_))), "not in the list");
    assert_eq!(s.list.len(), before, "nothing deleted");
    s.run("mail.delete", &json!({"keys": keys})).unwrap();
    assert_eq!(s.list.len(), before - 2);
    assert!(!s.list.iter().any(|m| keys.contains(&m.key.to_id())), "those two");
    let listed = s.registry().describe();
    let said = |id: &str| listed.as_array().unwrap().iter().find(|c| c["id"] == id).map(|c| c.get("keys").is_some());
    assert_eq!((said("mail.delete"), said("mail.flag"), said("mail.new")), (Some(true), Some(true), Some(false)));
}

/// Issue #281: a meeting deleted with `notify: false` runs without asking only when nothing tells
/// its guests: not Exchange's server (through Graph), nor a CalDAV server that schedules a meeting
/// it wasn't told MailCraft does, as it cancels it for the organizer.
#[test]
fn deleting_without_telling_is_asked_when_the_server_tells() {
    let mut s = Session::open(Some(temp("agents-notify")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let cal = "https://dav.example.org/cal/riley/";
    let person = |email: &str| mailcraft_model::ical::Attendee { email: email.into(), ..Default::default() };
    let p = s.pim_mut(&id);
    p.calendars.push(mailcraft_model::pim::CalendarInfo { id: cal.into(), name: "Calendar".into(), ..Default::default() });
    p.events.push(mailcraft_model::pim::StoredEvent {
        calendar: cal.into(),
        href: format!("{cal}review.ics"),
        event: mailcraft_model::ical::CalEvent {
            uid: "review".into(),
            summary: "Review".into(),
            start: NOW + 3600,
            end: NOW + 7200,
            organizer: Some(person("riley@studio.example")),
            attendees: vec![person("guest@example.org")],
            ..Default::default()
        },
        ..Default::default()
    });
    let asks = |s: &Session, params: Value| s.registry().get("event.delete").and_then(|c| c.asks).expect("marked")(s, &params);
    let quietly = json!({"uid": "review", "notify": false});
    assert!(asks(&s, json!({"uid": "review"})), "MailCraft tells them");
    assert!(!asks(&s, quietly.clone()), "nobody tells them");
    s.pim.get_mut(&id).unwrap().auto_schedule = true;
    assert!(asks(&s, quietly.clone()), "a server that schedules it cancels it itself");
    s.pim.get_mut(&id).unwrap().events[0].event.client_scheduled = true;
    assert!(!asks(&s, quietly.clone()), "one MailCraft schedules: the server leaves it to MailCraft");
    s.accounts.iter_mut().filter(|a| a.config.id == id).for_each(|a| a.config.graph = Some("https://graph.microsoft.com/v1.0".into()));
    assert!(asks(&s, quietly), "Exchange tells them itself");
}

#[test]
fn expanded_read_tools_and_hidden_account_isolation() {
    let mut s = sample_session("agents-expanded");
    let other = s.run("account.add", &json!({"email": "riley@other.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    let before = shown(&mut s);
    s.take_jobs();

    // Thread, attachment preview, drafts, outbox.
    let by_text = s.agent_read("search_mail", &json!({"query": "ambience"})).unwrap();
    let key = by_text["messages"][0]["key"].as_str().unwrap().to_string();
    let thread = s.agent_read("read_thread", &json!({"key": key})).unwrap();
    assert!(thread["total"].as_u64().unwrap() >= 1, "{thread}");
    let preview = s.agent_read("preview_attachment", &json!({"key": key, "index": 0})).unwrap();
    assert!(preview["text"].as_str().is_some_and(|t| t.contains("BEGIN:VCALENDAR")), "{preview}");

    let drafts = s.agent_read("list_drafts", &json!({})).unwrap();
    assert!(drafts["drafts"].is_array(), "{drafts}");
    let outbox = s.agent_read("list_outbox", &json!({})).unwrap();
    assert!(outbox["items"].is_array(), "{outbox}");

    // Calendar, search_events, free time, reminders, task lists, contacts, notes.
    let cals = s.agent_read("list_calendars", &json!({})).unwrap();
    assert!(!cals["calendars"].as_array().unwrap().is_empty(), "{cals}");
    let found_ev = s.agent_read("search_events", &json!({"query": "Sound mix"})).unwrap();
    assert!(!found_ev["events"].as_array().unwrap().is_empty(), "{found_ev}");
    let day = |t: i64| {
        let (y, m, d) = mailcraft_model::dates::civil_from_days(s.clock.local_day(t));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let free = s.agent_read("find_free_time", &json!({"from": day(NOW), "to": day(NOW + 5 * 86_400), "minutes": 30})).unwrap();
    assert!(free["slots"].is_array(), "{free}");
    let reminders = s.agent_read("list_reminders", &json!({})).unwrap();
    assert!(reminders["reminders"].is_array(), "{reminders}");
    let task_lists = s.agent_read("list_task_lists", &json!({})).unwrap();
    assert!(task_lists["lists"].is_array(), "{task_lists}");
    let contacts = s.agent_read("list_contacts", &json!({})).unwrap();
    assert!(contacts["contacts"].is_array(), "{contacts}");
    let notes = s.agent_read("list_notes", &json!({})).unwrap();
    assert!(notes["notes"].is_array(), "{notes}");

    // Rules, search folders, categories, junk lists, storage status.
    let rules = s.agent_read("list_rules", &json!({})).unwrap();
    assert!(rules["rules"].is_array(), "{rules}");
    let sf = s.agent_read("list_search_folders", &json!({})).unwrap();
    assert!(sf["searchFolders"].is_array(), "{sf}");
    let cats = s.agent_read("list_categories", &json!({})).unwrap();
    assert!(cats["categories"].is_array(), "{cats}");
    let junk = s.agent_read("list_junk_lists", &json!({})).unwrap();
    assert!(junk["blocked"].is_array() && junk["safe"].is_array(), "{junk}");
    let storage = s.agent_read("storage_status", &json!({})).unwrap();
    assert_eq!(storage["encryption"]["enabled"], false, "{storage}");

    // Semantic snapshot collects mail + PIM items cleanly without mutating UI state.
    let snap = s.agent_semantic_snapshot(&json!({"query": "sound mix", "sources": ["all"]}), true).unwrap();
    assert!(!snap.candidates.is_empty() && !snap.pim_items.is_empty());

    assert_eq!(shown(&mut s), before, "all new read tools must leave UI state untouched");
    assert!(s.take_jobs().is_empty(), "all new read tools must trigger zero network jobs");

    // Hide `sample`: every new tool and semantic snapshot must exclude it completely.
    s.run("options.agentsAccount", &json!({"account": "sample", "on": false})).unwrap();
    assert!(s.agent_read("read_thread", &json!({"key": key})).is_err());
    assert!(s.agent_read("preview_attachment", &json!({"key": key, "index": 0})).is_err());
    assert!(s.agent_read("list_calendars", &json!({})).unwrap()["calendars"].as_array().unwrap().iter().all(|c| c["account"] != "sample"));
    assert!(s.agent_read("search_events", &json!({"query": "Sound mix"})).unwrap()["events"].as_array().unwrap().is_empty());
    assert!(s.agent_read("list_contacts", &json!({})).unwrap()["contacts"].as_array().unwrap().iter().all(|c| c["account"] != "sample"));
    assert!(s.agent_read("list_notes", &json!({})).unwrap()["notes"].as_array().unwrap().iter().all(|n| n["account"] != "sample"));
    assert!(s.agent_read("storage_status", &json!({})).unwrap()["accounts"].as_array().unwrap().iter().all(|a| a["account"] == other));
    let hidden_snap = s.agent_semantic_snapshot(&json!({"query": "sound mix", "sources": ["all"]}), true).unwrap();
    assert!(hidden_snap.candidates.iter().all(|(m, _)| m.key.account != "sample"));
    assert!(hidden_snap.pim_items.iter().all(|p| p.account != "sample"));
}

#[test]
fn atomic_drafts_organize_and_rules_preserve_user_state() {
    let mut s = sample_session("agents-atomic");
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    // User is actively writing an unrelated compose!
    s.run("mail.new", &json!({"account": "sample", "to": "user@example.com"})).unwrap();
    s.run("compose.update", &json!({"subject": "User WIP", "body": "Do not clobber"})).unwrap();
    let user_compose_id = s.compose.as_ref().unwrap().id;
    let projects_list: Vec<String> = s.list.iter().map(|m| m.key.to_id()).collect();

    // 1. Create a draft atomically without clobbering user's compose.
    let created =
        s.run("draft.create", &json!({"account": "sample", "to": "zoe@studio.example", "subject": "Draft 1", "body": "Hello Zoe"})).unwrap();
    let draft_key = created["key"].as_str().expect("local draft key").to_string();
    assert_eq!(s.compose.as_ref().unwrap().id, user_compose_id);
    assert_eq!(s.compose.as_ref().unwrap().subject, "User WIP");

    // 2. Update that draft atomically.
    let updated = s.run("draft.update", &json!({"key": draft_key, "subject": "Draft 1 (rev 2)", "body": "Updated body"})).unwrap();
    let draft_key_v2 = updated["key"].as_str().expect("updated draft key").to_string();
    let read_draft = s.agent_read("read_message", &json!({"key": draft_key_v2})).unwrap();
    assert_eq!(read_draft["subject"], "Draft 1 (rev 2)");
    assert!(read_draft["text"].as_str().unwrap().contains("Updated body"));
    assert_eq!(s.compose.as_ref().unwrap().subject, "User WIP");

    // 3. Reply draft against an Inbox message (NOT on screen — Projects is open!).
    let inbox_msg_key = s.agent_read("list_messages", &json!({"account": "sample", "folder": "INBOX", "limit": 1})).unwrap()["messages"][0]["key"]
        .as_str()
        .unwrap()
        .to_string();
    let replied = s.run("draft.reply", &json!({"key": inbox_msg_key, "mode": "reply", "body": "Looks great!"})).unwrap();
    let reply_key = replied["key"].as_str().expect("reply draft key").to_string();
    let reply_body = s.agent_read("read_message", &json!({"key": reply_key})).unwrap();
    assert!(reply_body["text"].as_str().unwrap().contains("Looks great!"), "{reply_body}");
    assert_eq!(s.compose.as_ref().unwrap().subject, "User WIP");

    // 4. Send the updated draft atomically (must be marked `.asks()` in registry!).
    let send_asks = s.registry().get("draft.send").and_then(|c| c.asks).expect("draft.send must ask");
    assert!(send_asks(&s, &json!({"key": draft_key_v2})));
    let sent = s.run("draft.send", &json!({"key": draft_key_v2, "checked": true})).unwrap();
    assert!(sent.get("sent").is_some(), "{sent}");
    assert_eq!(s.compose.as_ref().unwrap().subject, "User WIP");

    // 5. Delete the reply draft (consent check: false for trash move, true for permanent).
    let del_draft_asks = s.registry().get("draft.delete").and_then(|c| c.asks).expect("draft.delete asks_when");
    assert!(!del_draft_asks(&s, &json!({"key": reply_key})));
    assert!(del_draft_asks(&s, &json!({"key": reply_key, "permanent": true})));
    s.run("draft.delete", &json!({"key": reply_key})).unwrap();

    // 6. Organize an Inbox message while Projects is open (must not disturb Projects list!).
    s.run("mail.organize", &json!({"keys": [inbox_msg_key], "action": "flag"})).unwrap();
    let org_asks = s.registry().get("mail.organize").and_then(|c| c.asks).expect("mail.organize asks_when");
    assert!(!org_asks(&s, &json!({"keys": [inbox_msg_key], "action": "archive"})));
    assert!(!org_asks(&s, &json!({"keys": [inbox_msg_key], "action": "delete"})));
    assert!(org_asks(&s, &json!({"keys": [inbox_msg_key], "action": "delete", "permanent": true})));
    let after_projects_list: Vec<String> = s.list.iter().map(|m| m.key.to_id()).collect();
    assert_eq!(after_projects_list, projects_list, "Projects view list stays intact");
    assert_eq!(s.compose.as_ref().unwrap().subject, "User WIP");

    // 7. rules.add + rules.update + storage.status.
    s.run("rules.add", &json!({"rule": {"name": "Auto flag", "conditions": [{"if": "subject", "value": "poster"}], "actions": [{"do": "flag"}]}}))
        .unwrap();
    s.run("rules.update", &json!({"index": 0, "enabled": false})).unwrap();
    assert!(!s.rules[0].enabled);
    let st = s.run("storage.status", &json!({})).unwrap();
    assert_eq!(st["encryption"]["enabled"], false);
}
