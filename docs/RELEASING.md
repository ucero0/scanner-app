# Releasing

How a new version is built and published (story [Q-04](USER_STORIES.md#q-04--p2-releases-from-a-tag)). GitHub does the work in [release.yml](../.github/workflows/release.yml) when a version tag is pushed. How the app will offer that version is in [UPDATES.md](UPDATES.md).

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

4. Look at the release on GitHub and improve its notes, which are made from the merged pull requests. The app will show them.

Nothing is published if a step fails. If the tag is wrong or a check failed, delete the tag (`git push origin --delete v0.2.0`, `git tag -d v0.2.0`), correct the problem and tag again. **Never move or reuse the tag of a published release:** raise the version instead.

A version such as `0.2.0-rc.1` becomes a pre-release, which is never offered as the latest version.

## What the workflow does

| Job | Work | May write to GitHub |
|---|---|---|
| `version` | Refuses a tag that isn't `v` and the version in `Cargo.toml` | No |
| `check` | `check.ps1`: format, lint and all tests that need no scanner | No |
| `package` | [package.ps1](../packaging/package.ps1): collects the licences, builds with `--locked`, packs | No |
| `publish` | Checks the files again and creates the release. Only for a tag, and only if all others passed | Yes, and it runs no code from the project or its libraries |

- Actions are pinned to a commit, because a tag of somebody else can be moved.
- GitHub's Windows is a server version without Media Foundation, which our programs load at the start. `check` installs it first, otherwise no test of `device`, `cli` or `app` could start.

## What is in a release

| File | Contents |
|---|---|
| `scanner-app-<version>-windows-x64-portable.zip` | `scanner-app.exe`, a short `README.txt`, the licences, and an empty folder `scans` |
| `SHA256SUMS.txt` | The SHA-256 of the zip, as in SolidCraft's releases |

- **Nothing private:** `package.ps1` copies only the files that it names. It builds from what is in Git, which holds no `research/`, recordings, calibration, serial number, logs or DLLs.
- **Nothing else to install:** the C runtime is in the program. All other DLLs belong to Windows 11. The "N" editions need Microsoft's Media Feature Pack.
- **Why the empty `scans`:** the app looks for that folder beside itself and above, and saves everything next to it. With it, the work stays in the unpacked folder.
- **Licences:** `THIRD-PARTY-LICENSES.txt` has every library with its text, made by `cargo-about`. Only the licences in [about.toml](../packaging/about.toml) are accepted; any other stops the release. The folder `licences` has the notices of SolidCraft's kit, `solidcore`, `egui`, `winit` and the typefaces.
- **Not signed:** Windows shows a warning at the first start.

## Try the packaging on this PC

It writes to `target/release-files` and publishes nothing. `cargo-about` is needed once.

```powershell
cargo install --locked cargo-about@0.9.3 --features cli
```

```powershell
pwsh -NoProfile -File packaging/package.ps1
```

Don't publish a file built here: it contains folder names of this PC.
