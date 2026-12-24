# scanner-app

A 3D scanning app in Rust. It talks directly to the scanner over USB, without the maker's software. The Revopoint MetroY Ultra is supported, and others can be added. Turntable scanning comes first, then handheld.

**Status:** milestone M1 reached: the app finds the scanner and reads its calibration. Next is M2, recording video frames.

| Document | Contents |
|---|---|
| [docs/USER_STORIES.md](docs/USER_STORIES.md) | What we're building, in what order, and what is done |
| [docs/devices/METROY_ULTRA.md](docs/devices/METROY_ULTRA.md) | Everything about the MetroY Ultra: connections, commands, scan modes, data, calibration and measured results |
| [docs/devices/TURNTABLE.md](docs/devices/TURNTABLE.md) | The turntable's commands and answers |
| [docs/ADDING_A_SCANNER.md](docs/ADDING_A_SCANNER.md) | How to support another scanner |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Layers, ports and commands, and where new code goes |
| [docs/TECH_STACK.md](docs/TECH_STACK.md) | Technologies, project layout and technical rules |
| [docs/RELEASING.md](docs/RELEASING.md) | How a release is built and published |
| [docs/UPDATES.md](docs/UPDATES.md) | Proposal for updates in the app |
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
