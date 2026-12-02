# forge-lang: what the Lean covers, item by item

Every built-in, document header, keyword and edit op the Rust accepts, with the Lean that covers
it or a GAP that says what is not proven. `interface/forge-lang/tests/lang_coverage.rs` reads the
Rust and fails when an item has no row here, when a row's item is gone, or when a theorem a row
cites does not exist: a language extension must bring its row, even if the row says GAP.

Conventions (the test parses the tables): `Kind` is `builtins`, `header`, `keywords`, `op` or
`not-names`; `Names` lists a family's names in backticks; a Lean cell cites `File.theorem` in
backticks, the file under `ForgeLang/` with `/` written `.` (`LL1.Documents.milling_doc_accepted`
is `theorem milling_doc_accepted` in `ForgeLang/LL1/Documents.lean`), or says GAP. Build and
axioms: `lake build`, `lake env lean CheckAxioms.lean` (standard axioms only, no `sorry`, no
`native_decide`).

## Three ways names resolve

* **The part's one namespace** (parts, assemblies' part-built-ins): a binding first (a param, a
  name in scope, a shared param, a user `fn`), then a constant, then a built-in; binding a
  built-in's or constant's name with `=`, `shared`, `param`, `for` or a sketch/path name is the
  refusal `ShadowsBuiltin` (`Eval::bind`, `builtins::NAMES`). A `fn`'s name and its params are
  bindings without that refusal: they are read before any built-in, so a built-in that comes later
  never changes them. `Builtins.extend_conservative`: adding a family `N` refuses only documents
  that bind a name of `N` and changes the meaning of no other name. Its hypothesis, for every
  family here, is `lang_coverage::shadow_families_bound_nowhere` (every `.fg` that is not a
  machining document or drawing; files already refused with `ShadowsBuiltin` for that name are
  counted, not failed: `research/kernel-audit/audit2/ell.fg` binds `cut`).
