# Simplify: Inventor's controls, mapped to our engine

The owner likes Inventor's Simplify command. This note maps each control of Inventor's Simplify
property panel, as Autodesk publicly describes it, to what forgeCAD's engine supports today. The
app's panel follows the same order and workflow, in our own words and look (docs/ux/STANDARD.md).

Sources: Autodesk's public Inventor help (help.autodesk.com, INVNTOR 2022–2025: "Simplify
assemblies", "Create a Simplified Part from an Assembly", "To Define Envelopes", the 2022 "New
Simplify Command", 2023 "Updated Simplify Command" and 2025 "Simplify Command Enhancements"
what's-new pages). Several of those pages were unreachable when this was written; rows marked
*(unverified)* rest on the search summaries and general public descriptions of the command only.

Engine: `kernel/forge-simplify` (recognition), `interface/forge-lang/src/simplify.rs` (the
derived solid), the document workflow (the linked `.fg`, its snapshot, refresh / pause / resume /
detach) shared by `forgecad simplify`, the MCP `simplify` tool and the app.

## Where the command lives

| Inventor | forgeCAD |
|---|---|
| Assemble tab › Simplification panel › Simplify (assemblies) | Assemble tab › **Simplify** group › **Simplify** |
| Part: 3D Model tab › Simplification panel (Define Envelopes; hidden by default) | 3D Model tab › **Convert** group › **Simplify**, beside Convert to Sheet Metal and Thermoform (our engine simplifies a single part as well) |
| A property panel docked over the browser side | the docked Properties panel (STANDARD §1), shared widgets (§12) |

## 1. Input

| Inventor control | Ours | Engine |
|---|---|---|
| Components: by design view representation | "By view representation", shown off with the reason | forgeCAD has no view representations or model states: **missing** (nothing in the engine to select by) |
| Model state / positional / level-of-detail rep | not offered | **missing** (no such reps) |
| Include / exclude a component | per-component row: Include · Keep as is · Exclude · Box envelope · Cylinder envelope | `--keep` / `--exclude` / `--envelope` / `--envelope-cylinder` |
| Envelopes: bounding box | Box envelope (dashed box in the preview) | `--envelope` (the part's exact box, placed with it) |
| Envelopes: bounding cylinder (2025) | Cylinder envelope (dashed cylinder in the preview, where the engine made it) | `--envelope-cylinder COMP` (the least cylinder along the part's x, y or z) |
| Remove internal parts | "Leave out internal components" (assemblies) | `--remove-internal` |
| Remove parts by size | "Remove components ≤ size" with a mm limit | `--components D` (box diagonal) |
| Keep a component untouched | Keep (no feature removal on it) | `--keep` |
| Preview: View Included / View Excluded | live preview; excluded parts ghosted, envelopes as boxes | `preview` |
| Presets *(unverified detail)* | not offered | not needed for v1: the rules are saved in the derived document |

## 2. Features to remove

| Inventor control | Ours | Engine |
|---|---|---|
| Holes: none / all / by range (size) | Holes group: Through holes, Blind holes, Counterbored, Countersunk, each ≤ diameter | `--holes`, `--blind-holes`, `--counterbores`, `--countersinks` (largest diameter) |
| Threaded holes | not offered | a tapped hole is a blind or through hole to the engine (its thread is cosmetic) |
| Pockets: by size | Flat pockets, Curved pockets ≤ box diagonal | `--pockets`, `--curved-pockets` |
| Embossed features (protrusions) | Flat bosses, Curved bosses ≤ box diagonal | `--bosses`, `--curved-bosses` |
| Embossed **text** | Embossed text ≤ size (each letter a detail) | `--text S` |
| Fillets: by radius | Fillets ≤ radius (rounds, with their corner patches) | `--fillets R` |
| Chamfers: by distance | Chamfers ≤ distance | `--chamfers S` |
| Feature kept or not removable | the details list: "kept", "can't be removed", the engine's reason and the volume on hover; refused details red in the view | `keep …` / `refuse …` actions with `why`, `volume_mm3` |
| Pick features/faces to remove | pick a face in the view › Remove | `--remove-face PART=HEX` (healed by `delete_faces`) |
| Pick to keep | click a highlighted detail to keep it; or pick a face › Keep | `--keep-face PART=HEX` |

## 3. Output

| Inventor control | Ours | Engine |
|---|---|---|
| Part name, template, file location | name + folder (in the project) | `create -o DERIVED.fg`, must be a new `.fg` under the project root |
| Single solid body (merged seams) | "Merge into one solid" (assemblies) | `--merge`: one part, `merged` |
| Maintain each solid / multiple solid bodies | always: one body per part | one STEP snapshot per part, imported into the derived `.fg` |
| BOM structure *(unverified detail)* | not offered | no BOM on a derived part |
| Fill all internal voids | "Fill internal voids" | `--fill-voids` |
| Link to the source (updates) | the derived document's source link, "Update from source" when the source changed | `refresh` (revision hash of the source and its dependencies) |
| Break link | Break link | `detach` |
| Suppress link updates *(Inventor: suppress link)* | Pause / Resume | `pause` / `resume` |
| Browser node for the derived part | the derived document opens in its own tab; its browser shows the source link and the rules | the `# forgecad-simplify-v1` header |

## Missing in the engine, for the owner

Everything in Inventor's panel that the engine can be asked for now has its control (PR #89 added
fillets, chamfers, hole kinds, curved details, text, cylinder envelopes, merge, voids and internal
parts). What remains:

1. View representations / model states as an input filter: forgeCAD has none (only suppression
   edits and suppressed instances, which Simplify already leaves out). The panel shows "By view
   representation" off, with that reason.
2. Presets and BOM structure *(unverified details)*: not offered; the rules are saved in the
   derived document instead.

## In the app

- Ribbon (`shell/ribbon.rs`): 3D Model › Convert › Simplify and Assemble › Simplify. A group of
  its own on the 3D Model tab could not fold at 480 px (`tests/narrow_reach.rs`), and
  "Simplification" as a group name was wider than its one button. The panel is
  `shell/simplify.rs`, its host `gui_simplify.rs`.
- Features to remove sits in three groups (holes; pockets, bosses and text; fillets and
  chamfers), each folded until one of its rules is on, so the details the rules find stay in view.
- The preview runs `forge_lang::simplify::doc::preview` in a background job (`plat::spawn`);
  the panel shows the spinner where the counts appear and keeps the last result on screen.
- View: removed details in the warning amber, details you keep in green, the row under the
  pointer in the selection blue, faces a refusal names in red, excluded components dark grey,
  envelopes as dashed ghost boxes or cylinders. A click on a highlighted detail keeps it (again: lets it go);
  a click on any other face picks it for removal.
- OK runs `doc::create` (or `doc::relink(.., Refresh(rules))` when editing a derived document's
  rules): the same functions `forgecad simplify create|refresh` call, so the document is the
  CLI's byte for byte (`tests/simplify_ui.rs`). "Break link to the source" runs `detach` after.
- A derived document's browser starts with its link: the source (click to open it), whether it
  changed (looked at every few seconds in the background), Update from source, Edit rules…,
  Pause / Resume, Break link.
- Tests: `tests/simplify_ui.rs` (native), `web/tests/simplify.cjs` (the page). Shots:
  `research/ui-audit/simplify/`.
