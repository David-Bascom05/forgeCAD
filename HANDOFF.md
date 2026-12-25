# Handoff: PROBING (spindle probes, tool setters, homing)

## What was done
- `kernel/forge-probe` + `interface/forge-probe-builder`: probe and tool-setter device records (11 cited real products, Renishaw/Tormach/Blum/Marposs; unknown values cited as UNKNOWN), Kind `work_probe`/`tool_setter`. **Merged in main** (via probing/devices @026f0b03).
- forge-machine: probe slot/setter/`[[machine.homing]]` records, skip moves (G38.x/G31: whole segment swept, probed axes unknown after, `skip.end` always reported), Haas Renishaw Inspection Plus macros (P9832/P9833/P9810/P9811, citing H-2000-6222, haas dialect only), `Cut::Probe` trigger in removal, homing.rs.
- forge-post: `Rec::Probe/ProbeOn/ProbeProtected/ProbeSurface`; linuxcnc/grbl `G38.2`, haas macros; O9833 rules.
- forge-cam: `PMove::Probe`, `Phase::Probe/Touch`, `ToolUse.probe`, certify rule `probe_clear` (hypothesis H.probe in verify/forge-cam/RESUME.md).
- forge-cam-lang: `probe`, `probe_wcs`, `inspect` built-ins (COVERAGE rows added), posting + read-back, `machine_run` with probe tools; docs/cam.md "Probing".

## Branches (all pushed, no PRs of mine open)
| branch | head | state |
|---|---|---|
| probing/devices | 026f0b03 | merged in main |
| probing/l6 | 4f365e8c | machine+post; reviewed by CAM-MACHINE; folded into cam/train5-machine |
| probing/t5-e2e | e7d09c10 | end-to-end + Haas cam-lang posting; contained in cam/train5-machine (efe0e1ee) |
| probing/lang | a8881b92 | cam-lang ops on cam/parity; reviewed by CAM-CORE; with TRAIN-CONDUCTOR |
| probing/lang-4b | 8f8e8d53 | same on merge-train/4b; base of CAM-UI's cam/ui-probing (2c494017) |
| probing/machine, probing/post | c397de69, 1abae395 | superseded by probing/l6 |

Train 5 (cam/train5-machine) is **not yet in main**; TRAIN-CONDUCTOR owns landing it.

## Where I stopped / next steps
1. After train 5 lands: tool length/diameter measurement on the setter and broken-tool check ops (need the machine record's setter in the same base as cam-lang).
2. `probe()` reading forge-probe device records (devices are in main; needs cam-lang base with them).
3. Work-offset write for LinuxCNC/Grbl (`sets_wcs` is false there; only Haas surface probe sets it).
4. Tell MACHINE-BUILDER, CAM-HAAS, CAM-SIM the train-5 sha when it lands.

## Traps
- Post cycles only where the control's syntax is openly published and cited; otherwise refuse. No manual mirrors.
- After P9833 the next motion must be G28; no tool change while probe is on.
- Homing: only maker-published sequences; else generic, reported as not checked.
- Kernel gate: tools/speed/gate.sh (gate binaries do not link machine/post/probe/cam); bits.txt unchanged.
- Never merge coord/handoff's COORDINATOR.md into main.

## Commands
```
cargo test -p forge-probe -p forge-probe-builder -p forge-machine -p forge-post -p forge-cam-lang
cargo test -p forge-cam-lang --test probing --test probing_machine --target wasm32-wasip1
cargo clippy -p forge-machine -p forge-post -p forge-cam-lang -- -D warnings
```
