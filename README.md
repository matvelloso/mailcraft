# MailCraft · matvelloso fork

This is an independent fork of [ZIDAN44/mailcraft](https://github.com/ZIDAN44/mailcraft), created by **Zinadin Zidan and the MailCraft contributors**. They built the Rust mail engine, account sync, offline storage, calendar and desktop interface that make this fork possible. The [original project](https://mailcraft.dev) maintains its own downloads, roadmap and support channels.

This fork focuses on an Outlook-style desktop layout, private multilingual semantic search, AES-256-GCM encrypted local storage, a full-capability MCP server for AI assistants, one-line installation across macOS, Linux and Windows, and built-in automatic updates from this repository.

[Install](#install) · [Auto-updates](#automatic-updates) · [Encrypted local storage](#encrypted-local-storage) · [Full-capability MCP server](#full-capability-mcp-server) · [Try the sample inbox](#try-the-sample-inbox) · [How semantic search works](docs/semantic-search.md) · [MCP reference](docs/mcp.md) · [Release guide](docs/fork-releases.md)

![The redesigned MailCraft inbox with its blue header, ribbon, folder pane and reading pane](docs/images/fork-inbox.png)

## What changed in this fork

### Desktop interface

The default accent is blue. The top bar groups navigation, ribbon tabs and search, with a second row when space is tight. The ribbon, message rows, selection colors and reading pane have been adjusted to make the active folder, selected message and primary actions easier to spot. The same styling carries through to the [calendar work week](docs/images/fork-calendar.png). Teal remains available in appearance settings.

### Multilingual semantic search

Check **Semantic search** beside the arrow in **Search mail**. You can switch it on or off as you type without losing your query. If the model is missing, choose **Download** to fetch [Multilingual E5 Small](https://huggingface.co/intfloat/multilingual-e5-small) from this fork’s GitHub release assets, about 488 MB once per model revision. The model is verified before use. Mail text, queries and embeddings stay on your computer during inference.

Try *permission to start printing the festival artwork* in the sample Inbox. The Print Shop message about a poster proof should rank first even when keyword search finds nothing. Select a suggestion to open the message.

![Semantic search checkbox beside the query in the mail search box](docs/images/fork-search.png)

- The ranked section combines keyword and vector matches. Regular search stays available during indexing and when the model is unavailable.
- The pilot searches up to 5,000 locally available messages in one account per request. Filters, quoted searches and **All mailboxes** use keyword search. Calendar events and attachment contents are planned.
- Cached vectors are encrypted using a per-account key in the OS credential store (or using the local storage encryption key when storage encryption is active). The sample inbox and machines without a usable key use memory only. **Clear semantic index** in the scope menu clears cached vectors for that account. The shared model remains installed.

### Encrypted local storage

MailCraft can encrypt its local on-disk data at rest using **AES-256-GCM** with **HKDF-SHA256** domain separation (distinct derived keys for `.mailcraft` data files, root metadata documents, semantic vector caches, and key-verification checks) and **Argon2id** key derivation for passphrase mode.

- **What is encrypted:** per-account `.mailcraft` data files (message bodies, folder lists, calendars, contacts, tasks, notes, drafts, Outbox, and the local full-text search index), plain-file account stores, and sensitive root documents (`accounts.json`, `rules.json`, `snoozes.json`, `pending-marks.json`, `reply-watches.json`, `draft-follow-ups.json`, `templates.json`, `unsent.json`, `imports.json`). Enabling or rotating encryption rewrites packed `.mailcraft` databases via crash-safe copy-and-swap so no plaintext pages remain in freelist space.
- **Key modes:**
  - `keychain` *(default)* — generates a 256-bit random master key stored in the OS credential store (`MailCraft.Storage.v1`).
  - `passphrase` — derives the 256-bit key with Argon2id from `MAILCRAFT_STORAGE_PASSPHRASE` (or interactive prompt in the CLI).
  - `env` — reads a 256-bit key (hex or base64) from `MAILCRAFT_STORAGE_KEY`.
- **Safe lock behavior:** if a profile is encrypted and no valid key is available, MailCraft and `mailcraft-cli` refuse to open it as locked and never overwrite, repair, or quarantine encrypted data files.
- **Manage in UI or CLI:** toggle encryption, rotate the key, or decrypt in **File › Options › Data files**, or use the CLI:

```sh
mailcraft-cli storage status
mailcraft-cli storage encrypt --mode keychain     # or passphrase / env
mailcraft-cli storage rekey
mailcraft-cli storage decrypt
```

### Full-capability MCP server

`mailcraft-cli mcp` exposes **60 Model Context Protocol tools** covering MailCraft's full local-first feature set — working seamlessly with encrypted local storage (unlocked via keychain, `MAILCRAFT_STORAGE_KEY`, or `MAILCRAFT_STORAGE_PASSPHRASE`):

- **Search (keyword, semantic & hybrid):** `search_mail` uses each account's local full-text search index (and supports `mode: "keyword" | "semantic" | "hybrid"`), while `semantic_search` runs offline Multilingual E5 Small embeddings + Reciprocal Rank Fusion across **mail, calendar events, tasks, and notes**, including combined structured mail filters (`filter`, e.g. `from:ana has:attachment`). Semantic search works both when MailCraft is open (running off the UI thread via `agents.semantic`) and when closed (`mailcraft-cli` built with `--features semantic`).
- **Mail, threads, attachments, drafts & sending:** `list_accounts`, `list_messages`, `read_message`, `read_thread`, `preview_attachment`, `list_drafts`, `list_outbox`, `create_draft`, `reply_draft`, `update_draft`, `delete_draft`, `send_mail`, `organize_messages`, and `manage_folder` — atomic draft and organization tools never clobber what the user is currently reading or composing.
- **Calendar, free time, RSVPs & reminders:** `list_calendars`, `list_events`, `search_events`, `find_free_time`, `list_reminders`, `create_event`, `update_event`, `delete_event`, `respond_to_invite`, and `manage_reminder`.
- **Filters, rules, search folders, categories, junk & auto-replies:** `list_rules`, `create_rule`, `update_rule`, `delete_rule`, `run_rules`, `list_search_folders`, `manage_search_folder`, `list_categories`, `manage_category`, `list_junk_lists`, `update_junk_list`, `get_vacation`, and `set_vacation`.
- **Tasks, contacts, notes & storage:** `list_tasks`, `list_task_lists`, `create_task`, `update_task`, `complete_task`, `delete_task`, `find_people`, `list_contacts`, `create_contact`, `update_contact`, `delete_contact`, `everything_with`, `list_notes`, `create_note`, `update_note`, `delete_note`, and `storage_status`, alongside `list_commands`, `execute_command`, `inspect`, and `screenshot`.
- **Consent & privacy guarantees:** read-only tools and semantic search change nothing (messages stay unread) and work whether MailCraft is open or closed. All mutating tools require MailCraft to be open with **File › Options › AI agents** enabled and prompt for explicit approval in the window (sending mail, RSVPs, and permanent deletions always ask). Accounts hidden from AI agents are excluded from all reads, semantic search, and actions.

```sh
cargo run --locked -p mailcraft-cli --features semantic -- mcp
```

See the complete tool catalog and client configuration examples in [docs/mcp.md](docs/mcp.md).

## Install

Each one-line command fetches the latest release from [`matvelloso/mailcraft`](https://github.com/matvelloso/mailcraft/releases), verifies its SHA-256 checksum against the release's `SHA256SUMS.txt`, installs both **MailCraft** and **`mailcraft-cli`** (with offline semantic search and the 60-tool MCP server) for your user without administrator privileges, and enables automatic updates.

### macOS (Apple Silicon & Intel)

```sh
curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh
```

### Linux (x86-64 & ARM64)

```sh
curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh
```

### Windows (PowerShell, x64 & ARM64)

```powershell
irm https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.ps1 | iex
```

| Platform | CPUs | Application location | CLI location |
| --- | --- | --- | --- |
| macOS | Apple Silicon & Intel (universal) | `~/Applications/MailCraft.app` | `~/.local/bin/mailcraft-cli` |
| Linux | x86-64 & ARM64 | `~/.local/opt/mailcraft` | `~/.local/bin/mailcraft-cli` |
| Windows | x64 & ARM64 | `%LOCALAPPDATA%\Programs\MailCraft` | `%LOCALAPPDATA%\Programs\MailCraft\mailcraft-cli.exe` |

**Optional channels, specific versions, and rollback:**

- **Follow preview releases** (includes stable and preview builds):
  - macOS / Linux: `curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- preview`
  - Windows: `$env:MAILCRAFT_CHANNEL='preview'; irm https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.ps1 | iex`
- **Pin without automatic updates:** pass `pinned` (or a specific tag such as `v0.47.0`). Each release page also includes a release-pinned command embedding that release's exact installer checksum.
- **Roll back one version** (restores the previous installation kept in `.mailcraft-previous` and pins it):
  - macOS / Linux: `curl -fsSL https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.sh | sh -s -- rollback`
  - Windows: `$env:MAILCRAFT_CHANNEL='rollback'; irm https://raw.githubusercontent.com/matvelloso/mailcraft/main/packaging/fork/install-latest.ps1 | iex`

Rollback only swaps the application binaries; your mailbox data and settings live separately. Back up your profile before testing an older build, and avoid running upstream MailCraft and this fork against the same data directory simultaneously.

### Automatic updates

Builds installed from `matvelloso/mailcraft` automatically check this repository's GitHub Releases (`https://api.github.com/repos/matvelloso/mailcraft/releases`) shortly after startup and about once an hour (using `ETag` conditional requests):

- **Verified downloads:** every update is downloaded resumably into `<data>/updates` and verified by SHA-256 before staging (and verified against the release's Minisign signature `SHA256SUMS.txt.minisig` whenever the build carries `MAILCRAFT_UPDATE_PUBLIC_KEY`).
- **Safe atomic swaps:** once ready, MailCraft shows a banner with **Restart now** and **Later**, or installs automatically when you close MailCraft, keeping the previous copy in `.mailcraft-previous` for one-step rollback.
- **Manual checks & opt-out:** check immediately in **File › About › Check for updates** (and click **Download** to stage in-place), change update behavior in **File › Options › General › Update MailCraft by itself** (`Yes`, `Releases only`, or `No`), pin via the installer, or set `MAILCRAFT_NO_AUTO_UPDATE=1` for a single run.

## Try the sample inbox

From the checkout directory containing `Cargo.toml`, with Rust installed, run the following command. The sample inbox requires no credentials.

```sh
cargo run --locked -p mailcraft --features semantic -- --sample
```

From the parent directory, add `--manifest-path mailcraft/Cargo.toml` immediately after `cargo run`. Omit `--sample` to configure your own account. Browser sign-in depends on the build’s configured [OAuth client IDs](docs/oauth.md).

Before the first model release, prepare the model from its pinned upstream revision. Development builds discover this directory automatically.

```sh
cargo run --locked --release --manifest-path tools/semantic-bench/Cargo.toml -- install --download tools/semantic-bench/bundle
```

For an offline installation, use the [verified bundle instructions](tools/semantic-bench/README.md) and set `MAILCRAFT_SEMANTIC_MODEL` to the bundle directory.

## Features

- **Familiar:** three panes, a ribbon and the usual Outlook shortcuts. Drag messages onto folders.
- **Accounts:** IMAP or POP with SMTP, JMAP, and Exchange Online (Graph) or on-premises (EWS). In builds with Microsoft OAuth configured, sign in with Microsoft, add Gmail with an [app password](docs/oauth.md#add-the-account-with-an-app-password), see *All Inboxes*, open `.pst` and `.ost` files, and export `.pst` ones.
- **Works offline:** every folder is kept on disk and synced in the background. Changes you make offline go to the server when you reconnect.
- **Reading and writing:** conversations, formatted HTML, picture thumbnails, rich-text replies, signatures, drafts, an Outbox, **Print** and **Save as PDF**.
- **Organising:** archive, flag, pin, snooze, categories, Focused and Other, rules, and Undo.
- **Search:** works offline, with `from:`, `subject:`, `has:attachment`, `is:unread` and more, plus optional offline Multilingual E5 Small semantic and hybrid search in the desktop app and over MCP.
- **Calendar and people:** day, week and month views, meeting invitations, tasks, a To-Do Bar beside the mail, an address book, and CalDAV/CardDAV, with a mail account or on their own, from any such server (Nextcloud, Baïkal, SOGo, Radicale and others).
- **Private and secure:** Mail connections use TLS. Optional AES-256-GCM local storage encryption protects mail, calendar, contacts, tasks, notes, drafts, Outbox, and search indexes on disk. Model downloads and release checks contact GitHub. Passwords and storage keys stay in the system keychain. Remote pictures load only when you ask. S/MIME and OpenPGP sign and encrypt, and the message you're writing says whether everyone in it can receive it encrypted.
- **Everywhere:** Windows, macOS, Linux and the browser (JMAP accounts only), in 19 interface languages.
- **Scriptable & AI-ready:** every action is a command with an id. The ribbon, shortcuts, the CLI (`storage`, `run`, `mcp`), `--cmd`, and the 60-tool MCP server all use the same engine.

## Uninstall

Quit MailCraft and remove the application at the path in the table. Remove the adjacent `.mailcraft-channel` and `.mailcraft-previous` if present, plus the Windows Start menu shortcut or Linux `mailcraft-fork.desktop` launcher. Mail and settings are separate. See the [release guide](docs/fork-releases.md) for model locations.

## Build and run

```bash
cargo run --release -p mailcraft --features semantic -- --sample   # local sample mailbox; drop --sample to add an account
cargo run -p mailcraft-cli --features semantic -- mcp              # MCP server with offline semantic search
cargo run -p mailcraft-cli -- storage status                       # inspect / encrypt / rekey / decrypt local storage
cargo run -p mailcraft-cli -- commands                             # CLI: add, sync, list, read, search, send, storage, run, mcp
cd apps/mailcraft-web && trunk serve                               # browser: http://127.0.0.1:8774/?sample
```

- English spelling uses the SCOWL dictionaries from [storytold/craft-i18n](https://github.com/storytold/craft-i18n),
  an optional build input as in the other Craft apps. To build with them, check it out at the
  commit in `craft-i18n.rev` and point `CRAFT_I18N_DIR` at it (an absolute path):
  `git clone https://github.com/storytold/craft-i18n ../craft-i18n`,
  `git -C ../craft-i18n checkout "$(cat craft-i18n.rev)"`, then
  `CRAFT_I18N_DIR="$PWD/../craft-i18n" cargo run -p mailcraft -- --sample`. Without it MailCraft
  builds and English uses a smaller built-in word list.
- The CLI reads your password from `MAILCRAFT_PASSWORD`, or asks for it. It never stores it.
- MailCraft keeps its data in `%APPDATA%\MailCraft` (Windows), `~/Library/Application Support/MailCraft` (macOS) or `~/.local/share/mailcraft` (Linux). To use another folder, pass `--data DIR` or set `MAILCRAFT_DATA`.
- To back MailCraft up, copy two folders: that one (the account list and settings) and **MailCraft Files** in Documents, where each account's mail, contacts and calendar are in a `.mailcraft` file of its own. **File › Options › Data files** shows both, with **Open folder** for each; a portable copy has everything in `MailCraftData`. Copy them with MailCraft closed (**File › Exit**: closing the window can leave it running), or with a backup program that copies from a snapshot of the disk, as Time Machine does: a copy taken while MailCraft writes may not open. To bring a backup back, put both folders where they were, on that computer or another, before MailCraft starts; passwords aren't in them, so it asks for each again. **File › Open & Export › Export to Outlook data file** also saves an account as a `.pst` other mail programs open. MailCraft doesn't back itself up on a schedule.
- An attachment opened in another app, a message printed through a PDF viewer, and a video attachment written out for its picture are handed over as files in a temporary folder of your own, and so is a file Word, Excel or another Windows program sends with MailCraft (`mailcraft-open`, `mailcraft-print`, `mailcraft-thumbs`, `mailcraft-frames` and `mailcraft-send` in your temporary folder on Windows and macOS; `mailcraft` in `$XDG_RUNTIME_DIR` or `~/.cache` on Linux). MailCraft clears them when it closes, but for those handed over in the last two minutes, which their app may not have opened yet, and on Windows a file an app still has open; what's left goes at a later close, or at a start once it's a day old. A portable copy, or one keeping an account online only, leaves nothing there.
- To put the web build on your own site, see [hosting the web build](packaging/web/README.md).

## Documentation

- [Setting up your email account](https://mailcraft.dev/setup)
- [Switching from Outlook](https://mailcraft.dev/switch-from-outlook)
- [Keyboard shortcuts of your own](docs/keyboard.md)
- [Opening a `.pst` file without Outlook](https://mailcraft.dev/open-pst-without-outlook)
- [Running MailCraft from a USB stick](https://mailcraft.dev/portable)
- [What each version added](CHANGELOG.md)
- [What comes next](ROADMAP.md)
- [What's still missing](docs/gaps.md)
- [How MailCraft is built](docs/architecture.md)
- [How the interface looks](docs/interface.md)
- [How sync works](docs/sync.md)
- [How fork releases update](docs/fork-releases.md)
- [Microsoft and Google sign-in](docs/oauth.md)
- [AI assistants: MailCraft's MCP server](docs/mcp.md)
- [MailCraft in an organisation: its profile](docs/organisations.md)
- [Hosting the web build](packaging/web/README.md)

## Contribute

- Start with [how MailCraft is built](docs/architecture.md).
- Follow the project rules in [AGENTS.md](AGENTS.md): no crashes, no Microsoft assets, clean room.
- Run `cargo xtask ci` before every commit.
- To fuzz the parsers, see [fuzzing](fuzz/README.md).
- The installer scripts live in [`packaging/`](packaging). The [fork release workflow](.github/workflows/fork-release.yml) publishes versioned builds.

## Upstream sponsors

Thanks to [**gipSoft d.o.o.**](https://iplus-framework.com/) for supporting MailCraft's development.

## License and credits

MailCraft is dual-licensed under MIT OR Apache-2.0.

It is built on [`mail-parser`](https://github.com/stalwartlabs/mail-parser), [`mail-builder`](https://github.com/stalwartlabs/mail-builder), [`imap-proto`](https://github.com/djc/tokio-imap), [`rustls`](https://github.com/rustls/rustls), [`html2text`](https://github.com/jugglerchris/rust-html2text), [`hayro`](https://github.com/LaurenzV/hayro) and [`egui`](https://github.com/emilk/egui). `.pst` files go through MailCraft's own crate, written from Microsoft's published specification; the layout of Outlook 2013's offline `.ost` files, which it leaves out, from those files' own bytes, checked against libyal's notes on the format and java-libpst.

Microsoft Outlook is a trademark of Microsoft. MailCraft is not affiliated with Microsoft and uses none of its code, icons or assets.
