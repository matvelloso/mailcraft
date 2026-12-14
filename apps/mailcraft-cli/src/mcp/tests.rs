//! Issue #255: `mailcraft-cli mcp`, MailCraft's MCP server, on the sample mailbox with no MailCraft
//! open: the MCP lifecycle, the tools listed, the mail read, and what only the open window does
//! refused with what to do.

use super::*;

/// The sample mailbox in a data folder of its own, and its files' folder.
fn sample(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("mailcraft-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let files = root.join(mailcraft_engine::store::location::FILES_FOLDER);
    let store = crate::open_store(&root, &files).unwrap();
    let c = crate::clock();
    mailcraft_engine::sample::seed_if_empty_at(&store, c.now, i64::from(c.offset)).unwrap();
    (root, files)
}

fn call(id: u64, name: &str, args: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string()
}

/// The text a tool's result holds, and whether it's an error.
fn text(reply: &Value) -> (String, bool) {
    let r = &reply["result"];
    (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
}

#[test]
fn the_mcp_server_reads_the_data_folder_without_mailcraft_open() {
    let (root, files) = sample("read");
    settings(&root, json!({"agents": true}));
    let mut server = Server::new(INFO, MailTools::new(root.clone(), files));
    let mut ask = |line: String| -> Value { serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap_or(Value::Null) };
    let init = ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}).to_string());
    assert_eq!(init["result"]["serverInfo"]["name"], "mailcraft", "{init}");
    let listed = ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string());
    let tools: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for name in [
        "list_accounts",
        "search_mail",
        "read_message",
        "list_events",
        "everything_with",
        "execute_command",
        "list_commands",
        "inspect",
        "screenshot",
    ] {
        assert!(tools.contains(&name), "{name}: {tools:?}");
    }
    let (found, error) = text(&ask(call(3, "search_mail", json!({"query": "ambience"}))));
    assert!(!error && found.contains("Sound mix, version 3"), "{found}");
    assert!(!text(&ask(call(4, "list_events", json!({})))).1);
    // Only the open window runs a command, once the user allows it: said what to do.
    let (said, error) = text(&ask(call(5, "execute_command", json!({"command": "mail.flag"}))));
    assert!(error && said.contains("File › Options › AI agents"), "{said}");
    let (said, error) = text(&ask(call(6, "screenshot", json!({}))));
    assert!(error && said.contains("AI agents"), "{said}");
    assert!(text(&ask(call(7, "read_message", json!({"key": "nonsense"})))).1);
    // Arguments a tool doesn't have: refused before anything runs.
    let wrong = ask(call(8, "search_mail", json!({"query": "x", "nonsense": 1})));
    assert!(wrong.get("error").is_some() || text(&wrong).1, "{wrong}");
    let _ = std::fs::remove_dir_all(&root);
}

/// MailCraft's settings, `ui.json` in the data folder as the app writes it.
fn settings(root: &Path, prefs: Value) {
    std::fs::write(root.join("ui.json"), json!({"prefs": prefs}).to_string()).unwrap();
}

