# Electronics and PCB UI audit

Audit of the schematic, symbol library and PCB workspaces against `docs/ux/STANDARD.md`, made
from main 51b35d07 (the branch point of `claude/repo-review-mbdrlj-ux-pcb`).

Shots: `interface/forge-render/tests/electronics_audit.rs`, native on lavapipe, every `.fg` under
`examples/electronics/` at 1400×860 and 480×800, plus the states below. The cited ones are
committed in `research/ui-audit/electronics/before/`. Severity: P1 = crash, dead or unreachable
control, or a lie; P2 = missing words, units or reasons; P3 = polish.

## The owner's points

| Point | Verdict | Evidence |
|---|---|---|
| File → New Schematic / New PCB missing | **Partly refuted.** New PCB, New Schematic, New Symbol Library, Open…, Save and Save As… are in the File menu. **Confirmed for export:** no Gerber, drill, BOM or pick-and-place in the app, although the kernel writes them all (`Board::fabrication_files`, the CLI's `export F pcb-fab`). The menu's Export STL/3MF/OBJ items show greyed out on a board, with the reason "Open or create a part first", which isn't true: a board is open. The schematic's PDF export is hidden inside a "Sheet settings" fold in the browser. | `state-01`, `state-03` |
| Electronics documents not reachable from the shared shell | **Mostly refuted.** They open in a document tab in the shared document strip, beside parts. The title bar, the status bar, the mm/in chip and Markup are the shell's own. **Confirmed for:** Settings (only on Manage, which isn't shown) and the Issues chip (absent: ERC/DRC counts are in the status line only). The app has no Recent list for any document kind, so that isn't specific to electronics. | `state-07`, `state-05` |
| The shell's other tabs disappear | **Confirmed.** Model shows 3D Model · Sketch · Inspect · View · Manage · Environments. A board shows PCB Layout · Inspect · View, and a schematic shows Schematic · Draw · Inspect · View. Manage, with Save, Open, Versions, Machine Builder and Settings, is gone. | `state-03`, `state-05` |
| No way back to the 3D / part workspaces | **Partly confirmed.** The document strip switches back to an open part. With only a board open, though, nothing in the ribbon leads to a part: only File → New or Open. No document links to a part. | `state-07` |
| No link between a board and its 3D enclosure/part | **Confirmed.** The board has an outline and a stackup thickness, so the data for a 3D board blank exists. Component bodies don't: no footprint carries a 3D model. The board names its schematic (`source = schematic(file: …)`), and nothing in the UI opens it. | `state-07` |

## Findings

| # | Where | What's wrong | Sev | Rule | Shot |
|---|---|---|---|---|---|
| 1 | Open a footprint library (`footprints/*.fg`, `fan-controller/footprints.fg`, `review-drc.fg`) | It opens as an empty 3D part, the status reads "Opening review-drc.fg" for good, and there is no workspace and no reason | P1 | §7 error state | `before/1400-review-drc-fg.png`, `before/1400-fan-controller-footprints-fg.png` |
| 2 | PCB / schematic ribbon | No Manage tab: Settings, Save, Open and Versions are unreachable from the ribbon | P1 | §1 ribbon, §9 every command on a button | `before/state-03-file-menu-pcb.png` |
| 3 | PCB | No fabrication output in the app (Gerber, drill, BOM, placement), although the kernel writes it | P1 | §9 every command reachable | `before/state-03-file-menu-pcb.png` |
| 4 | File menu on a board or schematic | Export STL/3MF/OBJ and New Drawing are off with "Open or create a part first", which isn't true: a document is open | P1 (a lie) | §7 disabled with its reason | `before/state-03-file-menu-pcb.png` |
| 5 | Board → schematic | The board's source schematic can't be opened from the board | P2 | §1 browser | `before/state-07-board.png` |
| 6 | Board → 3D | No 3D board, and no way to make the board's blank as a part | P2 | owner's point | `before/state-07-board.png` |
| 7 | Schematic grid strip | "Grid · 0.5 mm  Snap" is cut off at the bottom at every size | P2 | §5 never truncated | `before/state-05-schematic.png` |
| 8 | Schematic PDF export | Hidden in Sheet settings, not in File; it writes beside the file silently, with no file name in the words | P2 | §9 reachable, §7 | `before/state-05-schematic.png` |
| 9 | PCB browser | The left column holds only the layers, and the footprints list sits in Properties under the board's sheet; there is no Nets list | P2 | §1 browser = the document's tree | `before/state-07-board.png` |
| 10 | PCB, window under 850 px | The layers and properties columns are hidden. Only the ribbon's small Board icons bring Properties back, and the schematic's "Properties" chip has no board counterpart. The layers can't be reached at all | P2 | §10 narrow | `before/narrow-board.png` |
| 11 | PCB / schematic status bar | No Issues chip; the DRC/ERC counts are words in the status line only | P2 | §1 status bar | `before/state-07-board.png` |
| 12 | PCB footprints list | Rows read `C1  parts.C0805`: the library alias is a key, not words | P3 | §0.4 | `before/state-07-board.png` |
| 13 | Schematic Properties dock | "Properties" twice: as the tab and as the section heading | P3 | §5 | `before/state-05-schematic.png` |
| 14 | 480 px title bar | The file name overlaps the undo button (shell-wide) | P3 | §10 | `before/narrow-board.png` |
| 15 | 480 px status bar | "147 nets · …": the counts are cut, with no hover | P3 | §5 | `before/narrow-board.png` |
| 16 | Route Track | The track being drawn isn't drawn until it's finished (the status bar says "2 points") | P3 | §9 selection visible | `before/state-10-board-routing.png` |
| 17 | New PCB | ~~Place Footprint on a new board offers nothing, with no word.~~ **Withdrawn on checking:** the Place form says "Link a footprint library to place parts" beside a Link field | — | — | `before/state-02-new-pcb.png` |
| 18 | File menu over a board or schematic | Found while fixing: Esc doesn't close the menu. The board's and schematic's tool keys took Esc first (as Select) | P1 | §9 Esc closes a popover | (test: `electronics_shell.rs`) |

Counts: P1 5, P2 9, P3 4 (17 withdrawn).
