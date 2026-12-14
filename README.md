# MailCraft · matvelloso fork

This is an independent fork of [ZIDAN44/mailcraft](https://github.com/ZIDAN44/mailcraft), created by **Zinadin Zidan and the MailCraft contributors**. They built the Rust mail engine, account sync, offline storage, calendar and desktop interface that make this fork possible. The [original project](https://mailcraft.dev) maintains its own downloads, roadmap and support channels.

This fork focuses on an Outlook-style desktop layout, private multilingual search and a simpler way to install a specific build on Windows, macOS or Linux.

[Try the sample inbox](#try-the-sample-inbox) · [Install a release](#install-a-release) · [How semantic search works](docs/semantic-search.md) · [Release guide](docs/fork-releases.md)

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
- Cached vectors are encrypted using a per-account key in the OS credential store. The sample inbox and machines without a usable credential store use memory only. **Clear semantic index** in the scope menu clears cached vectors for that account. The shared model remains installed.

### Install a release

**The first fork release is pending.** Until it is published, use the [source instructions](#try-the-sample-inbox). Upstream downloads do not include these changes.

1. Open [fork releases](https://github.com/matvelloso/mailcraft/releases) and choose an application version, or open the [latest stable release](https://github.com/matvelloso/mailcraft/releases/latest).
2. Quit MailCraft. Copy the single command for your platform from the release notes into Terminal on macOS or Linux, or PowerShell on Windows.
3. The command verifies the installer against its release-specific SHA-256. The installer detects your platform, verifies the archive, installs it for your user and starts MailCraft. No GitHub account, Git, Rust, package manager or administrator access is required. Linux needs standard shell utilities, curl, tar and SHA-256 support.

| Platform | CPUs | Installation location |
| --- | --- | --- |
| macOS | Apple silicon and Intel, universal app | `~/Applications/MailCraft.app` |
| Windows | x64 and ARM64 | `%LOCALAPPDATA%\Programs\MailCraft` |
| Linux | x86-64 and ARM64 | `~/.local/opt/mailcraft` |

The default command **pins that version**. To opt into signed updates, change its final `pinned` argument to `stable` on a stable release, or `preview` to follow previews and stable releases. Run the command with `rollback` to restore the previous app and pin it. Rollback does not restore older mailbox data. Back up your profile before testing an older build. This fork can use the same profile as upstream, so avoid running both against the same data.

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
- **Search:** works offline, with `from:`, `subject:`, `has:attachment`, `is:unread` and more.
- **Calendar and people:** day, week and month views, meeting invitations, tasks, a To-Do Bar beside the mail, an address book, and CalDAV/CardDAV, with a mail account or on their own, from any such server (Nextcloud, Baïkal, SOGo, Radicale and others).
- **Private and secure:** Mail connections use TLS. Model downloads and release checks contact GitHub. Passwords stay in the system keychain. Remote pictures load only when you ask. S/MIME and OpenPGP sign and encrypt, and the message you're writing says whether everyone in it can receive it encrypted.
- **Everywhere:** Windows, macOS, Linux and the browser (JMAP accounts only), in 19 interface languages.
- **Scriptable:** every action is a command with an id. The ribbon, shortcuts, the CLI and `--cmd` all run the same commands.

## Uninstall

Quit MailCraft and remove the application at the path in the table. Remove the adjacent `.mailcraft-channel` and `.mailcraft-previous` if present, plus the Windows Start menu shortcut or Linux `mailcraft-fork.desktop` launcher. Mail and settings are separate. See the [release guide](docs/fork-releases.md) for model locations.

## Build and run

```bash
cargo run --release -p mailcraft -- --sample   # local sample mailbox; drop --sample to add an account
cargo run -p mailcraft-cli -- commands         # CLI: add, sync, list, read, search, send, run
cd apps/mailcraft-web && trunk serve           # browser: http://127.0.0.1:8774/?sample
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