#[test]
fn agents_are_let_in_as_mailcrafts_settings_say() {
    let (root, files) = sample("consent");
    let mut tools = MailTools::new(root.clone(), files);
    let refused = |tools: &mut MailTools| tools.run("list_accounts", &json!({})).unwrap_err();
    assert_eq!(refused(&mut tools), NOT_LET_IN, "no settings: nothing read");
    settings(&root, json!({"agents": false}));
    assert_eq!(refused(&mut tools), NOT_LET_IN);
    std::fs::write(root.join("ui.json"), "not json").unwrap();
    assert_eq!(refused(&mut tools), NOT_LET_IN, "unreadable: nothing read");
    settings(&root, json!({"agents": true}));
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    // Which accounts are kept from agents can't be read: refused, not taken as none kept.
    settings(&root, json!({"agents": true, "agentsHidden": 5}));
    assert!(refused(&mut tools).contains("couldn't be read"));
    // Another setting this version can't read is no reason to refuse.
    settings(&root, json!({"agents": true, "density": {"from": "the future"}}));
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// With MailCraft closed, an account the user keeps from agents stays kept: the settings are read
/// before each call.
#[test]
fn an_account_kept_from_agents_stays_kept_with_mailcraft_closed() {
    let (root, files) = sample("kept");
    settings(&root, json!({"agents": true, "agentsHidden": ["sample"]}));
    let mut tools = MailTools::new(root.clone(), files);
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap(), json!([]));
    assert_eq!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"], 0);
    assert!(tools.run("list_messages", &json!({"account": "sample"})).is_err());
    settings(&root, json!({"agents": true}));
    assert!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// An assistant stays connected all day: between its calls, the data folder is free for
/// MailCraft to open, as it does at its start.
#[test]
fn the_data_folder_is_let_go_after_each_call() {
    let (root, files) = sample("let-go");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files.clone());
    assert!(tools.run("search_mail", &json!({"query": "ambience"})).unwrap()["found"].as_u64().unwrap() > 0);
    // MailCraft's store, as it opens at its start, and the account's mail in it (a data file is
    // opened as it's first read). A data file being sealed as the call ended is let go of a
    // moment later, as after any `mailcraft-cli` command; never held until the next call.
    let opens = || {
        let app = Store::packed(&root, &files).unwrap();
        app.load_folders("sample").is_ok().then_some(app)
    };
    let mut app = opens();
    for _ in 0..100 {
        if app.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        app = opens();
    }
    let app = app.expect("MailCraft opens its mail after an agent's call");
    // And while MailCraft has it, a call says so, rather than reading under it.
    let said = tools.run("search_mail", &json!({"query": "ambience"})).unwrap_err();
    assert!(said.contains("MailCraft has its data folder open"), "{said}");
    drop(app);
    // Calls one after another, each opening the folder afresh.
    for _ in 0..5 {
        assert!(tools.run("list_messages", &json!({"limit": 1})).is_ok());
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// An organisation that turns AI agents off (issue #245) is followed with MailCraft closed too,
/// whatever the person's own setting says.
#[test]
fn an_organisation_turning_agents_off_is_followed_here() {
    let (root, files) = sample("org-off");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let locked = json!({"settings": {"agents": {"value": false, "locked": true}}});
    tools.organisation = mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), locked, true)]);
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap_err(), NOT_LET_IN);
    // A profile that leaves them on is read, and nothing of it written by a call that reads.
    let signature = json!({"signature": {"name": "Studio", "text": "{name}, Studio", "locked": true}});
    tools.organisation = mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), signature, true)]);
    let accounts = std::fs::read(root.join("accounts.json")).unwrap();
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), accounts, "the accounts' settings as they were");
    let _ = std::fs::remove_dir_all(&root);
}

