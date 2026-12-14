# Publishing and installing this fork

[matvelloso/mailcraft releases](https://github.com/matvelloso/mailcraft/releases) are independent of upstream. End users only need a public release and the command in its notes. The examples below are for maintainers. No application release is created by building locally.

## First release setup

1. Enable Actions on the fork. Protect the `v*` and `model-*` tag namespaces, limit release permissions to trusted maintainers, and enable [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) **before** publishing. GitHub repository settings are separate from the workflow. The workflow uploads assets to drafts first. Never replace an already published version.
2. *(Recommended for signed releases)* Generate an independent Minisign key on a trusted machine (`minisign -G -W -p mailcraft.pub -s mailcraft.key`). Keep an offline backup. Put the unencrypted private key in the Actions secret `MAILCRAFT_UPDATE_KEY` and the second line of the public file in the Actions variable `MAILCRAFT_UPDATE_PUBLIC_KEY`. Never commit the private file. When configured, the workflow signs `SHA256SUMS.txt` and compiles the public key into the client so auto-updates strictly enforce Minisign signatures. When omitted, releases still publish `SHA256SUMS.txt` and auto-updates verify against GitHub's HTTPS asset digests / `SHA256SUMS.txt`.
3. *(Optional)* Configure the platform code-signing credentials below for Developer ID notarized macOS bundles and Authenticode-signed Windows binaries. When omitted, the workflow builds ad-hoc signed macOS bundles and unsigned Windows zips so releases can still be published and tested.

| Actions secrets | Purpose |
| --- | --- |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | Base64 Developer ID Application certificate export (.p12) and password |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | Apple ID, app-specific password, developer team for notarization |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | Base64 code-signing PFX accepted by SignTool and its password |
| `MAILCRAFT_UPDATE_KEY` | Minisign secret file contents, including the comment |

The workflow uses a GitHub-provided token to publish. User installations and model downloads never require that token. The build accepts repository variables `MAILCRAFT_MICROSOFT_CLIENT_ID` and `MAILCRAFT_GOOGLE_CLIENT_ID` for the fork’s own [OAuth registration](oauth.md).

## Publish a tag

From a reviewed commit containing the workflow, push a new tag, for example:

```sh
git tag v0.47.0-preview.1
git push origin v0.47.0-preview.1
```

Use `v0.47.0` for the corresponding stable release (or run [Fork desktop release](../.github/workflows/fork-release.yml) manually via **Actions › Run workflow** with a `tag` input). The workflow sets the workspace version from the tag and builds both `mailcraft` and `mailcraft-cli` (with `--features semantic`) into a universal macOS zip, Windows x64 and ARM64 zips, and Linux x64 and ARM64 tarballs. Linux targets the Ubuntu 22.04 glibc baseline and needs a desktop with the usual graphics libraries. Before announcing a release, test the published commands on each target with a fresh user and a sample mailbox.

End users can install the latest release with one command using [`packaging/fork/install-latest.sh`](../packaging/fork/install-latest.sh) (macOS and Linux) or [`packaging/fork/install-latest.ps1`](../packaging/fork/install-latest.ps1) (Windows), which query `matvelloso/mailcraft`'s GitHub Releases API, verify the downloaded archive against `SHA256SUMS.txt`, symlink `mailcraft-cli`, and enable automatic updates (`stable` or `preview` channel). The workflow also renders immutable per-release `install.sh` / `install.ps1` scripts and embeds their SHA-256 hashes in the release notes for exact-version pinned installs. When `MAILCRAFT_UPDATE_KEY` is configured, `SHA256SUMS.txt` is signed with Minisign (`SHA256SUMS.txt.minisig`, trusted comment `MailCraft <tag>`).

## Updates and rollback

- `install-latest.sh` and `install-latest.ps1` default to `stable` (or `preview` when the newest release is a preview) so built-in automatic updates from `matvelloso/mailcraft` work out of the box. The exact-release command in release notes writes `pinned` (automatic updates off).
- Built-in auto-updates check `https://api.github.com/repos/matvelloso/mailcraft/releases`, match the platform archive, verify SHA-256 (and strictly require a tag-bound Minisign signature whenever `MAILCRAFT_UPDATE_PUBLIC_KEY` was compiled into the binary), stage the download resumably, and swap atomically on restart or close. Users can also trigger updates via **File › About › Check for updates**, configure **File › Options › General › Update MailCraft by itself**, or set `MAILCRAFT_NO_AUTO_UPDATE=1`.
- To switch channels or versions, quit the app and re-run the installer with `stable`, `preview`, `pinned`, or a specific tag. To go back one installation, run with `rollback` to restore `.mailcraft-previous` and pin it. Settings and mail are neither replaced nor rolled back. Make backups before downgrading.
- The installer stages on the destination filesystem, checks the archive and keeps one previous installation beside the app. Replacement uses two directory renames with recovery if the second fails. A power loss between renames can require manual recovery. After an interrupted install, quit the app, check for an active installer, preserve the staging and backup directories, and remove a stale Unix `.mailcraft-installing` lock directory before retrying. Never point the installer at an unrelated application.
- PowerShell uses built-in archive, hash and shortcut support. Unix uses `sh`, `curl`, `sha256sum` or `shasum`, standard utilities and either macOS `ditto` and `codesign` or Linux `tar`. No admin privileges are requested.

## Model distribution

The benchmark checks the signed [manifest](../tools/semantic-bench/encoder/manifest.json), sizes, hashes and numerical parity before publication. The first release using a revision creates a separate public prerelease named `model-<revision>`. Later releases verify the existing files. The [upstream model](https://huggingface.co/intfloat/multilingual-e5-small) is MIT licensed. The app asks before downloading. Partial transfers can resume. Downloads are checked against the signed manifest embedded in the application, never an untrusted sidecar.

| System | Shared model directory |
| --- | --- |
| macOS | `~/Library/Application Support/MailCraft/models/<revision>` |
| Windows | `%LOCALAPPDATA%\MailCraft\models\<revision>` |
| Linux | `~/.local/share/MailCraft/models/<revision>` |

To remove model files, quit MailCraft and delete only the revision directory. An explicit `MAILCRAFT_SEMANTIC_MODEL` takes precedence. An offline bundle can also be installed beside the executable in `semantic-model` where the application bundle permits it.

## Local verification

Run `bash packaging/fork/test.sh` for synthetic Unix installs, rollback and tamper rejection. The workflow also runs platform smoke tests on each real archive. The ignored semantic integration tests require the verified local benchmark bundle.

```sh
cargo test --locked -p mailcraft-net --lib updates
cargo test --locked -p mailcraft-engine --lib update_checks_tell
cargo test --locked -p mailcraft-ui-egui --lib semantic::tests
cargo test --locked -p mailcraft --features semantic --bin mailcraft -- desktop::semantic self_update --include-ignored
```
