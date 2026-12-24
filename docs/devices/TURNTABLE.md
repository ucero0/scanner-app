# Dual-axis turntable

Revopoint's dual-axis turntable, over Bluetooth. It is separate from the scanners. How the two work together is described with each scanner, for example in [METROY_ULTRA.md](METROY_ULTRA.md#6-with-the-turntable). The full protocol is in [revoturntable](https://github.com/ucero0/revoturntable), `spec/protocol.yaml`. Code: [command.rs](../../crates/turntable/src/command.rs).

## Commands

| Command | Allowed values | What it does |
|---|---|---|
| `+QR,VERSION;` | | Ask for the version |
| `+QT,CHANGEANGLE;` | | Ask for the turn angle |
| `+QR,TILTVALUE;` | | Ask for the tilt |
| `+CT,TURNSPEED=<s>;` | 17.4 to 9,999 | Seconds for one full turn, so smaller is faster |
| `+CT,TURNANGLE=<deg>;` | -360 to 360 | Turn by this angle from here |
| `+CT,STOP;` | | Stop turning |
| `+CR,TILTSPEED=<s>;` | 40 to 90 | Tilt speed, smaller is faster |
| `+CR,TILTVALUE=<deg>;` | -30 to 30 | Tilt to this angle |
| `+CR,TOZERO;` | | Go to level |
| `+CR,STOP;` | | Stop tilting |

We never use its continuous turning, because it would go on without a connection.

## Answers

| Answer | Meaning |
|---|---|
| `+OK;` | Accepted, and the movement has started |
| `+DATA=<value>;` | The answer to a question |
| `+OK,TURNANGLE=<deg>` | The turn has ended at this angle |
| `+OK,TOZERO;` | The table is level |
| `+FAIL,ERR=<number>;` | Refused. 001 unknown command, 003 tilt, 004 turn speed or 007 tilt speed out of range |

Angles count from where the table was when switched on. During a turn the reported angle is wrong, so we only use it when the table stands still. The end of a tilt to an angle is not reported, so the app asks for the tilt until it stays the same.

## Safety

It moves real objects. Ask before moving it, and send only the commands above. Never use its second Bluetooth service, which is probably for firmware.
