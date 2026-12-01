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
| Components: by design view representation | not offered | no view representations in forgeCAD documents yet: **missing** |
| Model state / positional / level-of-detail rep | not offered | **missing** (no such reps) |
| Include / exclude a component | per-component row: Include · Exclude · Envelope | `--keep` / `--exclude` / `--envelope` |
| Envelopes: bounding box | Envelope (drawn as a box in the preview) | `--envelope` (axis-aligned box in the assembly frame) |
| Envelopes: bounding cylinder (2025) | shown as not yet available | **missing**: only box envelopes |
| Remove parts by size | "Remove components ≤ size" with a mm limit | `--components D` (box diagonal) |
| Keep a component untouched | Keep (no feature removal on it) | `--keep` |
| Preview: View Included / View Excluded | live preview; excluded parts ghosted, envelopes as boxes | `preview` |
| Presets *(unverified detail)* | not offered | not needed for v1: the rules are saved in the derived document |

## 2. Features to remove

| Inventor control | Ours | Engine |
|---|---|---|
| Holes: none / all / by range (size) | Holes ≤ diameter (mm) | `--holes D`: **through** cylindrical bores with two planar openings only |
| Blind holes, counterbores, countersinks, threaded holes | listed as not yet recognised | **missing** in `through_bores` |
| Pockets: by size | Pockets ≤ size (mm) | `--pockets D`: straight-edged planar pockets bounded by one inner loop |
| Embossed features (protrusions) | Bosses ≤ size (mm) | `--bosses D`: straight-edged planar bosses only |
| Embossed **text**, curved pockets/bosses | shown as not yet available | **missing**: recognition needs planar faces and straight edges |
| Fillets: by radius | shown as not yet available, with the reason | **missing**: no fillet recognition |
| Chamfers: by distance | shown as not yet available, with the reason | **missing**: no chamfer recognition |
| Pick features/faces to remove | pick a face in the view › Remove | `--remove-face PART=HEX` (healed by `delete_faces`) |
| Pick to keep | click a highlighted detail to keep it; or pick a face › Keep | `--keep-face PART=HEX` |

## 3. Output

| Inventor control | Ours | Engine |
|---|---|---|
| Part name, template, file location | name + folder (in the project) | `create -o DERIVED.fg`, must be a new `.fg` under the project root |
| Single solid body (merged seams) | not offered | **missing**: no merge of parts into one body |
| Maintain each solid / multiple solid bodies | always: one body per part | one STEP snapshot per part, imported into the derived `.fg` |
| BOM structure *(unverified detail)* | not offered | no BOM on a derived part |
| Fill all internal voids / remove internal parts | not offered | **missing** |
| Link to the source (updates) | the derived document's source link, "Update from source" when the source changed | `refresh` (revision hash of the source and its dependencies) |
| Break link | Break link | `detach` |
| Suppress link updates *(Inventor: suppress link)* | Pause / Resume | `pause` / `resume` |
| Browser node for the derived part | the derived document opens in its own tab; its browser shows the source link and the rules | the `# forgecad-simplify-v1` header |

## Missing in the engine, for the owner

1. Fillet and chamfer removal (Inventor's Fillets / Chamfers rows): needs blend recognition and a
   healer that re-extends the adjacent faces. Bigger than a UI change: to the master first.
2. Blind holes, counterbores, countersinks; holes ending in a curved face.
3. Curved pockets and bosses, and embossed text.
4. Cylinder envelopes; one merged solid; fill internal voids; remove internal parts.
5. View representations / model states as an input filter (forgecad has none).

The panel shows rows 1–3 as "not yet available" with the reason, never as working toggles.

## In the app

- Ribbon: 3D Model › Convert › Simplify and Assemble › Simplify. A group of its own on the 3D Model tab could not fold at 480 px (`tests/narrow_reach.rs`), and "Simplification" as a group name was wider than its one button.
  (`shell/ribbon.rs`); the panel is `shell/simplify.rs`, its host `gui_simplify.rs`.
- The preview runs `forge_lang::simplify::doc::preview` in a background job (`plat::spawn`);
  the panel shows the spinner where the counts appear and keeps the last result on screen.
- View: removed details in the warning amber, details you keep in green, the row under the
  pointer in the selection blue, faces a refusal names in red, excluded components dark grey,
  envelopes as dashed ghost boxes. A click on a highlighted detail keeps it (again: lets it go);
  a click on any other face picks it for removal.
- OK runs `doc::create` (or `doc::relink(.., Refresh(rules))` when editing a derived document's
  rules): the same functions `forgecad simplify create|refresh` call, so the document is the
  CLI's byte for byte (`tests/simplify_ui.rs`). "Break link to the source" runs `detach` after.
- A derived document's browser starts with its link: the source (click to open it), whether it
  changed (looked at every few seconds in the background), Update from source, Edit rules…,
  Pause / Resume, Break link.
- Tests: `tests/simplify_ui.rs` (native), `web/tests/simplify.cjs` (the page). Shots:
  `research/ui-audit/simplify/`.
