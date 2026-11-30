# Configurations and part families (gap 2e)

## What was asked

A part family in one file: rows of values over the part's params, one chosen per build, per
occurrence in an assembly (its own BOM line), from the CLI, and in the app.

## Design as built

```
shared size = configs(default: "small",
  small: {L: 40, W: 20, t: 4},
  large: {L: 80, W: 40, t: 6})
shared L = size.L
shared W = size.W
```

- `configs(default: ROW, ROW: MAP, ..)` is a built-in (the `wired` family, like `scale`). It
  evaluates to the chosen row, a keyed map, so the part reads its values with the members maps
  already have. Rows have the same keys; a row named twice, rows of different keys or a second
  table are `Configs`; an unknown default is `UnknownConfig`, with the rows.
- **Choosing a row is a text edit**: `configs::choose(src, row)` writes the row's name in
  `default:`. `fg run/check --config ROW`, `forgecad build/check --config ROW` (and the MCP
  tools' `config` argument) and an assembly's `part(F, config: "large")` all choose this way, as
  `with:` sets params by rewriting the placed file's text. So a document means what its text
  says, the evaluator is unchanged, and every existing proof about evaluation still holds.
- In an assembly a configuration is `Variant::Config(row)`, keyed `F|config:ROW`: a part of its
  own, its own BOM line. A missing row is the occurrence's `PartFile` error (`NoConfig`, with the
  rows). `config:` with `with:` is `NotWith`: give those params in the row.
- `query F configs` lists the rows, each row's values and the one built (`Props::configs`,
  carried to `Run::props`).

## Model states (Simplify's needs, one mechanism)

A row carries a state through reserved keys (`configs::STATE_KEYS`):

- `suppress: ["id", ..]`: when the row is built, those statements are out, with every later
  statement reading what they bind (the Suppress op's closure, applied as the evaluator goes:
  `configs::skips`). Statements before the table are not affected.
- `instances: {occ: "suppressed" | "hidden"}` in an assembly: suppressed is the occurrence's
  `suppressed: true`; hidden is listed (`Table::hidden`) for a view and for Simplify's `exclude`.
- `--state NAME` is `--config NAME`; `"F.fg#NAME"` splits with `configs::source`, and the source
  is read as `choose(text, NAME)`, so a digest of that text changes with the state.
- `configs::choose_op(src, row)` is the choice as a typed op (`SetParamText` on a shared table,
  `SetArg` on an assigned one): the Parameters dialog's Configuration picker sends it.

## Why not the block in PLAN.md

PLAN.md sketched a `configs NAME { .. }` block with a column header. The grammar is LL(1) and
its tables are proved in Lean (`LL1.Impl`); a new block keyword means regenerating them, and the
keyed-map literal already writes a table row. The built-in adds one name, proved conservative
(`Extension.configs_conservative`, `configs_not_keyword`), and no syntax.

## Not yet

- The app: the dropdown on an occurrence (the Parameters dialog has one).
- A family table as CSV: comes with the BOM export's CSV writer (PR B).
- Editing a row's value with `SetParam` (the values are literals inside the call, not params):
  for now an edit of the text; a `SetConfigValue` op would follow `SetArg`.
