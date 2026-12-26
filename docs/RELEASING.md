# Releasing

How a new version is built and published (stories [Q-01](USER_STORIES.md#q-01--p3-installer) and [Q-04](USER_STORIES.md#q-04--p2-releases-from-a-tag)). GitHub does the work in [release.yml](../.github/workflows/release.yml) when a version tag is pushed. How the app offers that version is in [UPDATES.md](UPDATES.md).

## Make a release

1. On a branch, set `version` under `[workspace.package]` in `Cargo.toml`, for example `0.2.0`. Run `cargo check`, so that `Cargo.lock` follows, then `check.ps1`. Commit both files and merge to `main`.
2. Recommended: **rehearse**. This does everything except publishing. The files are under "Artifacts" on the page of the run.

   ```powershell
   gh workflow run release.yml --ref main
   ```

3. Tag that commit and push the tag. **This publishes the release:**

   ```powershell
   git fetch origin
   git tag v0.2.0 origin/main
   git push origin v0.2.0
   ```

4. Look at the release on GitHub and improve its notes, which are made from the merged pull requests. The app shows them.

Nothing is published if a step fails. If the tag is wrong or a check failed, delete the tag (`git push origin --delete v0.2.0`, `git tag -d v0.2.0`), correct the problem and tag again. **Never move or reuse the tag of a published release:** raise the version instead.

A version such as `0.2.0-rc.1` becomes a pre-release, which is never offered as the latest version.

## What the workflow does

| Job | Work | May write to GitHub |
|---|---|---|
| `version` | Refuses a tag that isn't `v` and the version in `Cargo.toml` | No |
| `check` | `check.ps1`: format, lint and all tests that need no scanner | No |
| `package` | [package.ps1](../packaging/package.ps1): collects the licences, builds with `--locked`, packs the zip and the installer. Then it installs, repeats that and uninstalls, to try the installer | No |
| `sign` | Signs `SHA256SUMS.txt`, see [Signing](#signing). In a rehearsal the signature names the branch, so the app never accepts it | No, and it runs no code from the project or its libraries |
| `publish` | Checks the files again and creates the release. Only for a tag, and only if all others passed | Yes, and it runs no code from the project or its libraries |

- Actions are pinned to a commit, because a tag of somebody else can be moved.
- GitHub's Windows is a server version without Media Foundation, which our programs load at the start. `check` installs it first, otherwise no test of `device`, `cli` or `app` could start.

## What is in a release

| File | Contents |
|---|---|
| `scanner-app-<version>-windows-x64-portable.zip` | `scanner-app.exe`, a short `README.txt`, the licences, and an empty folder `scans` |
| `scanner-app-<version>-windows-x64-setup.exe` | The same program and licences as an [installer](#the-installer) |
| `SHA256SUMS.txt` | The SHA-256 of the zip and the installer |
| `SHA256SUMS.txt.minisig` | Its signature |

**The app needs exactly these names** (except the installer's) to update itself (`crates/update/src/release.rs`). Don't change them.

- **Nothing private:** `package.ps1` copies only the files that it names. It builds from what is in Git, which holds no `research/`, recordings, calibration, serial number, logs or DLLs.
- **Nothing else to install:** the C runtime is in the program. All other DLLs belong to Windows 11. The "N" editions need Microsoft's Media Feature Pack.
- **Why the empty `scans` in the zip:** the app looks for that folder beside itself and above, and saves everything next to it. With it, the work stays in the unpacked folder.
- **Licences:** `THIRD-PARTY-LICENSES.txt` has every library with its text, made by `cargo-about`. Only the licences in [about.toml](../packaging/about.toml) are accepted; any other stops the release. The folder `licences` has the notices of SolidCraft's kit, `solidcore`, `egui`, `winit` and the typefaces.
- **No Windows certificate:** Windows shows a warning at the first start.

## The installer

[installer.iss](../packaging/installer.iss), made with [Inno Setup](https://jrsoftware.org/isinfo.php), which GitHub's Windows already has.

- **For one user, without administrator rights,** in `%LOCALAPPDATA%\Programs\Scanner`. The app can write there, so its own updates work as with the zip.
- **It asks for the work folder** and writes it to `work-folder.txt` beside the program, where the app reads it. It suggests `Documents\Scanner`, or `Scanner` in the user's folder if OneDrive holds the documents. `/WORKFOLDER="..."` sets it for a silent installation.
- **Uninstalling keeps the work folder.** Installing again keeps the choice.
- **It never closes a running app,** which could be scanning. It asks the user to close it.
- After an update in the app, Windows' list of apps still shows the version that was installed.

## Signing

Without a key, whoever takes over the GitHub account could offer a changed program, and the app would install it. With a key, the app refuses everything that is not signed with it.

**The key was made on 2026-12-24**, and its public half is in `crates/update/src/key.rs`. The secret half belongs to the owner. This is how to make another one, on the owner's PC, with [minisign](https://jedisct1.github.io/minisign/). Never put the secret key in Git or in a chat.

1. Make the key. `-E` is needed: without it, version 2 of the program makes a new kind of key that the `minisign` on GitHub's Ubuntu 24.04 can't use. `-W` leaves out the password, because GitHub can't type one:

   ```powershell
   minisign -G -E -W -p minisign.pub -s minisign.key
   ```

2. Give the secret one to GitHub, then keep `minisign.key` in a safe place offline:

   ```powershell
   Get-Content -Raw minisign.key | gh secret set UPDATE_SIGNING_KEY --repo ucero0/scanner-app
   ```

3. Put the second line of `minisign.pub`, which begins with `RW`, into `crates/update/src/key.rs` as `Some("RW...")`, and release that version.

- From then on, a release without the secret fails in the job `sign`, and so does one whose secret doesn't fit the public key.
- **If the key is lost,** installed copies can't update any more. They must be replaced once by hand with a version that has a new key.
- The job `sign` has not run on GitHub yet (2026-12-24). Rehearse before the next release.

## Try the packaging on this PC

It writes to `target/release-files` and publishes nothing. `cargo-about` and Inno Setup are needed once.

```powershell
cargo install --locked cargo-about@0.9.3 --features cli
```

```powershell
winget install JRSoftware.InnoSetup
```

```powershell
pwsh -NoProfile -File packaging/package.ps1
```

Don't publish a file built here: it contains folder names of this PC.
