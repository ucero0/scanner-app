# Updates in the app

Agreed and built on 2026-12-24 (story [Q-05](USER_STORIES.md#q-05--p2-updates-in-the-app)). Version 0.1.0 can't update itself yet: the first version after it must be downloaded by hand. Releases themselves are in [RELEASING.md](RELEASING.md).

## How SolidCraft does it

Read in its source, commit `1ec9d702` (`crates/ui-egui/src/update.rs`, `update/install.rs`, `docs/book/src/guide/updates.md`).

| Step | SolidCraft |
|---|---|
| Check | At every start and once a day, in the background: `releases/latest` of GitHub, without any identifier. A failed check is silent and is repeated after an hour |
| Offer | A small button "Update to 0.71.0" in the title bar. Nothing pops up. A click opens a window with the release notes, **Update now**, **Download**, **Skip this version** and **Remind me later** (three days) |
| Settings | Check automatically (on), and **Check now**, also in the Help menu |
| Verify | The SHA-256 must match `SHA256SUMS.txt` of the same release. It is ready for a signature of that list, but has no key yet. A wrong download is deleted |
| Replace, portable zip | Renames the running program to `.old`, puts the new one in its place, and offers **Restart now**. The `.old` file is deleted at the next start |
| Replace, installer | Closes, runs the `.msi`, starts again |

## What we do

The same look and steps, for the portable zip only:

1. **Check** at the start and once a day. The request says nothing about the user, the scanner or the version. A failed check is silent and is repeated after an hour. A program built by hand, as during development, never checks: `package.ps1` sets `SCANNER_RELEASE` for the build.
2. **Offer** with the same button, which the copied interface kit already has. Its card has the notes, **Update now**, **Skip this version** and **Remind me later**. **Check for Updates** and the setting are in the Preferences. The setting is kept in `logs/window.toml`, and a skipped version in `logs/update.toml`.
3. **Download** into the folder `.scanner-update` beside the program, only after a click. It can be cancelled, and has a size limit.
4. **Verify** size, SHA-256 and signature, see below. Otherwise the file is deleted and nothing changes.
5. **Replace** after another click, **Restart and update**: close as usual, including the question about an unsaved scan, swap `scanner-app.exe` and the licences, start the new one. If a step fails, the old program is put back and tells why. The next start deletes `.old` and the download, unless Windows still holds them; then the one after it does.

Only the program and its licences are replaced. `scans/`, `recordings/`, `projects/` and `logs/` are never touched. If the folder can't be written, such as in `Program Files`, the card says so and links to the release.

### Never during a scan

- Nothing is downloaded or installed by itself.
- `update.check`, `update.download` and `update.install` are refused while the scanner is chosen (its camera can be open), while a scan is running, paused or being calculated, while the table moves and while the part is being changed. A download also uses the disk and the processor, which a scan needs. After a scan, open a saved one or start the app again.
- A scan that starts during a download **cancels the download**. Safety of the scan never waits for the update.
- Installing starts only after the session is closed, which already turns the laser off and stops the table. `main.rs` waits for that: the session holds the other end of the channel.
- The new program starts as always: no laser, no movement.

### Verification

| Check | Protects against |
|---|---|
| HTTPS and the SHA-256 from `SHA256SUMS.txt` | Damaged or incomplete downloads |
| Signature of `SHA256SUMS.txt`, with the public key in the app (**no key yet**) | A stolen GitHub account: whoever can replace the zip can also replace the SHA-256 beside it, but has no key |

This program controls a laser and a motor, so the signature is worth it. The app and the workflow are ready for it, but only the owner can make the key, see [Signing](RELEASING.md#signing). **Until then, only HTTPS and the SHA-256 protect an update.** The signature names the version, so an old release can't be offered as a new one.

### Where the code goes

| Part | Crate |
|---|---|
| Reading the release, comparing versions, SHA-256, signature, swapping files, and the port `Web` | `update`, tested without a network |
| `Web` over HTTPS | The adapter `update-web`, chosen in `main.rs` of `app` |
| The commands, and when they are refused | `engine` (`updater.rs`, `session.rs`) |
| Button, card, setting, and the work before and after the window | `app` (`update_card.rs`, `updating.rs`) |

The libraries are in [TECH_STACK.md](TECH_STACK.md). `ureq` uses the encryption, certificates and proxy of Windows, so no other TLS library is in the program.

## The repository is public

It was made public on 2026-12-24, so the app can read the releases without a login. If it ever becomes private again, GitHub answers "not found" and the updates stop. **Never put a token in the app to get around that:** anybody with the program could take it out. A second, public repository only for releases would be the way.

## Work folder of an installed copy

For the portable zip, the work stays beside the program. An installer (Q-01) can't do that in `Program Files`. It should install for one user in `%LOCALAPPDATA%\Programs`, and save in `Documents\Scanner`. That needs a change in `library.rs`: a chosen folder first, and today's search only for development. It also removes a weakness of that search: it begins at the folder from which the program was started, so a different `scans` folder there would be used.
