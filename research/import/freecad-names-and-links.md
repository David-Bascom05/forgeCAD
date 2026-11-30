# FreeCAD import: names from labels, linked parameters (2026-11-30)

`forgecad import FILE.FCStd` (and the app's File › Import…, which runs the same
`forge_import::fcstd::import`) now names each feature and sketch after its FreeCAD Label and writes
the numbers FreeCAD relates as Forge params that relate them the same way.

## Names

- Id = the object's Label, else its Name, else its kind; lower_snake (`BaseFlange` →
  `base_flange`, `Pad001` → `pad001`); a keyword or built-in takes a `_` (`Sketch` → `sketch_`,
  `Fillet` → `fillet_`); a repeat takes a count (`boss_2`). A feature's extra regions are
  `pad_2`, `pad_3`, their sketches `sketch_2`.
- A comment above each feature's statements maps ids to FreeCAD Name and Label:
  `# FreeCAD base_flange = Pad "BaseFlange", plate_outline = Sketch "Plate outline"`; `--json`
  lists them (`names`). The same file always gives the same bytes.

## Linked parameters

What FreeCAD relates, the part file relates; nothing else.

| relation in the file | written as |
|---|---|
| ExpressionEngine binding of a feature property (`Pad.Length = Spreadsheet.t / 2`) | the param as a Forge expression (`param pad.d = t_ / 2`) |
| what an expression reads: a spreadsheet cell or alias, a sketch constraint, another object's property | one `shared` param, named after the alias or constraint (`shared di = 65`), a cell's formula carried over (`shared dims_b2 = t_ * 2`) |
| a sketch attached to an extrude's far face | `param sketch001.d = sketch.d + pad.d` (with its attachment offset, linked where an expression sets it) |
| a whole circle's radius/diameter constraint, named or driven | a sketch param named after the constraint (`boss_d`, `boss_d_r = boss_d / 2`) |
| one feature's several regions | the later regions read the first's (`pocket_2.d = pocket.d`) |

- Units: FreeCAD's quantities (mm, in, ft, °, rad …) in Forge's dimensions; a plain number reads
  as mm or degrees where FreeCAD reads it so (`* 1mm`, `* 1deg`), trig of a plain number in degrees.
- Kept as a number, with a warning naming the expression: a function Forge lacks
  (`floor(..)`), a unit it has no word for, or a value that disagrees with FreeCAD's stored one
  (FreeCAD stored a recompute the sheet no longer gives).
- Not linked: sketch constraints other than a whole circle's radius or diameter (the importer
  writes a sketch's solved points, not its constraints); placements set by expressions other
  than an attachment's z offset.
- Equal numbers FreeCAD does not relate stay apart and are reported as `hints`.
- A body whose links would not build is translated again with every number as it is (none in the
  corpus now).

## Corpus

The FreeCAD library's 245 files with fillets (research/fillets/oracle/freecad/fc_files.txt, sha1
checked against map.tsv), staged outside the repo; `forgecad import --json` before (main at
51b35d07) and after; every part file built with `forgecad build --json` by its own build.

| | before | after |
|---|---:|---:|
| bodies | 677 | 677 |
| translated / stopped / untranslated | 595 / 30 / 52 | 595 / 30 / 52 (each body the same) |
| features in translated bodies | 2497 | 2497 |
| features translated, all bodies | (not reported) | 2812 |
| params linked | 0 | 947 in 170 bodies |
| — expressions (ExpressionEngine, cells, constraints) | 0 | 294 |
| — sketches on a face | 0 | 159 |
| — regions of one feature | 0 | 493 |
| — read by another expression | 0 | 1 |
| warnings (an expression kept as its value) | — | 49 |
| coincidence hints | — | 221 |
| part files with identical volume, area, faces, edges, bodies, validity, centroid, bbox | — | 625 of 625 |
| lints in the built part files | 0 | 0 |
