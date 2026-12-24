# Updates in the app

**A proposal of 2026-12-24, not agreed and not built** (story [Q-05](USER_STORIES.md#q-05--p2-updates-in-the-app)). Releases themselves are in [RELEASING.md](RELEASING.md).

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

## What we would do

The same look and steps, for the portable zip only:

1. **Check** at the start and once a day. The request says nothing about the user, the scanner or the version. A program built by hand, as during development, never checks.
2. **Offer** with the same button, which the copied interface kit already has. Its card has the notes, **Update now**, **Skip this version** and **Remind me later**. "Check for updates" is in the menu, and the setting is in `logs/window.toml`.
3. **Download** beside the program, only after a click. It can be cancelled, and has a size limit.
4. **Verify** size, SHA-256 and signature, see below. Otherwise the file is deleted and nothing changes.
5. **Replace** after another click, **Restart and update**: close as usual, including the question about an unsaved scan, swap `scanner-app.exe` and the licences, start the new one. If a step fails, the old program is put back.

Only the program and its licences are replaced. `scans/`, `recordings/`, `projects/` and `logs/` are never touched. If the folder can't be written, such as in `Program Files`, the card says so and links to the release.

### Never during a scan

- Nothing is downloaded or installed by itself.
- `update.download` and `update.install` are refused unless the scanner's camera is closed, no scan is running, paused or being calculated, and the table stands still. A download also uses the disk and the processor, which a scan needs.
- A scan that starts during a download **cancels the download**. Safety of the scan never waits for the update.
- Installing starts only after the session is closed, which already turns the laser off and stops the table.
- The new program starts as always: no laser, no movement.

### Verification

| Check | Protects against |
|---|---|
| HTTPS and the SHA-256 from `SHA256SUMS.txt` | Damaged or incomplete downloads |
| Signature of `SHA256SUMS.txt`, with the public key in the app (**recommended**) | A stolen GitHub account: whoever can replace the zip can also replace the SHA-256 beside it, but has no key |

This program controls a laser and a motor, so the signature is worth it from the first version that updates itself. You make the key once and keep a copy of it offline. The workflow gets it as a GitHub secret, in a job of its own. The signature names the version, so an old release can't be offered as a new one.

### Where the code goes

| Part | Crate |
|---|---|
| Reading the release, comparing versions, SHA-256, signature, swapping files, and the port `Web` | New crate `update`, L1, tested without a network |
| `Web` over HTTPS | New adapter `update-web`, L1, chosen in `main.rs` of `app` |
| Commands `update.check`, `update.download`, `update.install`, and when they are refused | `engine` |
| Button, card, setting | `app` |

New libraries, by their newest version on 2026-12-24: `ureq` 3.6.0 (HTTPS), `sha2` 0.11.3, `minisign-verify` 0.3.2, `zip` 9.10.1. `semver` 1.0.28 and `serde_json` are already used. All but `serde_json` are in SolidCraft's updater too.

## The repository must be public

It was private on 2026-12-24. GitHub answers "not found" to anybody without a login for a private repository, so the app could not see its releases. **A token in the app is no way out:** anybody with the program could take it out and read the repository.

| Choice | Result |
|---|---|
| **Make this repository public** | Simplest, and SolidCraft's way. The whole history becomes visible, also later mistakes |
| A second, public repository only for releases | The code stays private. The workflow then needs a secret that may write there |
| Stay private | No updates in the app; download by hand with a GitHub login |

## Work folder of an installed copy

For the portable zip, the work stays beside the program. An installer (Q-01) can't do that in `Program Files`. It should install for one user in `%LOCALAPPDATA%\Programs`, and save in `Documents\Scanner`. That needs a change in `library.rs`: a chosen folder first, and today's search only for development. It also removes a weakness of that search: it begins at the folder from which the program was started, so a different `scans` folder there would be used.
