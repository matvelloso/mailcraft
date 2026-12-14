# Publishing and installing this fork

[matvelloso/mailcraft releases](https://github.com/matvelloso/mailcraft/releases) are independent of upstream. End users only need a public release and the command in its notes. The examples below are for maintainers. No application release is created by building locally.

## First release setup

1. Enable Actions on the fork. Protect the `v*` and `model-*` tag namespaces, limit release permissions to trusted maintainers, and enable [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) **before** publishing. GitHub repository settings are separate from the workflow. The workflow uploads assets to drafts first. Never replace an already published version.
2. Generate an independent Minisign key on a trusted machine (`minisign -G -W -p mailcraft.pub -s mailcraft.key`). Keep an offline backup. The unencrypted private key belongs only in the Actions secret `MAILCRAFT_UPDATE_KEY`. Set the Actions variable `MAILCRAFT_UPDATE_PUBLIC_KEY` to the second line of the public file. Never commit the private file. The workflow verifies the signature against the same public key compiled into the client.
3. Configure the signing credentials below. All five archives must build and pass their checks. Missing signing credentials stop publication, including previews.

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

Use `v0.47.0` for the corresponding stable release. [Fork desktop release](../.github/workflows/fork-release.yml) sets the workspace version from the tag. It builds one universal macOS zip, Windows x64 and ARM64 zips and Linux x64 and ARM64 tarballs. Linux targets the Ubuntu 22.04 glibc baseline and needs a desktop with the usual graphics libraries. Before announcing a release, test the published commands on each target with a fresh user and a sample mailbox.

The workflow renders both installers with the tag and SHA-256 of each archive, then writes one copyable command per shell into the release notes. Each command embeds the corresponding installer's SHA-256, so the command must come from the trusted release page. Do not substitute a mutable raw branch URL. The release includes `SHA256SUMS.txt`, its Minisign signature and the pinned model manifest. For independent verification, distribute the public key outside the repository and verify with `minisign -Vm SHA256SUMS.txt -p mailcraft.pub`. Check the trusted comment matches `MailCraft <tag>` and check the selected file against the signed digest.

## Updates and rollback

- The exact release command writes `pinned`. There is no automatic updater for a pin, an absent or invalid channel, a missing public key, or a copy moved outside its managed location.
- Replace the last argument with `stable` on a stable release to follow stable releases. Use `preview` to follow stable and preview releases. The built-in updater checks the fork's public feed and verifies tag-bound signatures before staging updates. User update preferences can restrict the selected channel further.
- To change versions or channels, quit the app and run the desired release command again. To go back one installation, use `rollback` as its final argument. This pins the restored copy. Settings and mail are neither replaced nor rolled back. Make backups before downgrading.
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