/// Issue #444: with MailCraft closed, an agent's search counts weeks from the first day chosen
/// in the app: the sample's mail on a day this week has from that day, not from Monday (or the
/// other way round, on a Sunday), is found as the app finds it.
#[test]
fn an_agents_search_counts_weeks_from_the_apps_first_day() {
    use chrono::{Datelike, Local, TimeZone};
    let today = Local::now().date_naive();
    let sunday = today.weekday().num_days_from_monday() == 6;
    let (first, day) = if sunday {
        (6, today.pred_opt().unwrap())
    } else {
        (today.succ_opt().unwrap().weekday().num_days_from_monday(), today - chrono::Days::new(6))
    };
    // The sample's newest mail is 12 minutes before it's made: at noon that day.
    let at = Local.from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap()).earliest().unwrap().timestamp() + 12 * 60;
    let root = std::env::temp_dir().join(format!("mailcraft-mcp-first-day-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let files = root.join(mailcraft_engine::store::location::FILES_FOLDER);
    {
        let store = crate::open_store(&root, &files).unwrap();
        let offset = Local.timestamp_opt(at, 0).unwrap().offset().local_minus_utc();
        mailcraft_engine::sample::seed_if_empty_at(&store, at, i64::from(offset)).unwrap();
    }
    let mut tools = MailTools::new(root.clone(), files);
    let mut found = |prefs: Value| {
        settings(&root, prefs);
        tools.run("search_mail", &json!({"query": "received:thisweek"})).unwrap()["found"].as_u64().unwrap_or(0)
    };
    let monday = found(json!({"agents": true}));
    let chosen = found(json!({"agents": true, "firstDay": first}));
    let _ = std::fs::remove_dir_all(&root);
    let (with, without) = if sunday { (monday, chosen) } else { (chosen, monday) };
    assert_eq!(without, 0, "first day {first}");
    assert!(with > 0, "first day {first}");
}

#[test]
fn the_mcp_server_exposes_all_capabilities_and_maps_actions_to_real_commands() {
    let (root, files) = sample("all-caps");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let listed = tools.list();
    let names: Vec<&str> = listed.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        // Read tools
        "list_accounts",
        "list_messages",
        "search_mail",
        "semantic_search",
        "read_message",
        "read_thread",
        "preview_attachment",
        "list_drafts",
        "list_outbox",
        "list_calendars",
        "list_events",
        "search_events",
        "find_free_time",
        "list_reminders",
        "list_tasks",
        "list_task_lists",
        "find_people",
        "list_contacts",
        "list_notes",
        "everything_with",
        "list_rules",
        "list_search_folders",
        "list_categories",
        "list_junk_lists",
        "storage_status",
        // Action tools
        "create_draft",
        "reply_draft",
        "update_draft",
        "delete_draft",
        "send_mail",
        "organize_messages",
        "manage_folder",
        "create_event",
        "update_event",
        "delete_event",
        "respond_to_invite",
        "manage_reminder",
        "create_rule",
        "update_rule",
        "delete_rule",
        "run_rules",
        "manage_search_folder",
        "manage_category",
        "update_junk_list",
        "get_vacation",
        "set_vacation",
        "create_task",
        "update_task",
        "complete_task",
        "delete_task",
        "create_contact",
        "update_contact",
        "delete_contact",
        "create_note",
        "update_note",
        "delete_note",
        // Escape hatch & window
        "execute_command",
        "list_commands",
        "inspect",
        "screenshot",
    ] {
        assert!(names.contains(&expected), "missing MCP tool `{expected}` in {names:?}");
    }
    // Every tool must have a valid JSON Schema object and annotations.
    for t in &listed {
        assert_eq!(t["inputSchema"]["type"], "object", "bad schema on {}", t["name"]);
        assert!(t["annotations"]["readOnlyHint"].is_boolean(), "missing annotations on {}", t["name"]);
    }

    // Verify every mapped typed action corresponds to an actual engine command in Session::registry().
    let session = Session::open(None, crate::clock());
    let reg = session.registry();
    let sample_args = [
        ("create_draft", json!({"to": "a@example.com"})),
        ("reply_draft", json!({"key": "sample:1:1:INBOX"})),
        ("update_draft", json!({"key": "sample:1:1:Drafts"})),
        ("delete_draft", json!({"key": "sample:1:1:Drafts"})),
        ("send_mail", json!({"to": "a@example.com", "subject": "Hi"})),
        ("organize_messages", json!({"keys": ["sample:1:1:INBOX"], "action": "flag"})),
        ("manage_folder", json!({"action": "create", "name": "Test"})),
        ("manage_folder", json!({"action": "rename", "folder": "Test", "name": "Test2"})),
        ("manage_folder", json!({"action": "delete", "folder": "Test2"})),
        ("manage_folder", json!({"action": "empty", "role": "trash"})),
        ("manage_folder", json!({"action": "markAllRead", "folder": "INBOX"})),
        ("create_event", json!({"summary": "Sync", "start": "2026-12-20T10:00"})),
        ("update_event", json!({"uid": "ev1", "summary": "Sync 2"})),
        ("delete_event", json!({"uid": "ev1"})),
        ("respond_to_invite", json!({"uid": "ev1", "answer": "accepted"})),
        ("manage_reminder", json!({"action": "dismiss"})),
        ("manage_reminder", json!({"action": "snooze", "key": "k", "minutes": 15})),
        ("create_rule", json!({"rule": {"name": "R", "conditions": [], "actions": []}})),
        ("update_rule", json!({"index": 0, "enabled": false})),
        ("delete_rule", json!({"index": 0})),
        ("run_rules", json!({"inbox": true})),
        ("manage_search_folder", json!({"action": "create", "name": "Unread", "query": "is:unread"})),
        ("manage_search_folder", json!({"action": "edit", "name": "Unread", "query": "is:flagged"})),
        ("manage_search_folder", json!({"action": "delete", "name": "Unread"})),
        ("manage_category", json!({"action": "create", "name": "Urgent"})),
        ("manage_category", json!({"action": "edit", "name": "Urgent", "newName": "P0"})),
        ("manage_category", json!({"action": "delete", "name": "P0"})),
        ("update_junk_list", json!({"list": "blocked", "entry": "spam@example.com"})),
        ("get_vacation", json!({})),
        ("set_vacation", json!({"enabled": false})),
        ("create_task", json!({"title": "Ship"})),
        ("update_task", json!({"uid": "t1", "title": "Shipped"})),
        ("complete_task", json!({"uid": "t1"})),
        ("delete_task", json!({"uid": "t1"})),
        ("create_contact", json!({"name": "Ada"})),
        ("update_contact", json!({"uid": "c1", "name": "Ada L."})),
        ("delete_contact", json!({"uid": "c1"})),
        ("create_note", json!({"text": "Remember"})),
        ("update_note", json!({"uid": "n1", "text": "Updated"})),
        ("delete_note", json!({"uid": "n1"})),
    ];
    for (tool_name, args) in sample_args {
        let (cmd, _) = actions::map_action(tool_name, &args).expect("action mapped").unwrap();
        assert!(reg.get(cmd).is_some(), "MCP action `{tool_name}` mapped to nonexistent engine command `{cmd}`");
        // With MailCraft closed, every typed action tool must refuse and explain how to enable it.
        let err = tools.run(tool_name, &args).unwrap_err();
        assert!(err.contains("File › Options › AI agents"), "{tool_name}: {err}");
    }

    // Verify new read tools work cleanly while MailCraft is closed.
    let cals = tools.run("list_calendars", &json!({})).unwrap();
    assert!(!cals["calendars"].as_array().unwrap().is_empty(), "{cals}");
    assert!(tools.run("list_rules", &json!({})).unwrap()["rules"].is_array());
    assert!(tools.run("list_categories", &json!({})).unwrap()["categories"].is_array());
    assert!(tools.run("list_junk_lists", &json!({})).unwrap()["blocked"].is_array());
    assert_eq!(tools.run("storage_status", &json!({})).unwrap()["encryption"]["enabled"], false);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_mcp_server_reads_encrypted_storage_with_key_and_fails_locked_without() {
    use mailcraft_engine::store::{EncryptionMode, StorageKey};

    let (root, files) = sample("encrypted");
    settings(&root, json!({"agents": true}));
    let key = StorageKey::generate();
    {
        let store = Store::open_packed(&root, &files).unwrap();
        store.enable_encryption(&key, EncryptionMode::Env, None).unwrap();
    }

    // Without the key: fails cleanly as locked, leaving encrypted files intact.
    let mut locked_tools = MailTools::new(root.clone(), files.clone());
    let err = locked_tools.run("list_accounts", &json!({})).unwrap_err();
    assert!(err.to_lowercase().contains("lock") || err.to_lowercase().contains("encrypt"), "{err}");

    // With the key: every MCP read tool unlocks and reads encrypted mail, calendar, and status.
    let mut tools = MailTools::new(root.clone(), files);
    tools.storage_key = Some(key);
    let status = tools.run("storage_status", &json!({})).unwrap();
    assert_eq!(status["encryption"]["enabled"], true, "{status}");
    assert_eq!(status["encryption"]["unlocked"], true, "{status}");
    assert_eq!(status["encryption"]["mode"], "env", "{status}");

    let found = tools.run("search_mail", &json!({"query": "ambience"})).unwrap();
    assert!(found["found"].as_u64().unwrap() >= 1, "{found}");
    let key_id = found["messages"][0]["key"].as_str().unwrap().to_string();
    let thread = tools.run("read_thread", &json!({"key": key_id})).unwrap();
    assert!(thread["total"].as_u64().unwrap() >= 1, "{thread}");
    let preview = tools.run("preview_attachment", &json!({"key": key_id, "index": 0})).unwrap();
    assert!(preview["text"].as_str().is_some_and(|t| t.contains("BEGIN:VCALENDAR")), "{preview}");

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(feature = "semantic")]
#[test]
#[ignore = "requires the verified offline E5 bundle"]
fn semantic_search_over_mcp_ranks_paraphrases_encrypted_and_respects_hidden_accounts() {
    use mailcraft_engine::store::{EncryptionMode, StorageKey};

    let (root, files) = sample("semantic");
    settings(&root, json!({"agents": true}));
    let key = StorageKey::generate();
    {
        let store = Store::open_packed(&root, &files).unwrap();
        store.enable_encryption(&key, EncryptionMode::Env, None).unwrap();
    }

    let mut tools = MailTools::new(root.clone(), files);
    tools.storage_key = Some(key);

    // 1. Paraphrase query that keyword search misses must rank Print Shop poster proof #1 via semantic_search!
    let kw = tools.run("search_mail", &json!({"query": "permission to start printing the festival artwork"})).unwrap();
    assert_eq!(kw["found"], 0, "keyword search should miss paraphrase: {kw}");

    let sem = tools
        .run("semantic_search", &json!({"query": "permission to start printing the festival artwork", "sources": ["mail"], "limit": 5}))
        .unwrap();
    assert_eq!(sem["semanticAvailable"], true, "{sem}");
    let top = &sem["results"][0];
    assert_eq!(top["source"], "mail", "{sem}");
    assert!(top["item"]["subject"].as_str().is_some_and(|s| s.to_lowercase().contains("poster")), "{sem}");

    // 2. search_mail with mode="hybrid" transparently uses semantic ranking too.
    let hybrid =
        tools.run("search_mail", &json!({"query": "permission to start printing the festival artwork", "mode": "hybrid", "limit": 5})).unwrap();
    assert_eq!(hybrid["semanticAvailable"], true, "{hybrid}");
    assert!(hybrid["results"][0]["item"]["subject"].as_str().is_some_and(|s| s.to_lowercase().contains("poster")), "{hybrid}");

    // 3. Cross-source semantic search across events & tasks finds matching non-mail items.
    let pim = tools.run("semantic_search", &json!({"query": "audio studio playback session", "sources": ["events", "tasks"], "limit": 5})).unwrap();
    assert_eq!(pim["semanticAvailable"], true, "{pim}");
    assert!(!pim["results"].as_array().unwrap().is_empty(), "{pim}");

    // 4. Hidden accounts are completely excluded from semantic_search!
    settings(&root, json!({"agents": true, "agentsHidden": ["sample"]}));
    let hidden = tools.run("semantic_search", &json!({"query": "permission to start printing the festival artwork", "sources": ["all"]})).unwrap();
    assert_eq!(hidden["found"], 0, "{hidden}");

    let _ = std::fs::remove_dir_all(&root);
}
