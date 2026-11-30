# File > Import: review shots

The app's File > Import… on a small two-body FreeCAD document made by the tests (Bracket, which
translates, and Cover, refused at a pocket "up to a face"), native and in the browser at
1400×860, 1600×1000 and 1024×700 (STANDARD §10, §11):

1. `*-1-file-menu`: the File menu, Import… under Open….
2. `*-2-bodies`: the Import dialog: each body ticked (label, FreeCAD name, feature count), where
   the part files go, Open after import; the keyboard on Import.
3. `*-3-loading`: Cover unticked, Import pressed: the spinner where the report will be, the rest
   of the window live.
4. `*-4-report`: the report, and Bracket's part file opened and built.
5. `native-1400x860-5-report-refused`: both bodies: Cover not translated, and why.

Made by:

    FORGE_UI_SHOTS=research/import/shots cargo test --test import      (interface/forge-render)
    FORGE_WEB_SHOTS=research/import/shots node web/tests/import_fcstd.cjs OUT

Where native and the page differ (the platform forces it):

- The file is picked with the system's file dialog natively; in the page with the page's own
  picker (a small dialog with a file input, as File > Open's "From this computer").
- Natively the part files go to the FreeCAD file's own folder, or one chosen with Choose…; in the
  page to the project's folder, which can't be changed (no Choose…).
- In the page the report's tab strip also holds the example part the page opened first.
