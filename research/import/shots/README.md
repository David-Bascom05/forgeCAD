# File > Import: review shots

The app's File > Import… on a small two-body FreeCAD document made by the tests: Bracket (as
forge-import's `linked_plate`: a spreadsheet's `t`, a slot cut `t / 2` from the top face, a boss
of a named diameter `t - 2`, labels on everything; it translates with 7 linked params) and Cover
(refused at a pocket "up to a face"). Native and in the browser at 1400×860, 1600×1000 and
1024×700 (STANDARD §10, §11):

1. `*-1-file-menu`: the File menu, Import… under Open….
2. `*-2-bodies`: the Import dialog: each body ticked (label, FreeCAD name, feature count), where
   the part files go, Open after import; the keyboard on Import.
3. `*-3-loading`: Cover unticked, Import pressed: the spinner where the report will be, the rest
   of the window live.
4. `*-4-report`: the report over the opened part: bodies, features translated, linked params.
5. `*-5-browser-labels`: the opened part's browser: each imported feature's row shows its
   FreeCAD Label (its Name and Forge id on hover), from the importer's `# FreeCAD id = Name
   "Label"` comments.
6. `*-6-parameters`: Manage > Parameters: the linked dimensions as shared params (`t_`,
   `dims_b2`) and the params that read them (`slot_cut.d = t_ / 2`); editing `t_` rebuilds every
   reader (the tests check it).
7. `*-7-report-refused`: both bodies (in the page through File > Open): Cover not translated,
   in the importer's words with what would work (the raw `Type = 3` on hover), and what to do
   about its unsaved translated feature. The folder shows by its name, its path on hover.

Made by:

    FORGE_UI_SHOTS=research/import/shots cargo test --test import      (interface/forge-render)
    FORGE_WEB_SHOTS=research/import/shots node web/tests/import_fcstd.cjs OUT

Where native and the page differ (the platform forces it):

- The file is picked with the system's file dialog natively; in the page with the page's own
  picker (a small dialog with a file input, as File > Open's "From this computer").
- Natively the part files go to the FreeCAD file's own folder, or one chosen with Choose…; in the
  page to the project's folder, which can't be changed (no Choose…). The native 7 shows the
  page's variant (the project's folder), as its test imports the way a page does.
- In the page the tab strip also holds the example part the page opened first; its 7 follows an
  edit of `t_`, so its tab says unsaved.
