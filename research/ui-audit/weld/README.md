# Weldments UI: section editing, double click, the cut list

Branch `claude/repo-review-mbdrlj-weld-ui`. The owner's three reports from testing weldments
(examples/weldments/table_frame.fg), each reproduced in `before/` and fixed in `after/`.
Shots: `before/` from main (native: a throwaway shot test on origin/main; web: the main build's
page), `after/` from this branch. Native shots: tests/weld_ui.rs under Mesa's lavapipe (`FORGE_UI_SHOTS=DIR`). Web shots:
web/tests/weld.cjs, the app's own frame read back (`?offscreen=WxH`), Chromium with SwiftShader
(`FORGE_WEB_SHOTS=DIR`).

## 1. The section was read-only in Parameters

`shared sec = "SHS 40x40x3"` is a string; Parameters only edited numbers (SetParam takes a number),
so the row showed its text greyed out with nothing to click, and no edit op could write it.

Fix:
- A new edit op, `SetParamText {param, text}`: the param's right side becomes the text, one
  expression (refused, typed, when it isn't one, reads a name bound below it, or the param is
  unknown). Undo/redo, the CLI (`fg edit F '{"op":"SetParamText",...}'`), MCP and forge-sync's
  rebase all take it as they take SetParam. reference.md and AGENTS.md list it.
- Parameters: a string that names a library section gets the standard-section picker: the
  family (SHS, RHS, CHS, L, UPE, IPE, FB, each with its standard on hover) and then its size, both
  dropdowns of the library's own list. A new family keeps the size's place in its list. Any other
  string is a text field (click, type, Enter). Unit column `text`; Nominal value shows the string;
  Consumed by names the statements that read it (`fr`), which was empty for strings.
- A sketched section isn't a param: it is edited in the member editor (2), as its region's
  reference.

## 2. Double click opened nothing on the frame or a member

The browser's double click opened a feature's dialog only for a row whose key is a statement
(`foot`, `brace`); `fr` (a group row with no feature of its own) and `fr[2]` (an instance) fell
through, and the generic dialog can't hold `members(.., rank: [..])` or a section read from a
param anyway ("members has no dialog in the app yet"). In the view, a double click did nothing for
any feature.

Fix:
- A Structural Members editor (`weld_ui::WeldEdit`), where tool dialogs stand (over the browser):
  the section (the same picker; a section from a param edits the param, with a note saying so; a
  sketched one its region), Corners (Miter/Butt) and Align as dropdowns, the member's cut (section,
  length, overall, start and end cuts, with units), and its end treatments (end caps, corner
  plates, end trims on it), each with Edit… opening its own dialog. Every change is one op
  (SetArg on the statement, SetParamText on the param), applied at once, undoable.
- Double click on the `fr` row (every member) or a member row (that member) opens it; Edit
  Feature in their right-click menus too. End caps and corner plates keep their own dialogs.
- In the view, a double click on a member, an end cap, a corner plate or an end trim opens its
  editor: the click's face (or, for an edge, the face of it nearest the click) is found in the
  build's role faces (`fr[2].faces`, `foot.faces`). Tube members are mostly edges on screen and
  those edges have no stable name, so this goes by the face, not the name. Other features keep
  the view's double click as it was (a click, then another): their double click is the browser's.
- Esc closes the editor.

## 3. The cut list clipped its names and its last plate

The table was an egui Grid in a both-ways ScrollArea: the Members column ran off the panel's
right edge (`fr[4], fr[5], fr[6],`), and the horizontal scroll bar sat over the last plate row
(`brace2`). Lengths had no units; plates were one run-on line each.

Fix:
- Every column is as wide as its widest cell (none is cut short; a test counts any that would
  be), the Members column takes the rest and wraps; numbers right-aligned; striped rows.
- Units on every length and area (`1160 mm`, `1569 mm²`, in the user's mm/in system); angles as
  `45°`; plate kinds in words (`End cap`).
- Plates are a table too (Plate, Kind, Thickness, Area, On).
- Vertical scrolling only, with the scroll bar's width kept clear; the panel stays on screen.
- Too narrow for the table (480 px), each row is a card (`2 × SHS 40x40x3  560 mm`, then Overall,
  Ends, Members, each wrapping).

## The rest of the weldment UI, checked for the same kinds of problem

- Fixed here: Parameters' "Consumed by" was empty for a string param.
- Follow-ups (not changed here):
  - The Members tool dialog's section is one long dropdown of every designation (~150); it could
    take the family/size picker too.
  - A cut-list row isn't clickable; selecting its members in the browser and view would help.
  - In the view, double click opens an editor only for weldment items; other features open from
    the browser. Making it general changes how a double click on any face behaves today, so it's
    left as a decision for UX-LEAD.

## Tests (state-based waits, native and web)

- tests/weld_ui.rs: `the_section_is_picked_in_parameters_and_the_cut_list_follows` (size, then
  family, from the dropdowns; waits for the source and the rebuild; the cut list's sections
  follow; Undo takes it back), `a_double_click_opens_each_weldment_items_editor` (the `fr` row,
  a member row with its end treatments listed, the section and corners edited from the editor,
  an end treatment's Edit…, an end cap's and a corner plate's rows, a member in the view),
  `the_cut_list_shows_every_row_whole_at_1400` and `.._at_480` (every row's, member cell's and
  plate's place inside the panel, the last plate scrolled into sight, no cell cut short).
- web/tests/weld.cjs: the same four in the browser build.

## The shots

| Report | Before | After |
|---|---|---|
| 1 section read-only | before/native-params-1400.png, before/web-params-1400.png (`sec` grey, `ul`, nothing to click) | after/native-weld-4-params-section.png, after/web-weld-params-section.png |
| 2 double click | (nothing opens: no picture) | after/native-weld-5-member-editor.png, after/web-weld-member-editor.png |
| 3 cut list | before/native-cutlist-1400.png, before/native-cutlist-480.png, before/web-cutlist-1400.png, before/web-cutlist-480.png, before/native-weld-0-table-frame.png | after/native-weld-6-cutlist-1400.png, after/native-weld-6-cutlist-480.png, after/web-weld-cutlist-1400.png, after/web-weld-cutlist-480.png |

Differences between native and web: none in these screens.