* **Closed** (`machining` documents: forge-cam-lang, forge-turn-lang; `bending` documents: forge-bend-lang; URDF setups (`urdf`),
  forge-urdf `doc.rs`, the words forge-lang `urdf.rs`'s, which add bare statement calls from a table of their own): a call's head is looked up
  among the built-ins only, a read among the bindings only; no refusal for binding a built-in's
  name (`drill = drill(..)` is fine). `Families.run_ext_accepted`: adding match arms changes no
  accepted document; `Families.stmt_new_refused`: a document calling a new name was refused
  before. No hypothesis on the documents is needed.
* **After bindings, not refused** (assembly joints and mates, `asm::constant`; a harness block's built-ins): read after every binding and constant, and a binding may take the name: `Builtins.extend_unrefused`, no hypothesis. Drawings are **closed** (`Families.drawing_conservative`).

Routing (forge-cli `fg.rs`): a `machining` document with a `lathe_setup(..)` statement goes to
forge-turn-lang, any other to forge-cam-lang. It reads only those two names, never the tables, so
no family extension changes where a document goes.

## Built-in families

| Kind | Item | Names | Rust site | Lean |
|---|---|---|---|---|
| builtins | `schematic` | `role`, `symbol`, `pin`, `line`, `rect`, `arc`, `polyline`, `circle`, `text`, `library`, `sheet`, `place`, `gate`, `subsheet`, `junction`, `port`, `wire`, `label`, `no_connect`, `note`, `flow`, `diff_pair`, `bus`, `fulfill`, `waiver`, `erc_rule`, `variant`, `function`, `strap_table`, `attribute_type`, `annotation` | closed call signatures in schematic::ARGS | `LL1.Documents.schematic_doc_accepted`, `Families.families_not_keywords`, `Schematic.binding_sound_complete`, `Schematic.resolved_binding_typed`; GAP full elaboration and ERC refinement |
| builtins | `core` | `use`, `sqrt`, `div`, `mod`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `abs`, `min`, `max`, `count`, `ratio`, `len`, `polar`, `pt`, `near`, `line`, `arc`, `circle`, `ellipse`, `earc`, `rect`, `slot`, `hull`, `disc`, `poly`, `spline`, `tarc`, `close`, `tangent`, `coincident`, `horizontal`, `vertical`, `parallel`, `perpendicular`, `equal`, `midpoint`, `distance`, `radius`, `angle`, `fix`, `concentric`, `collinear`, `symmetric`, `hdistance`, `vdistance`, `extrude`, `cut`, `revolve`, `fillet`, `chamfer`, `shell`, `loft`, `offset`, `rotate`, `edges`, `faces`, `shift`, `hline`, `vline`, `meet`, `mid`, `plane`, `properties` | `interface/forge-lang/src/builtins.rs` `BUILTINS`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new`; the base list `B` |
| builtins | `shapes` | `sweep`, `coil`, `draft`, `offset_faces`, `delete_faces`, `replace_face`, `move_faces`, `thicken`, `rib`, `facefillet`, `fullround`, `ball`, `sphere`, `dome` | `shapes.rs` `NAMES`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new` |
| builtins | `constants` | `pi`, `X`, `Y`, `Z`, `xy`, `xz`, `yz`, `thru`, `thru_all`, `next`, `axis`, `sym`, `two`, `upto`, `intersect` | `builtins.rs` `CONSTANTS`, `MORE`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new` |
| builtins | `sheet` | `sheet`, `flange`, `cutout`, `unfold`, `contour`, `hem`, `kfactor`, `ktable`, `bend_table`, `per_t`, `stock`, `shop`, `obround`, `circular_relief`, `square_relief`, `open_corner`, `overlap_corner`, `corner_relief`, `constant_width_corner`, `seam`, `corner_round`, `punch`, `form`, `sketched_bend`, `jog`, `hardware`, `pem`, `relief_rule`, `vendor` | `sheet.rs` `BUILTINS`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new` |
| builtins | `sheet-constants` | `tear`, `no_relief`, `closed_corner`, `tear_corner`, `trim_to_bend` | `sheet.rs` `CONSTANTS`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new` |
| builtins | `thermo` | `thermoform`, `thermo_material`, `thermo_shop` | `thermo.rs` `BUILTINS`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new` |
| builtins | `weld` | `members`, `end_trim`, `end_cap`, `corner_plate` | `weld.rs` `BUILTINS`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.weld_conservative`, `Builtins.weld_not_keywords`; hypothesis checked by weld::builtins_bound_nowhere and lang_coverage::shadow_families_bound_nowhere |
| builtins | `wired` | `hole`, `thread`, `pattern`, `lin`, `circ`, `mirror`, `follow`, `places`, `workplane`, `workaxis`, `workpoint`, `ucs`, `union`, `subtract`, `combine`, `split`, `splitface`, `copybody`, `movebody`, `slide`, `spin`, `place`, `text`, `import`, `project`, `entity`, `vary`, `verts`, `decal`, `configs`, `scale`, `look`, `camera_path`, `lights`, `in_context` | `wired.rs` `NAMES`; part namespace (`builtins::NAMES`, ShadowsBuiltin) | `Builtins.decal_conservative` and `Builtins.decal_not_keywords` for `decal` (appearance only: nothing enters the kernel's history; tests/decals.rs `a_decal_changes_no_geometry`), `Builtins.extend_conservative` (with `N` the family; its hypothesis, no refusal-subject binding of the names, checked by lang_coverage::shadow_families_bound_nowhere), `Builtins.resolve_append_off`, `Builtins.shadows_new`; `scale` (gaps/part-modelling): `Extension.scale_conservative`, `Extension.scale_not_keyword`; `configs` (gaps/part-modelling): `Extension.configs_conservative`, `Extension.configs_not_keyword`; `camera_path`, `lights` and `look` make no feature (presentation only, modelled as `let_`): `Presentation.let_no_feature`; `Builtins.extend_conservative` (with `N` the family; `Extension.in_context_conservative`, `Extension.in_context_not_keyword` |
| builtins | `assembly` | `part`, `subassembly`, `pose`, `fastened`, `revolute`, `slider`, `cylindrical`, `pin_slot`, `planar`, `ball`, `coincident`, `on_plane`, `on_line`, `mate`, `flush`, `concentric`, `insert`, `parallel`, `perpendicular`, `angle`, `distance`, `lock`, `gear`, `rack_pinion`, `screw`, `linear`, `fit`, `fit_rule`, `kind`, `std`, `ground` | `asm.rs` `NAMES`; own | `Builtins.extend_unrefused` (resolved after every binding, outside the refusal table: a binding may take the name and wins, so adding one changes no document, no hypothesis), `Builtins.unrefused_new`; the order among families: a name in two (a sketch constraint, `ball`) is dispatched by `asm::call` on its context, not modelled |
| builtins | `assembly-own` | `bom`, `explode`, `cut` | `asm.rs` `OWN`; own, read only in an assembly document (`cut` there only with `through:`, else the part feature) | `Builtins.extend_unrefused` (resolved after every binding, outside the refusal table: a binding may take the name and wins, so adding one changes no document, no hypothesis), `Builtins.unrefused_new` |
| builtins | `assembly-part` | `anchor`, `anchor_kind` | `asm.rs` `PART_NAMES`; own | `Builtins.extend_unrefused` (resolved after every binding, outside the refusal table: a binding may take the name and wins, so adding one changes no document, no hypothesis), `Builtins.unrefused_new` |
| builtins | `assembly-kinds` | `external_thread`, `internal_thread`, `shaft`, `bore` | `asm.rs` `KINDS`; own | `Builtins.extend_unrefused` (resolved after every binding, outside the refusal table: a binding may take the name and wins, so adding one changes no document, no hypothesis), `Builtins.unrefused_new` |
| builtins | `harness` | `wire_type`, `cable_type`, `connector`, `node`, `segment`, `wire`, `cable`, `twist` | `harness.rs` `BUILTINS`; own | `Builtins.extend_unrefused` (resolved after every binding, outside the refusal table: a binding may take the name and wins, so adding one changes no document, no hypothesis), `Builtins.unrefused_new`, per context: inside a `harness` block the list has them, outside it does not (`harness::constant`) |
| builtins | `drawing` | `part`, `assembly`, `sheet`, `base_view`, `projected`, `section`, `detail`, `flat_view`, `dim`, `angle`, `radius`, `diameter`, `hole_note`, `ordinate`, `baseline`, `chain`, `center_mark`, `center_marks`, `centerlines`, `centerline`, `leader`, `note`, `balloon`, `auto_balloons`, `fcf`, `datum`, `datum_target`, `surface`, `weld`, `edge`, `parts_list`, `hole_table`, `bend_table`, `rev_table`, `title_block`, `e`, `f` | `drawing/doc.rs` `FUNCTIONS`; closed namespace (the drawing evaluator) | `Families.drawing_conservative` (closed: `x = f(..)` and a nested call from `FUNCTIONS` alone, reads from bindings alone), `Families.run_ext_accepted`, `Families.stmt_new_refused` |
| builtins | `space` | `pt3`, `near3`, `line`, `arc`, `spline`, `along`, `on`, `coincident`, `parallel`, `perpendicular`, `distance`, `angle`, `equal`, `tangent`, `fix` | `space.rs` `NAMES`; inside a `sketch S(on: space)` block only, a call's head among them before the part's names (outside it they are nobody's, so a part's own `along` or `on` is untouched) | `Extension.space_unbound`, `Extension.space_bound` (the block is taken only where `space` is unbound and no built-in, where it failed before; a document binding `space` keeps its meaning), `Extension.extend_conservative`; GAP: the solve in space (forge-sketch `space`, its own tests) |
| builtins | `cam` | `part`, `machine`, `tool`, `setup`, `facing`, `contour`, `pocket`, `clear`, `adaptive`, `drill`, `engrave`, `slot`, `thread_mill`, `edge_break`, `bore`, `soft_jaw`, `parallel`, `waterline`, `zlevel`, `pencil`, `scallop`, `rest`, `steep_shallow`, `spiral`, `radial`, `ramping`, `flat`, `probe`, `probe_wcs`, `inspect`, `program` | `interface/forge-cam-lang/src/lib.rs` `Cam::call` arms; closed namespace | `Families.cam_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.families_not_keywords`; `LL1.Documents.milling_doc_accepted` |
| builtins | `cam-expr` | `box`, `vise`, `workholding`, `cylinder`, `tube`, `solid`, `chain` | `Cam::eval` (`fname == ..`); closed namespace | `Families.cam_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.families_not_keywords` |
| builtins | `turn` | `part`, `lathe_tool`, `lathe_setup`, `turn_face`, `turn_rough`, `bore_rough`, `turn_finish`, `turn_groove`, `turn_thread`, `part_off`, `turn_drill`, `live_tool`, `cross_hole`, `face_hole`, `cross_flat`, `lathe_program` | `interface/forge-turn-lang/src/lib.rs` `Turn::call` arms; closed namespace | `Families.turn_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.families_not_keywords`; `LL1.Documents.turning_doc_accepted` |
| builtins | `turn-expr` | `chuck` | `Turn::eval` (`match fname.as_str()`); closed namespace | `Families.turn_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.families_not_keywords` |
| builtins | `bend` | `part`, `press`, `tooling`, `station`, `bend`, `setup_sheet`, `program` | `interface/forge-bend-lang/src/lib.rs` `Reader::call` arms (`NAMES` the same); closed namespace; no nested built-ins (`eval` has no call: refused) | `Families.bending_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.families_not_keywords`; `LL1.Documents.bending_doc_accepted` |
| builtins | `urdf-assign` | `source`, `link`, `joint`, `frame` | `interface/forge-urdf/src/doc.rs` `run`'s `match fname` (then `Reader::value`); closed namespace; with `urdf-stmt` (`shared` aside) forge-lang `urdf::STATEMENTS` (lang_coverage checks) | `Families.urdf_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.exec_new_refused`, `Families.families_not_keywords`; Rename `FamiliesRename.rename_run` |
| builtins | `urdf-stmt` | `root`, `cut`, `freeze`, `merge`, `drop`, `visual`, `collision`, `collisions`, `actuation`, `inertial`, `joint`, `transmission` | `interface/forge-urdf/src/doc.rs` `statement` (a bare `f(..)` statement, `St.exec`); closed namespace | `Families.urdf_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.exec_new_refused`, `Families.families_not_keywords`; Rename `FamiliesRename.rename_run` |
| builtins | `urdf-value` | `pose`, `box`, `cylinder`, `capsule`, `sphere`, `mesh` | `interface/forge-urdf/src/doc.rs` `Reader::value` (forge-lang `urdf::VALUES` the same) (nested, or an assignment's fall-through); closed namespace | `Families.urdf_conservative`, `Families.run_ext_accepted`, `Families.run_ext_avoid`, `Families.stmt_new_refused`, `Families.exec_new_refused`, `Families.families_not_keywords`; Rename `FamiliesRename.rename_run` |
| builtins | `urdf-constants` | `hull`, `none` | forge-lang `urdf.rs` `RESERVED` (the reader, forge-urdf, refuses): read before any binding, and binding one is refused (`ReservedName`) | `Builtins.extend_conservative`: no accepted URDF setup binds them, so reading them before or after bindings is the same, and the part namespace's argument applies (a new reserved word refuses only documents that bind it); `Families.families_not_keywords` |

## Document headers and keywords

The grammar (`interface/forge-lang/grammar.ll1`) is proven LL(1) as generated into
`LL1/Impl.lean` (`the_lean_grammar_is_current` keeps it current); the Rust parser is tied to the
model answer for answer by `tests/parse_diff.rs` (`FG_LEAN=1`, in the lean workflow) on random
token strings, random programs and edits, and every `.fg` in the repository, the machining
documents in `examples/machined/` included. Headers that are names add no syntax.

| Kind | Item | Names | Rust site | Lean |
|---|---|---|---|---|
| header | `schematic` | | schematic document | `LL1.Documents.schematic_doc_accepted` |
| header | `symbol_library` | | reusable symbols and roles | `LL1.Documents.symbol_library_doc_accepted` |
| header | `machining` | | forge-cam-lang `is_machining`, forge-turn-lang `is_turning` (first statement the bare name; turning when a statement calls `lathe_setup`) | `LL1.Documents.milling_doc_accepted`, `LL1.Documents.turning_doc_accepted`, `LL1.Documents.header_glued_refused`, `Families.families_not_keywords`; semantics `Families.run_ext_accepted` |
| header | `drawing` | | forge-lang `drawing::doc::declared` (and the `drawing` keyword's statement) | `LL1.Unified.accept_drawing_header`, `LL1.Unified.accept_drawing_empty` (on the unified prototype grammar; on `Impl` by `LL1.Impl.grammar_ll1` and parse_diff); semantics `Families.drawing_conservative` |
| header | `assembly` | | forge-render `is_assembly` (optional first line; an assembly is a file with components or joints) | `LL1.Documents.assembly_header_accepted`, `Families.families_not_keywords`. Semantics: GAP (assembly namespace, see `assembly`) |
| header | `bending` | | forge-bend-lang `is_bending` (first statement the bare name) | `LL1.Documents.bending_doc_accepted`, `Families.families_not_keywords`; semantics `Families.bending_conservative` |
| header | `urdf` | | forge-lang `urdf::is_setup` (first statement the bare name; `robot`, its header before, is refused with what to write) | `LL1.Documents.urdf_doc_accepted` (its own example lexes and parses), `Families.families_not_keywords`; semantics `Families.urdf_conservative`; the grammar is the one parse_diff checks on every file |
| keywords | `syntax::KEYWORDS` | `shared`, `param`, `fn`, `for`, `in`, `if`, `else`, `return`, `expect`, `and`, `or`, `not`, `true`, `false`, `sketch`, `path`, `at`, `component`, `drawing`, `harness` | `interface/forge-lang/src/syntax.rs` (`RESERVED`: `at`, a keyword that texts used as a name) | `LL1.Impl.grammar_ll1`, `LL1.Impl.impl_unambiguous`, `LL1.Impl.source_to_tree`, `LL1.Impl.impl_roundtrip`, `LL1.Driver.rd_eq_run`, `LL1.Lex.word_maximal`, `LL1.Lex.lex_lossless`, `LL1.LexUnits.in_keyword_after_number` |

## Arguments

A built-in's arguments are its keywords and positionals (`#0`, `#1`, ..). Where a crate lists
them (`pub const ARGS: &[(&str, &[&str])]`, the list `named` checks and CAM-UI's dialog schema is
checked against), each built-in has a row here whose names are its list's; until then the kind
has one row, a GAP; a built-in of a listed kind that has no entry yet has a row saying `GAP no
list` (its keywords unchecked) until its entry lands. The check: `FamiliesArgs.checkArgs_ok_iff` (a call is taken exactly when every
argument it gives is listed), `FamiliesArgs.misspelled_refused`, and for an extension
`FamiliesArgs.checkArgs_extend` (a built-in that gains arguments takes every call it took) and
`FamiliesArgs.checkArgs_new`.

An argument's value words (`fit: "H7"`, `seat: "flat"`: strings a built-in checks against a list,
the lists `not-names` rows below) are not names and not modelled. An extension that takes a value
it refused before changes no document it accepted. Checked by hand, case by case, for each
extension so far:
* `hole(.., fit: CLASS)` without `screw` (CAM-CORE, cam/parity caa8c49a, kept in a `Vec` since 9e215596; `holes.rs`
  `HOLE_CLASSES`, recorded in `Eval::hole_fits` for CAM's ream plan, the feature unchanged).
  Before, any `fit:` without `screw` was `NotApplicable`. After:
  * with `screw`, the same checks;
  * without `fit:`, the same (`word` gives `None`);
  * `fit:` without `screw`: a screw's word (close, normal, loose, tap) is still `NotApplicable`;
    a class is taken; any other string is `UnknownWord`; a non-string is `WrongType`.
  Only documents refused before can change. GAP: no theorem (values are not in the model).
* `construction: true` on `arc`, `circle`, `ellipse`, `earc`, `rect`, `slot`, `hull`, `poly`,
  `spline` and a `path` block (gaps/sketcher; `line` had it). Before, the keyword was
  `UnknownArg` on each: `Extension.construction_was_refused`. After, every call taken before is
  taken (`Extension.construction_args`, the lists `Args::bind`'s), and with no `construction:` or
  `false` the sketch is the one it was (the flag marks nothing).
* `walls: [(FACES, t), ..]` on `shell` (gaps/part-modelling): before, `UnknownArg`
  (`Extension.walls_was_refused`); after, every call taken before is taken
  (`Extension.walls_args`), and with no `walls:` (or an empty list) the shell is the one it was
  (the kernel's `shell` is `shell_by` with no walls).
* `corners: "miter" | "round"` on `sweep`, and a sweep along a path that turns corners
  (gaps/part-modelling): the keyword was `UnknownArg` (`Extension.corners_was_refused`); every
  call taken before is taken (`Extension.corners_args`). A cornered path was the kernel's
  `Kink` before, so only refused documents change; a tangent path takes the old code path
  (`sweep_corners` empty). GAP: what the cornered sweep computes is not modelled.
* A configuration row's model state (gaps/part-modelling): `suppress:` takes statements after the
  table out of the build with every statement reading what they bind (`configs::skips`, the
  Suppress op's closure as the evaluator goes), and `instances:` suppresses assembly occurrences.
  It applies only where a `configs(..)` table was evaluated, and `configs` is a new name
  (`Extension.configs_conservative`), so no document accepted before changes. GAP: the closure as
  evaluated is not proved equal to `Suppress.suppress_text_closure`'s.
* Measured members and methods on face, edge and vertex selections: `.area`, `.length`,
  `.radius`, `.distance(B)`, `.angle(B)` (gaps/params). Before, `UnknownMember`; the member table
  is extended after its own entries (`Extension.measured_members`, `method_extend`), so no
  accepted document changes.
* `tangent: true` on `loft`, and a face of the part among its profiles (gaps/part-modelling):
  the keyword was `UnknownArg` (`Extension.tangent_was_refused`; every call taken before is
  taken, `Extension.tangent_args`); a face was `WrongType` in `profile_of`, so the loft's profile
  reading is extended only where it failed (`Extension.extend_conservative`).

## Forms taken where the old evaluator refused

Extensions that add no name to any namespace: each makes the evaluator take a call or a form it
refused before. `Extension.Prog.run_extend` / `Extension.extend_conservative`: any evaluation
built by binds over an oracle (built-ins, members, names) keeps every result when the oracle is
extended only where it failed, so no accepted document changes.
* `S.region(at: (x, y))` on a sketch (gaps/sketcher): before, `S.region` was an unknown member,
  or an entity named `region`, which is not callable, so the call failed: `Extension.method_extend`.
  `S.region` read without a call is untouched. GAP: the arrangement's faces (forge-sketch
  `arrange`, its own tests).

| Kind | Item | Names | Rust site | Lean |
|---|---|---|---|---|
| args | `schematic::attribute_type` | `label`, `kind`, `modes`, `range`, `units`, `conversions` | named derived value type and defaults | `Schematic.base_unit_identity`, `Schematic.unit_reading_roundtrip` for rational factors and `Schematic.encoding_digit_roundtrip` for positional digits. `Schematic.conversion_chain_roundtrip` covers composition of two reversible partial lookups on admitted values. GAP graph validation and path search, prefix recognition, finite floating-point conversion and catalog elaboration in Rust |
| args | `schematic::strap_table` | `kind`, `inputs`, `rows`, `default`, `bus`, `range`, `modes`, `label`, `unit` | schematic::ARGS and checked reader | `Schematic.pinless_strap_default`, `Schematic.strap_row_wins`, `Schematic.unresolved_strap`, `Schematic.window_accepts_boundary`, `Schematic.window_rejects_partial_overlap` (integer voltage coordinates). GAP strap decoding and topology refinement |
| args | `schematic::function` | `kind`, `wants`, `gives`, `specs` | schematic::ARGS and checked reader | `Schematic.selected_function_wants`, `Schematic.selected_function_gives`. GAP record decoding in Rust |
| args | `schematic::annotation` | `occurrence`, `reference`, `locked` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::variant` | `omit`, `fit` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::erc_rule` | `rule`, `severity` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::waiver` | `rule`, `objects`, `reason` | schematic::ARGS and checked reader | `Schematic.adding_waiver_preserves_other_finding`. GAP record decoding in Rust |
| args | `schematic::role` | `kind`, `key`, `capacitance_nf`, `voltage_mv`, `voltage_range_v`, `prefer`, `connect_to`, `through`, `part_path`, `value`, `value_range` | schematic::ARGS and checked reader | `Schematic.acceptsVoltage_iff` for inclusive voltage ranges. `Schematic.direct_connection_iff` for direct wants. `Schematic.one_bridge_witness` and `Schematic.short_bypasses_bridge` cover one-hop matching on partitioned nets. GAP record decoding in Rust |
| args | `schematic::symbol` | `pins`, `graphics`, `fields`, `field_types`, `visibility`, `datasheet`, `power_net`, `ref_prefix`, `peripherals`, `strap_tables`, `part_kind`, `paths`, `specs` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::pin` | `number`, `kind`, `at`, `angle`, `wants`, `gives`, `unit`, `description`, `aliases`, `functions`, `pads`, `specs` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::line` | `from`, `to`, `unit`, `sheet`, `width` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::rect` | `from`, `to`, `unit`, `sheet`, `width` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::arc` | `from`, `mid`, `to`, `unit`, `sheet`, `width` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::polyline` | `points`, `unit` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::circle` | `at`, `radius`, `unit`, `sheet`, `width` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::text` | `at`, `value`, `unit` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::library` | `file` | schematic::ARGS and checked reader | `Schematic.nested_qualification`, `Schematic.nested_shared_role`. GAP record decoding in Rust |
| args | `schematic::sheet` | `title`, `template` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::place` | `sheet`, `symbol`, `unit`, `value`, `footprint`, `fields`, `visibility`, `datasheet`, `populated`, `in_bom`, `ref_offset`, `value_offset`, `wants`, `gives`, `at`, `angle`, `mirror`, `functions`, `reference`, `bindings`, `spec_limits` | schematic::ARGS and checked reader | `Schematic.effective_wants` and `Schematic.effective_gives` for role inheritance. GAP record decoding in Rust |
| args | `schematic::gate` | `sheet`, `of`, `unit`, `at`, `angle`, `mirror` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::subsheet` | `sheet`, `of`, `at`, `ports` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::junction` | `sheet`, `at` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::port` | `sheet`, `at` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::wire` | `sheet`, `from`, `to`, `via` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::label` | `sheet`, `on`, `value`, `global`, `at` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::no_connect` | `sheet`, `on` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::note` | `sheet`, `at`, `value`, `size`, `bold` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::flow` | `sheet`, `from`, `to` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::diff_pair` | `sheet`, `positive`, `negative` | schematic::ARGS and checked reader | `Schematic.pair_keeps_polarity` under unchanged endpoint partition. GAP record decoding in Rust |
| args | `schematic::bus` | `sheet`, `members` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `schematic::fulfill` | `sheet`, `want`, `give`, `role`, `return_from`, `return_to`, `prefer` | schematic::ARGS and checked reader | GAP record decoding in Rust |
| args | `cam::part` | `#0`, `group`, `material` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::machine` | `#0` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::tool` | `#0`, `t`, `stickout`, `holder`, `vc`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::setup` | `#0`, `machine`, `stock`, `origin`, `wcs`, `at`, `tol`, `clearance`, `clear`, `retract`, `fixture`, `from`, `up`, `spin`, `rotary` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::facing` | `#0`, `tool`, `to`, `step`, `leave_axial`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::clear` | `#0`, `tool`, `from`, `to`, `step`, `stepover`, `leave`, `leave_axial`, `ramp`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::adaptive` | `#0`, `tool`, `from`, `to`, `step`, `region`, `engagement`, `step_length`, `leave`, `sweep`, `passes`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::contour` | `#0`, `tool`, `side`, `from`, `to`, `step`, `leave`, `leave_axial`, `direction`, `finish`, `finish_step`, `spring`, `lead`, `lead_radius`, `lead_sweep`, `lead_length`, `entry`, `overlap`, `tabs`, `tab_spacing`, `tab_at`, `tab_width`, `tab_height`, `tab_shape`, `vc`, `coolant`, `stop`, `optional_stop`, `comp`, `wear`, `chain`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::pocket` | `#0`, `#1`, `tool`, `from`, `to`, `step`, `stepover`, `leave`, `leave_axial`, `ramp`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::drill` | `#0`, `#1`, `plan`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `f`, `feed`, `peck`, `max_power`, `max_torque`, `tap_vc`, `tap_rpm`, `allowance` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::engrave` | `#0`, `#1`, `tool`, `depth`, `step`, `from`, `offset`, `axial_offset`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::slot` | `#0`, `#1`, `tool`, `depth`, `step`, `from`, `ramp`, `offset`, `axial_offset`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::thread_mill` | `#0`, `#1`, `tool`, `length`, `passes`, `spring`, `hand`, `starts`, `lead`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::edge_break` | `#0`, `tool`, `at`, `size`, `tip_offset`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::bore` | `#0`, `#1`, `tool`, `pitch`, `ramp`, `finish_leave`, `spring`, `leave`, `leave_axial`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::soft_jaw` | `#0`, `blank`, `from`, `grip`, `fit`, `tool`, `relief`, `min_contact` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::program` | `#0`, `post`, `number`, `ops`, `split`, `decimals`, `feed_decimals`, `coolant`, `stop`, `optional_stop`, `units`, `file`, `ext`, `out`, `comment`, `tools` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::box` | `margin`, `below`, `min`, `max` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::cylinder` | `d`, `margin`, `below` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::tube` | `d`, `id`, `margin`, `below` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::solid` | `#0` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::chain` | `#0`, `#1` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::vise` | `#0`, `across`, `clamp`, `parallel`, `clearance` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::workholding` | `#0`, `at`, `turn`, `clearance` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::parallel` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `stepover`, `angle`, `sample`, `step`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp`, `grid`, `fit` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::waterline` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `step`, `down`, `grid`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp`, `stepover`, `fit` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::zlevel` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `step`, `down`, `stepover`, `grid`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::pencil` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `kink`, `min_len`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp`, `stepover` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::scallop` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `stepover`, `walls`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::rest` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `after`, `after_leave`, `stepover`, `min`, `margin`, `angle`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::steep_shallow` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `threshold`, `step`, `down`, `stepover`, `overlap`, `angle`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::spiral` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `stepover`, `center`, `r0`, `r1`, `direction`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::radial` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `stepover`, `center`, `r0`, `r1`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::ramping` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `slope_min`, `step`, `down`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::flat` | `#0`, `tool`, `leave`, `leave_axial`, `floor`, `area`, `from`, `to`, `grid`, `sample`, `cusp`, `stay`, `lift`, `fit`, `stepover`, `angle`, `vc`, `coolant`, `stop`, `optional_stop`, `rpm`, `chip`, `fz`, `feed`, `ap`, `ae`, `max_angle`, `tilt`, `plunge_feed`, `ramp_feed`, `lead_in_feed`, `max_power`, `max_torque`, `max_deflection`, `min_feed`, `max_feed`, `ramp` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::probe` | `#0`, `t`, `ball`, `length`, `stem`, `body` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::probe_wcs` | `#0`, `tool`, `kind`, `at`, `size`, `axis`, `side`, `wcs`, `approach`, `over`, `entry`, `feed`, `link_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `cam::inspect` | `#0`, `tool`, `at`, `normal`, `nominal`, `tol`, `approach`, `over`, `entry`, `feed`, `link_feed` | `interface/forge-cam-lang/src/lib.rs` `ARGS`; `named_of` refuses any other | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused` |
| args | `turn` | | `interface/forge-turn-lang/src/lib.rs` `named_args`: no list yet | GAP: as for `cam`; `FamiliesArgs.misspelled_refused` once a list exists |
| args | `bend::part` | `#0`, `sheet` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::press` | `#0` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::tooling` | `#0` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::station` | `punch`, `die`, `y`, `length`, `punch_length`, `die_length` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::bend` | `#0`, `at`, `rotate`, `lock` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::setup_sheet` |  | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |
| args | `bend::program` | `format` | `interface/forge-bend-lang/src/lib.rs` `ARGS` (`check_args`: any other `UnknownArg`, nearest listed) | `FamiliesArgs.checkArgs_ok_iff`, `FamiliesArgs.misspelled_refused`; extension `FamiliesArgs.checkArgs_extend`, `FamiliesArgs.checkArgs_new` |

## Edit ops

The theorems are about the core model of a part document (`Core.lean`). The text-level ones
(`Print`, `Respell.respell_text`, `Suppress.suppress_text_closure`, `LL1.ReparseModel`) hold of
any document. **Machining documents** (CAM-UI sends exactly SetArg, AddFeature, DeleteFeature,
MoveFeature, ReplaceFeature, Suppress, Unsuppress and Rename to them, through
`forge_lang::edit::apply`), and URDF setups likewise: a call's head there is a built-in,
never a read (`edit_ops::calls_closed`, used by every precheck, Suppress's closure, Respell's reads
and Rename),
which is the model's `Families.readsE`. Proven there: Rename (`FamiliesRename.rename_run`); every
op leaves the statements before the first it changes exactly as they were, results, state and
environment (`FamiliesRename.edit_prefix`, `FamiliesRename.run_append`); the run is a function of
the text. GAP, and no theorem of the parts' form can hold: what later statements compute, since
their built-ins read the state earlier ones leave (an op the in-process stock, `program` a setup's
ops); the text-level theorems (`Print`, `Suppress.suppress_text_closure`) are the core printer's.

| Kind | Item | Names | Rust site | Lean |
|---|---|---|---|---|
| op | `SetParam` | | `edit.rs` `apply`; text: `syntax::reparse_number` | `Edits.setParam_roundtrip`, `Edits.setParam_ids`, `Edits.sole_driver`, `Print.setLit_text`, `LL1.Lex.num_literal`, `LL1.ReparseModel.reparse_number_correct`, `LL1.Reparse.reparse_parse`; observed literal: a re-run (`Loops.count_prefix`, `Loops.keyed_insert`) |
| op | `SetParamText` | | `edit.rs` `apply` (the param's right side set to any text (an equation `w / 2 + 1in`, gaps/params, or a designation), one expression reading nothing bound at or below the param: `edit_ops::precheck_param_text`) | the binding `x = e` becomes `x = e'`, keeping its name: `EditClosure.setParamText_closure` (both documents evaluate: every statement before it, and after it outside the closure of `x`, keeps its fragment and log). GAP: that the edited document evaluates (a re-run of the closure: a designation not in the library is the reader's typed error); the text splice parsing back (checked by reparsing at run time, not proven); a component's param (refused as unknown) |
| op | `AddLocalParam` | | `edit.rs` (`param F.name = v`) | a name nothing reads: adding its binding is `Complete.add_complete` (a literal binding adds no fragment: the same model; `Scoped.addParam_occ` for a component's). A name `F` already reads (a local param over a shared one of that name): `F` now reads `v`, a ReplaceFeature of `F` keeping its name, so `EditClosure.edit_closure` (everything outside the closure of `F`'s name unchanged). GAP: the local scope itself (one feature's params) is not in the core; that the edited document evaluates |
| op | `MakeShared` | | `edit.rs` | `Shared.makeShared_complete`, `Shared.makeShared_sound`, `Shared.makeShared_nums` |
| op | `SplitInstance` | | `edit.rs` | `Split.split_doc`, `Sites.split_independent`, `Sites.split_edit_one`; counterexample `Counter.ValueEdit.split_edit_one` |
| op | `AddFeature` | | `edit.rs` | `Complete.add_complete`, `Scoped.scopedAdd_ok`, `Print.body_text_insert`, `Scoped.scoped_text_insert`; sound half `Struct.execS_append` |
| op | `DeleteFeature` | | `edit.rs` | `Struct.delete_sound`, `Complete.delete_complete`, `Scoped.scopedDelete_ok`; Counter/Rebind.lean shows single assignment is needed |
| op | `ReplaceFeature` | | `edit.rs` | `ScopedMore.replace_complete`, `ScopedMore.scopedReplace_ok` (the statement keeps its name and nothing after it reads it: complete, every other fragment unchanged); a statement that is read: `EditClosure.edit_closure` (both documents evaluate: every fragment before it, and after it outside the closure of its name, unchanged; `EditClosure.closure_runs`). GAP: that the edited document evaluates when the closure's readers accept the new value (a re-run); in a component's block (scoped) |
| op | `MoveFeature` | | `edit.rs` | `Struct.move_sound`, `Complete.move_complete`, `ScopedMore.move_down`, `ScopedMore.move_up`, `ScopedMore.scopedMove_ok`, `Print.body_text_swap` |
| op | `LiftLiteral` | | `edit.rs` | shared scope: `LiftLiteral.liftLiteral_body` (if the document evaluates, the lifted one evaluates to the same model and log: every id, trace and observed site as it was, the literal's site now the param's), `LiftLiteral.lift_nested`; `Local` scope: `LiftLiteral.liftLiteral_at` (the binding right before the feature that holds the literal, the statements before it untouched; a fresh name, so seen by that feature alone or by every later one reads the same). GAP: the text splice |
| op | `SetArg` | | `edit_ops.rs` `apply_set_arg` (a call's argument, or `arg: text` added), `apply_component_arg` | a literal argument or component default set to a literal: SetParam on its site (`Edits.setParam_roundtrip`, as Scoped.lean notes); any text: a ReplaceFeature keeping the name, so `ScopedMore.replace_complete` (nothing reads it) and `EditClosure.edit_closure` (it is read: everything outside the closure of its name unchanged). GAP: that the edited document evaluates (a re-run of the closure); the text splice parsing back to the one-argument change (checked by reparsing at run time, not proven); machining documents (see above) |
| op | `Rename` | | `edit_ops.rs` `precheck_rename`, `apply_rename`, `ast_rename` (token-level: the binding and its reads, in the document and in its function, procedure and component bodies; not members, labels or params' names; in a machining document or URDF setup, `calls_closed`, not a call's head) | part documents: `RenameDefs.rename_defs` (definitions renamed with the document, as the op does: the renamed document evaluates at the same fuel to the same traces and log, every binding renamed and every feature's id renamed in its first segment, `a`'s features becoming `b`'s), `RenamePart.renFirst_keep` (no other id changes), `RenamePart.rename_body` (the case no definition reads either name), `RenameDefs.renD_nested`, `RenameDefs.renD_top`. Machining documents and URDF setups: `FamiliesRename.rename_run`, `FamiliesRename.rename_accepted`. GAP: a name bound inside a loop's body (Rust's `bound` lists those at top level; the core nests them under the loop's id), a definition's parameter named `a` or `b`, the run's duplicate-id check after renaming, and the text splice parsing back |
| op | `SetProperty` | | `props.rs` `apply_set` (a value reading no name, in the one `properties(..)` statement, which binds nothing and makes no feature) | as a ReplaceFeature of a statement nothing reads: `ScopedMore.replace_complete` and `EditClosure.edit_closure` (every feature's id, trace and log unchanged). GAP: what the properties feed (title block, BOM, the material's density in `Run::physical`) is outside the core |
| op | `Suppress` | | `edit_ops.rs` `apply_suppress` | `Suppress.suppress_complete`, `Suppress.suppress_stmts`, `Suppress.suppress_text_closure`, `Suppress.suppress_live`; ids `HistoryId.historyId_stable` |
| op | `Unsuppress` | | `edit_ops.rs` | `Suppress.unsuppress_suppress` |
| op | `ReplaceOccurrence` | | `replace.rs` `apply` (an assembly's `part(..)`/`subassembly(..)` file string replaced, and each member path after the occurrence's name in `remap` respelt: text splices at the AST's attribute-chain spans; `replace::plan` proposes it) | GAP: an assembly edit (a string literal and attribute names after an occurrence's name); no binding is added, removed or renamed, so `EditClosure.edit_closure` bounds what can change (the occurrence's statement and the statements reading it); the exact inverse is checked by `forge-sync` (`inverse`: apply(after, inverse) == before) |
| op | `Respell` | | `edit_ops.rs` `apply_respell` | `Respell.respell_read_binders`, `Respell.respell_text`, `Respell.respellChecked_read`, `Respell.respell_refuses_binder` |
| op | `Undo` | | `undo.rs`; CLI `{"op":"Undo"}` (forge-cli `fg.rs`) | `Undo.undo_write`, `Undo.redo_undo`, `Undo.step_refused`, `Undo.history_keep`; `Undo.unchecked_loses_edit` (the check is needed) |
| op | `Redo` | | `undo.rs`; CLI | `Undo.undo_redo`, `Undo.step_refused`, `Undo.history_keep` |
| op | `MakeComponent` | | `refactor.rs` | `Refactor.makeComponent`; Counter/Refactor.lean |
| op | `ExtractComponent` | | `refactor.rs` | `Refactor.extract_occ`, `Modules.link_inert`; Counter/Refactor.lean |
| op | `InlineComponent` | | `refactor.rs` | `Refactor.extract_occ` (the same equation read the other way) |
| op | `urdf::Set` | | `interface/forge-urdf/src/doc.rs` `edit` (`field: text` on a statement, `field_was` too) | a SetArg on a URDF setup's statement: `FamiliesRename.edit_prefix`, `FamiliesRename.run_append` (every statement before the first changed one as it was). GAP: later statements (stateful built-ins); the text is re-parsed at run time, not proven |
| op | `urdf::Reset` | | `interface/forge-urdf/src/doc.rs` `edit` (a field off; a statement left with its target alone goes) | `FamiliesRename.edit_prefix`, `FamiliesRename.run_append` (every statement before the first changed one as it was). GAP: later statements (stateful built-ins); the text is re-parsed at run time, not proven |
| op | `urdf::Add` | | `interface/forge-urdf/src/doc.rs` `edit` (a statement at the end) | the old document is the prefix: every statement keeps its result and the state it leaves (`FamiliesRename.edit_prefix` with the old statements as `pre`). GAP: the added statement's own result |
| op | `urdf::Remove` | | `interface/forge-urdf/src/doc.rs` `edit` (the statement on a line) | `FamiliesRename.edit_prefix`, `FamiliesRename.run_append` (every statement before the first changed one as it was). GAP: later statements (stateful built-ins); the text is re-parsed at run time, not proven; no read check (a removed binding read later is that reader's typed error) |
| op | `urdf::Put` | | `interface/forge-urdf/src/doc.rs` `edit` (the one `call(..)` statement replaced, or added) | `FamiliesRename.edit_prefix`, `FamiliesRename.run_append` (every statement before the first changed one as it was). GAP: later statements (stateful built-ins); the text is re-parsed at run time, not proven |
| op | `drawing::SetArg` | | `drawing/ops.rs` (an item's argument; a drawing file or block) | `FamiliesRename.edit_prefix` (every item before the first changed one as it was). Each op is checked by Rust: the result must read with no more errors than the source (`apply_checked`). GAP: what later items compute (views read the part's state) |
| op | `drawing::AddItem` | | `drawing/ops.rs` (a line `name = func(..)`) | `FamiliesRename.edit_prefix` (every item before the first changed one as it was). Each op is checked by Rust: the result must read with no more errors than the source (`apply_checked`). GAP: what later items compute (views read the part's state) |
| op | `drawing::DeleteItem` | | `drawing/ops.rs` (refused when another item reads it: `Breaks`) | `FamiliesRename.edit_prefix` (every item before the first changed one as it was). Each op is checked by Rust: the result must read with no more errors than the source (`apply_checked`). GAP: what later items compute (views read the part's state) |

## Lists of strings that are not names a document resolves

Every other `const` list of strings in forge-lang, forge-cam-lang, forge-turn-lang and forge-bend-lang, and why it
is not a family (keyword arguments and members are words after `name:` or `.`, not names in
scope).

| Kind | Item | Names | Why | Lean |
|---|---|---|---|---|
| not-names | `interface/forge-cam-lang/src/lib.rs::GEN3D` | | the 3D generator op kinds `Cam::prefetch` makes ahead (a subset of the `cam` family's op names, which name them), not names in scope | not a namespace |
| not-names | `interface/forge-lang/src/configs.rs::STATE_KEYS` | | the keys of a configuration row that are a model state (`suppress`, `instances`), not values: keys of a map literal, never names in scope | map keys |
| not-names | `interface/forge-lang/src/bom.rs::WORDS` | | an assembly's `bom(columns: [..])` column words, string values of a list argument; never names in scope | string values |
| not-names | `interface/forge-lang/src/project_settings.rs::ANGLES` | | the angle units a project's `.forgecad/project.toml` may set for new documents (`units.angle`), read from that file, never from a `.fg`; not names in scope | settings values |
| not-names | `interface/forge-lang/src/bom.rs::LEVELS` | | `bom(level: ..)`'s two values, strings; never names in scope | string values |
| not-names | `interface/forge-lang/src/bom.rs::DEFAULT` | | the columns a BOM has when its document names none: string values, never names in scope | string values |
| not-names | `interface/forge-lang/src/measured.rs::WORDS` | | member and method names on face, edge and vertex selections that measure the part (`F.area`, `A.distance(B)`), read by `edit::names_a_measure`; never names in scope | members (`Extension.measured_members`) |
| not-names | `interface/forge-cam-lang/src/lib.rs::POSITIVE` | | the numeric op arguments `check_op_numbers` refuses at zero or below (`BadValue`), keyword arguments of the `cam` family's ops, not names in scope | argument labels |
| not-names | `interface/forge-lang/src/pcb/layers.rs::DOT` | | keyword arguments of `layer_dot` | argument labels |
| not-names | `interface/forge-lang/src/pcb/layers.rs::LINE` | | keyword arguments of `layer_line` | argument labels |
| not-names | `interface/forge-lang/src/pcb/layers.rs::REGION` | | keyword arguments of `layer_region` | argument labels |
| not-names | `interface/forge-lang/src/pcb/layers.rs::TEXT` | | keyword arguments of `layer_text` | argument labels |
| not-names | `interface/forge-lang/src/pcb/reader_layout.rs::FOOTPRINT_ARGS` | | keyword arguments of `footprint` | argument labels |
| not-names | `interface/forge-lang/src/schematic/characteristics.rs::CURVE_BASES` | | source categories on measured datasheet traces | string values |
| not-names | `interface/forge-lang/src/schematic/characteristics.rs::CURVE_SCALES` | | display scales for the axes of a datasheet trace | string values |
| not-names | `interface/forge-lang/src/schematic/characteristics.rs::CLASSES` | | Datasheet rating-class metadata inside records | `Schematic.no_declared_bounds_no_violation`, `Schematic.upper_bound_inclusive`, `Schematic.missing_field_blocks_comparison`, `Schematic.complete_inputs_eligible`. GAP record decoding, SI scaling and conditional measurement semantics in Rust |
| not-names | `interface/forge-cam-lang/src/toollog.rs::FLAGS` | | the `toollog` command's switches (`--json`, ..), command-line words, not .fg | not a namespace |
| not-names | `interface/forge-cam-lang/src/toollog.rs::VALUED` | | the `toollog` command's options that take a value (`--tool`, ..), command-line words, not .fg | not a namespace |
| not-names | `interface/forge-lang/src/anchors.rs::FACE_ROLES` | | members a feature's faces are found by (read after `.`), not names in scope | not a namespace |
| not-names | `interface/forge-lang/src/asm.rs::METRICS` | | an assembly's `expect` metrics: the word after `expect`, not a name in scope | not a namespace |
| not-names | `interface/forge-lang/src/simplify/doc.rs::OPTIONAL_LIMITS` | | the limit keys a simplify rules document written before they existed may leave out (`fillet_radius`, ..): JSON keys of the document, never names in scope | map keys |
| not-names | `interface/forge-lang/src/asm.rs::PLACES` | | calls that make a file an assembly (`has_components`), a subset of the assembly family | not a namespace |
| not-names | `interface/forge-lang/src/bench.rs::NAMES` | | benchmark part files | not a namespace |
| not-names | `interface/forge-bend-lang/src/lib.rs::FORMATS` | | press-brake program formats written: the string value of `program(format:)`, not a name in scope | not a namespace |
| not-names | `interface/forge-lang/src/bendsim.rs::LENGTHS` | | keys of a vendor file (TOML), not .fg | not a namespace |
| not-names | `interface/forge-lang/src/builtins.rs::CONTROL` | | keyword arguments of `spline` | not a namespace |
| not-names | `interface/forge-lang/src/builtins.rs::PURE` | | the built-ins that are functions of numbers alone (a subset of `core`), exempt from the magnitude bound (`Bounds.runK_of_run`) | not a namespace |
| not-names | `interface/forge-lang/src/builtins.rs::SLOPES` | | keyword arguments of `spline` | not a namespace |
| not-names | `interface/forge-lang/src/eval.rs::WORDS` | | depth words, a subset of the `constants` family | not a namespace |
| not-names | `interface/forge-lang/src/explode.rs::SCREWS` | | standard screw file names | not a namespace |
| not-names | `interface/forge-lang/src/fuzz.rs::UNREAD` | | error kinds (the fuzzer's) | not a namespace |
| not-names | `interface/forge-lang/src/harness.rs::CSV_COLUMNS` | | wire-list CSV columns | not a namespace |
| not-names | `interface/forge-lang/src/schematic/mod.rs::PART_KINDS` | | component type suggestions for string-valued fields | open classification vocabulary |
| not-names | `interface/forge-lang/src/harness.rs::PLAIN` | | harness library CSV columns | not a namespace |
| not-names | `interface/forge-lang/src/schematic/mod.rs::DISPLAY_FIELDS` | | text field visibility keys | not a namespace |
| not-names | `interface/forge-lang/src/pcb/reader_layout.rs::PAD_ARGS` | | keyword arguments of a footprint pad | not a namespace |
| not-names | `interface/forge-lang/src/holes.rs::HOLE_ARGS` | | keyword arguments of `hole` | not a namespace |
| not-names | `interface/forge-lang/src/holes.rs::HOLE_CLASSES` | | the ISO 286 hole classes `hole(.., fit:)` takes on a plain hole (string values, recorded for CAM's ream; no geometry) | not a namespace |
| not-names | `interface/forge-lang/src/holes.rs::THREAD_FORMS` | | keyword arguments of `thread` | not a namespace |
| not-names | `interface/forge-lang/src/campath.rs::KEYS` | | keyword arguments of `camera_path` | not a namespace |
| not-names | `interface/forge-lang/src/campath.rs::KEY_FIELDS` | | the labels a camera key's keyed literal takes (`{t: .., view: ..}`) | not a namespace |
| not-names | `interface/forge-lang/src/campath.rs::VIEW_WORDS` | | values of a camera key's `view:` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/campath.rs::EASES` | | values of `camera_path(.., ease:)` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/lights.rs::KEYS` | | keyword arguments of `lights` | not a namespace |
| not-names | `interface/forge-lang/src/lights.rs::STYLES` | | values of `lights(.., style:)` (strings: the viewport's lighting styles) | not a namespace |
| not-names | `interface/forge-lang/src/lights.rs::LIGHT_FIELDS` | | the labels a light's keyed literal takes (`{dir: .., frame: ..}`) | not a namespace |
| not-names | `interface/forge-lang/src/lights.rs::FRAMES` | | values of a light's `frame:` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/decal.rs::IMAGE_KINDS` | | file extensions | not a namespace |
| not-names | `interface/forge-lang/src/decal.rs::MAPS` | | values of `decal(.., map:)` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/decal.rs::KEYS` | | keyword arguments of `decal` | not a namespace |
| not-names | `interface/forge-lang/src/look.rs::KEYS` | | keyword arguments of `look` | not a namespace |
| not-names | `interface/forge-lang/src/look.rs::TEX_MAPS` | | values of `look(.., map:)` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/media.rs::FONT_KINDS` | | file extensions | not a namespace |
| not-names | `interface/forge-lang/src/media.rs::SOLID_KINDS` | | file extensions | not a namespace |
| not-names | `interface/forge-lang/src/media.rs::DXF_KINDS` | | file extensions | not a namespace |
| not-names | `interface/forge-lang/src/media.rs::MESH_KINDS` | | file extensions | not a namespace |
| not-names | `interface/forge-lang/src/props.rs::STATES` | | values of the `state` property (strings) | not a namespace |
| not-names | `interface/forge-lang/src/shapes.rs::SOLID` | | feature kinds that make solid, a subset of the `shapes` family | not a namespace |
| not-names | `interface/forge-lang/src/sheet.rs::METHODS` | | methods of sheet values (`S.edge(..)`, `U.of(..)`), read after `.`, not names in scope | not a namespace |
| not-names | `interface/forge-lang/src/syntax/table.rs::TERMS` | | the grammar's terminals (generated; `LL1.Impl.grammar_ll1`) | not a namespace |
| not-names | `interface/forge-lang/src/syntax/table.rs::NONTERMS` | | the grammar's nonterminals (generated; `LL1.Impl.grammar_ll1`) | not a namespace |
| not-names | `interface/forge-lang/src/syntax.rs::OPS` | | the lexer's operators (`LL1.Impl.grammar_ll1` holds Impl.ops; `LL1.Lex.lex_lossless`) | not a namespace |
| not-names | `interface/forge-lang/src/syntax.rs::RESERVED` | | words that became keywords after texts used them as names (`at`): a lint, in the `keywords` row | not a namespace |
| not-names | `interface/forge-lang/src/thermo.rs::ARGS` | | keyword arguments of `thermoform` | not a namespace |
| not-names | `interface/forge-lang/src/thermo_kept.rs::STAGES` | | thermoform stage names (strings) | not a namespace |
| not-names | `interface/forge-lang/src/units.rs::FUNCS` | | functions a GUI number field may call (units.rs), not a .fg document | not a namespace |
| not-names | `interface/forge-lang/src/weld.rs::ALIGN` | | values of `members(.., align:)` (strings) | not a namespace |
| not-names | `interface/forge-lang/src/work.rs::PLANE_FORMS` | | keyword arguments of `workplane` | not a namespace |
| not-names | `interface/forge-lang/src/work.rs::AXIS_FORMS` | | keyword arguments of `workaxis` | not a namespace |
| not-names | `interface/forge-lang/src/work.rs::POINT_FORMS` | | keyword arguments of `workpoint` | not a namespace |
| not-names | `interface/forge-lang/src/work.rs::UCS_FORMS` | | keyword arguments of `ucs` | not a namespace |
| not-names | `interface/forge-lang/src/work.rs::KEYS` | | keyword arguments of the work features | not a namespace |

## Findings

* forge-cam-lang dropped every `param OWNER.NAME` of a machining document (the owner keyed by the
  path's Debug text, matched by suffix): fixed, an exact id match, as `Families.St.bindCall`
  models it (test cam::a_statements_params_are_its_own).
* Rename on a machining document rewrote a call's head when a binding shared a built-in's name
  (`drill = drill(..)` became `holes = holes(..)`, an unknown built-in): fixed
  (`edit_ops::calls_closed`; test edits::rename_in_a_machining_document_leaves_call_heads);
  `FamiliesRename.renSt` is the fixed op.
* The same cause, for the other ops on a machining document: DeleteFeature and MoveFeature of
  `drill = drill(..)` were refused (`StillRead`) because a later `d2 = drill(..)` only calls the
  built-in, AddFeature of such a call above the binding likewise, and Suppress took `d2` out with
  it: fixed (`edit::mentions_in`; test edits::a_call_head_in_a_machining_document_is_not_a_read).
* forge-cam-lang ignored an unknown keyword (`stepovr:` ran on the default): now refused with
  the nearest name (CAM-CORE's `ARGS` and `named_of`, cam/parity), one `args` row per built-in.
* the setup reader (then robot.rs) read `hull` and `none` before bindings without refusing a binding of either (accepted,
  never read): fixed by URDF (`ReservedName`, test urdf_setup::a_reserved_name_is_not_bound).
* A machining document passes over a bare call statement silently (`facing(op1, ..)` with no
  name does nothing, reports nothing): reported to CAM-CORE / CAM-TURN.
* A bending document likewise (`read` passed `StmtKind::Expr` over, so `bend("left")` with no
  name was no step and no error): fixed by BEND-SIM (`Unnamed`, test bending::refusals_are_typed;
  the header word alone is still taken).
* A `fn`'s name and params may take a built-in's name (no `ShadowsBuiltin`): harmless, they are
  read before built-ins, so no family extension changes them.

## Pending

* Workholding / tool-library built-ins (WORKHOLDING, MACHINE-LIB): rows when they reach a
  document.

## Language limits (PR #13)

`Bounds.lean`: the magnitude bound where values enter the kernel (`builtins.rs`
`within_bounds`, `eval::MAX_MAGNITUDE`/`MAX_ANGLE`) is a check on the finished model's numbers
(`runK`), not an observation, so P2, P4 and P5 hold for it as for `run` (`runK_of_run`,
`runK_mono`, `runK_unique`, `runK_error_stable`, `setParam_bounded`, `setParam_bounded_ids`); the
other limits are fuel or `range`; nesting is counted at calls and the evaluator's recursion is at
most `maxDepth + nestBudget` = 600 levels (`stack_depth_le`).

## Also proven (not per item)

P1 to P6 and the core calculus (`Sim`, `Errors`, `Weak`, `Fv`, `Scope`, `Scoped*`, `Nested*`),
memoisation (`Memo`, `OpMemo`), modules and `use` (`Modules`), file reads (`Fence`), loops
(`Loops`), kernel names from ids (`HistoryId`), fit sizes (`Fit`), comparisons (`Compare`), and
the counterexamples under `Counter/` that show each hypothesis is needed.
