# Agent guide

Instructions for any AI agent working on this project. Claude Code loads this file through [CLAUDE.md](CLAUDE.md).

## The project

We are building our own 3D scanning app in **Rust** for the **Revopoint MetroY Ultra** (USB `2207:110C`). It talks **directly to the scanner over USB**, without Revopoint's `3DCamera.dll`. It will support turntable scanning first, then handheld.

**This is the single project folder:** app, plan and research. Milestone M1 is reached; see the user stories for what comes next.

The `research/` folder is **not in Git**, because it holds decompiled code and the scanner's serial number. Never commit it or force-add files from it. It has no history or backup, so be careful when editing it.

## Where to find things

| You need | Read |
|---|---|
| What to build, order, status, open questions | [docs/USER_STORIES.md](docs/USER_STORIES.md) |
| Libraries, versions, project layout, technical rules | [docs/TECH_STACK.md](docs/TECH_STACK.md) |
| Everything known about the SDK and scanner | [research/RevoScan_SDK_Reference.md](research/RevoScan_SDK_Reference.md) (long: use the sections below) |
| Extension setting IDs | [research/RevoScan_Extension_IDs.md](research/RevoScan_Extension_IDs.md) |
| Raw evidence: decompiled code, extracted tables | `research/re-work/` (over 7,000 files: search it, don't read it whole) |

Useful sections of the SDK reference:

| Topic | Section |
|---|---|
| USB/HID commands and registers | 17, and `research/re-work/dll-hid-commands.txt` |
| Image formats and calibration files | 14 |
| Laser scanning steps, from capture to mesh | 15 |
| Frame metadata and direction tag | 21.3, 21.4 |
| Laser processing and calibration needs | 21.5, 21.6 |
| Dangerous functions | 10, 17.3, 19.5 |

Where sections disagree, **16–21 (from code) win over 1–15** (from names and logs).

On this PC, Revo Scan's data is in `%LOCALAPPDATA%\Revopoint\RevoScan6\`: `logs\sdk.log` for real command sequences, `cameraparam\` and `calibration\` for calibration. **Treat it as read-only.**

## Scanner safety

The HID command channel runs commands with **full rights on the scanner**. A mistake can permanently damage it.

- **Never** send firmware, recovery, network, region-code or file-write commands.
- **Never** add a function that sends free-form shell text. Only approved registers with checked values (story D-03).
- The approved settings and limits are in `crates/device/src/settings.rs`. **Don't add a register or widen a limit without evidence and the user's OK.** Sending settings (D-04) is not built yet; reading approved files is fine.
- Send one register per command, about 150 ms apart. Always set `0x910` and `0x911` together.
- Ask the user before the first run of anything that changes a setting or turns on the laser.
- Close Revo Scan first: only one program can use the scanner.

## Working rules

- **Work by story.** Name the story ID, meet its checks, then update its status in `docs/USER_STORIES.md`. Mark it ✅ only when every check has passed.
- **Separate facts from guesses.** Almost nothing in the reference has been tested on hardware. When a test confirms or disproves something, correct the reference and say how it was tested.
- **Don't guess unknowns** such as direction values or the `metroExtra.bin` layout. Test them, or list them as open.
- **Keep versions as listed** in `docs/TECH_STACK.md`. In particular `wgpu` stays at 30, as `eframe` 0.38 requires it. Update the doc if a version changes.
- **Keep code origin clean.** No Revopoint DLLs or pasted decompiled code. No code from CloudClean, which has no licence; its protocol facts are fine.
- **Keep recordings out of OneDrive and Git**, apart from short test extracts. Raw video is about 20 GB per minute.
- **Protect private data.** Don't publish the scanner's serial number, calibration or logs.

## Commands

| Task | Command |
|---|---|
| All checks that need no scanner (run before finishing any story) | `pwsh -NoProfile -File check.ps1` |
| Read-only scanner tests | `cargo test -p device --test hardware -- --ignored --test-threads=1` |
| Find the scanner | `cargo run -p cli -- info` |
| Read the calibration | `cargo run -p cli -- calibration` |
