# State hunt: view and UI state across modes

Owner's report (2026-11-30): "If I am in a section view and go into an environment, the section
view does not go away. Additionally, when you switch back to normal view, it does not seem to
think section view is on." This page is that bug's root cause and the hunt for the same class:
transient view or UI state that leaks from one mode to another, or whose indicator (a ribbon
button's `on`, a checkbox, a menu tick) is a separate copy that can disagree with what is drawn
or done.

Severity, as the hunt brief and docs/ux/STANDARD.md use it:

- **P1**: the UI lies. It says off while on, or the reverse, or shows one document's content
  in another.
- **P2**: state leaks into a mode that did not ask for it. The indicator is honest, but the user
  gets something they did not set (STANDARD §0 rule 1: "an environment owns the window").
- **P3**: minor, cosmetic, or deliberate but worth a note.

Every row is covered by a test that waits on state, not on a count of frames:

- `interface/forge-render/tests/view_state.rs` (the section view);
- `interface/forge-render/tests/state_hunt.rs` (the harness and the rest);
- `interface/forge-render/web/tests/view_state.cjs` (the browser).

## The model: a mode's view state is the mode's

Mainstream CAD (Inventor, SolidWorks) keeps a section view with the workspace it was made in.
forgeCAD now does the same through `shell/mode_view.rs`:

- Each document keeps a `ModeViews`: the state of the mode shown (the design, or one
  environment) lives in the view as before, and the other modes' state is put away.
- `Gui::mode_view_frame` (`gui_env.rs`) runs before the chrome is drawn and again after anything
  that can change the mode. On a change, it puts the leaving mode's state away and gives the
  entered mode its own.
- The design gets exactly what it had back. An environment gets what was last set in it, or
  nothing.
- What is put away: the View tab's axis cut, the Section View and whether its dialog was up, the
  E explode, Measure with its picks, and the camera. The camera goes back to the design only: an
  environment frames its subject on entry (STANDARD §2).
- The indicators read the view each frame: the Section button, the projection ticks, and the
  navbar's tool. The drawn cut is derived each frame from the same state (`inspect_section`).
  Nothing is copied both ways, so the button cannot disagree with the picture.

## The harness

`tests/state_hunt.rs` snapshots each piece of state twice, as the UI says it and as the view
does it (`Snap`):

- the cut drawn, and both Section buttons;
- the explode;
- Measure open or not;
- the style said and the style drawn;
- the projection said and the projection drawn;
- the navigation tool said and the tool used;
- ambient shadows, the setting and as drawn;
- the scene's geometry and its tints.

`honest()` holds every "said" to its "drawn". The round trips set everything off its default in
the design, go through Thermoform, Render Studio, Flat Pattern, Bend Simulation and the Machine
Builder, then through a second document and back. The snapshot must come back identical, and be
honest in each mode on the way.

Each fix was reverted on its own to check that the harness catches it. Every one of them made a
test fail:

| Fix reverted | Test that failed |
|---|---|
| Esc resets the explode | `esc_on_the_explode_dialog_puts_the_parts_back` |
| the Machine Builder gives the view back before a document swap | `the_machine_builder_gives_each_document_its_own_part_back` |
| the ambient-shadows key is the setting | `the_ambient_shadows_key_is_the_setting` |
| no environment over a sketch or dialog | `no_environment_over_an_open_sketch_or_dialog` |
| projection and navigation tool read from the view | `a_document_switch_keeps_each_ones_state_and_the_buttons_follow` |
| Pastel recolours a document switched to | `pastel_reaches_a_document_switched_to` |
| Render Studio's tints given back before a document swap | `render_studio_left_through_a_document_switch_gives_the_colours_back` |
| the design's camera given back on Finish | `finish_gives_the_design_its_camera_back` |

## Findings

| # | State | Repro | Expected | Actual (before) | Sev | Status |
|---|---|---|---|---|---|---|
| 1 | Section cut | View › Section (or Inspect › Section View), then enter Thermoform, Render Studio or any other environment | the environment's own view, uncut; Finish restores the design's cut with its button on | the cut was drawn in every environment. The View tab's Section button read `ViewState.section`, an app-wide bool shared by every document and written only by the button or the S key, so after a document switch or a rebuilt view it said off while the view was cut (or on while it was not) | P1 | fixed: `ModeViews`, buttons read the view (`view_state.rs`, `view_state.cjs`) |
| 2 | Assembly explode | Explode, then Esc | the parts go back, as the dialog's × does | Esc closed the dialog but left `explode` at 1: the button said off, the parts stayed apart, and Explode again changed nothing visible | P1 | fixed: Esc resets it (`esc_on_the_explode_dialog_puts_the_parts_back`) |
| 3 | Machine Builder scene | doc A: Machine Builder; Ctrl+Tab to doc B; Finish | each document keeps its own part | the builder held A's renderer and scene and gave them to whichever view was active on Finish: B showed A's part, and A kept the machine | P1 | fixed: `machine_give_back` before every document swap; the builder is built again in the next view |
| 4 | Projection | Perspective in doc A; switch to doc B (orthographic); also a part's `.view` Home and Settings | the view cube menu and Render Studio's Perspective button show the active view's projection | they read `ViewState.parallel`, an app-wide copy written only by `Action::Parallel` | P1 | fixed: read from `nav.camera.parallel` each frame |
| 5 | Navigation tool | Orbit in doc A; switch to B | the navbar shows the tool a drag will use | the navbar showed A's tool; B's left drag did a window select | P1 | fixed: read from `nav.tool` each frame |
| 6 | Ambient shadows | the AO shortcut | Settings' "Ambient shadows" checkbox matches what is drawn | the key flipped a per-view flag: the checkbox stayed on, and other documents and new views kept AO | P1 | fixed: the key flips the setting (`the_ambient_shadows_key_is_the_setting`) |
| 7 | E in an assembly | press E with an assembly open | the Explode button (one command, STANDARD §9) | E ran the view's own explode beside the assembly's, with the Explode button off | P1 | fixed: E is `FgCmd::Explode` in an assembly |
| 8 | Sketch open, then an environment | in a sketch, enter an environment (Environments tab, agent, deep link) | refused, saying why, the tile off | entered with the sketch still running: picks went nowhere (selection cleared every frame), and Finish landed on 3D Model with sketch mode on and no Sketch ribbon | P1 | fixed: `Shell::env_blocked` (`no_environment_over_an_open_sketch_or_dialog`) |
| 9 | Render Studio tints | doc A in Render Studio; switch to B; back; Finish | the design's colours back | the Studio host was app-wide: it was torn down against B's view, so A kept the Studio's tints, then saved them as the originals on return | P2 | fixed: `studio_close` before every document swap |
| 10 | Pastel | Pastel on in A; switch to an already-open B | B in pastel, as Settings says | B stayed grey until it rebuilt | P2 | fixed: recoloured on switch when the setting moved (`pastel_reaches_a_document_switched_to`) |
| 11 | Measure | Measure open, enter an environment | Measure stays with the design | Measure's overlay stayed drawn, and the environment's view clicks went to Measure picks | P2 | fixed: put away with the mode |
| 12 | E explode (view) | E on a part, enter an environment | the environment's view as it is | the subject came in pulled apart | P2 | fixed: put away with the mode |
| 13 | Feature dialog open, then an environment | fillet dialog up, enter Render Studio | refused, saying why | entered, the dialog hidden but live: Esc in the environment cancelled it unseen | P2 | fixed: `env_blocked` |
| 14 | Camera across an environment | orbit the design, enter Render Studio, Finish | the design's camera back | Finish kept the environment's framing; the Machine Builder left its machine framing | P2 | fixed: the design's camera goes back on Finish |
| 15 | Grid and origin planes | Thermoform or Render Studio (they keep the part's tree) | the environment decides | still drawn per the design's overlay toolbar, which those environments hide | P3 | open, with the UX lead (environment chrome) |
| 16 | Selection on Finish | pick in an environment, Finish | — | entry clears the selection (`env_enter`); Finish keeps what was picked in the environment, the same indices in the same scene | P3 | kept: deliberate |
| 17 | Photo / Record | recording, then switch document | — | `photo` and `recording` are the window's, not a document's | P3 | not checked further; owned by the capture work |
| 18 | E explode on a part | E on a multi-body part | — | there is no Explode button for a part, so nothing indicates the explode | P3 | open |

### Checked and deliberate

- **Visual style.** `ViewState.style` is the app's setting. `theme_view` puts it in the renderer
  every frame, so the button and the drawing always agree. Bend Simulation and the Machine
  Builder set their own.
- **Overlays** (grid, axes, planes, anchors). The app's setting, per part or assembly kind,
  persisted. The toolbar reads the value drawn.
- **Selection and hover.** Per document. `env_enter` clears the selection.
- **Undo scope and timeline / rollback position.** Per document (`Gui.fg`'s session). The
  Environments' edits go through the document's history (STANDARD §9).
- **Assembly hide, isolate and eyes; body hide.** Per document, inside `shell.fg`.
- **Dialogs over the view on a document switch.** `after_switch` drops the marking menu, the
  window box, the view cube menu, the close question and the mid-drag capture. Inspect's dialogs
  are per document.
- **Dock and panel visibility** (`column_shown`, `side_px`). The window's, deliberately: the
  layout stays as the user left it.
