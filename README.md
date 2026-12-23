# scanner-app

A 3D scanning app in Rust for the Revopoint MetroY Ultra. It talks directly to the scanner over USB, without Revopoint's software libraries. Turntable scanning comes first, then handheld.

**Status:** milestone M1 reached: the app finds the scanner and reads its calibration. Next is M2, recording video frames.

| Document | Contents |
|---|---|
| [docs/USER_STORIES.md](docs/USER_STORIES.md) | What we're building, in what order, and what is done |
| [docs/SCAN_MODES.md](docs/SCAN_MODES.md) | How each scan mode works: commands, order and data |
| [docs/TECH_STACK.md](docs/TECH_STACK.md) | Technologies, project layout and technical rules |
| [docs/ALGORITHMS.md](docs/ALGORITHMS.md) | Optics, tracking and surface methods we write ourselves |
| `research/` | Notes and evidence about the scanner and its SDK. On this PC only, not in Git |
| [AGENTS.md](AGENTS.md) | Instructions for AI agents, including scanner safety |

## Try it

```powershell
cargo run -p cli -- info
cargo run -p cli -- calibration
```

Both only read. Close Revo Scan first.

This is an independent project, not affiliated with Revopoint.
