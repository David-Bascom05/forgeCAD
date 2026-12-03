# Branch and merge (gap 7e): design

Status: design, with its core built in PR C: the three-way merge of a Forge file
(`forge_lang::merge`) and the merge base (`forge_git::Repo::merge_base`). Branches in the app
(create, switch, merge, review) are the next step; this note is what they follow.

## What is there

- **History** (`interface/forge-history`): every save is a commit in the project's own `.git`,
  on the branch HEAD names. Versions are tagged saves. Restore writes an old file back.
- **forge-git** (`kernel/forge-git`) reads and writes objects, refs, the index and packs: refs by
  name, HEAD symbolic, commits with any number of parents. It has no merge base and no merge.
- **forge-sync** rebases one live op over others (a room's edits). It is not a history merge.

## What a merge of Forge files is

A `.fg` file is a list of top-level statements, and each statement has a key:
- `shared w`, `param top.r`: the param's name;
- `name = ...` and `sketch name(..) { .. }`: the feature's name;
- `ground(..)`, `expect ..`, `properties(..)` and any other unnamed line: its text.

A text merge by lines would join two edits of one sketch line by line, and could leave a sketch
with half of each. A merge by statements keeps each statement whole, so what it writes always
parses.

### `merge(base, ours, theirs)`

For each key, comparing its text in base, ours and theirs:

| base | ours | theirs | merged | conflict |
|---|---|---|---|---|
| x | x | x | x | |
| x | y | x | y | |
| x | x | z | z | |
| x | y | y | y | |
| x | y | z | y | **Both changed** (base, ours, theirs kept) |
| x | (gone) | x | (gone) | |
| x | x | (gone) | (gone) | |
| x | (gone) | z | z | **Removed and changed** |
| x | y | (gone) | y | **Changed and removed** |
| (none) | y | (none) | y | |
| (none) | y | z ≠ y | y | **Both added** |

- **Order:** ours, with each statement only theirs has placed after the statement it follows in
  theirs (at the end if that one is gone). Statement order matters: a feature reads only names
  made above it.
- **Comments** stay with the statement they head.
- **Then it is checked.** The merged text is run (with the file's folder, so its parts, `use`s
  and DXFs are found). A name one side removed and the other still reads is an error of the run.
  That error is reported as the conflict **Broken**, with the statements involved. The merge
  never writes a file that doesn't build without saying so.
- A conflict's statement is written as ours, so the file still builds while the person resolves
  it. Each resolution is a choice of ours, theirs or base for that statement.

### History

- `merge_base(a, b)`: the newest commit both reach, found by walking both parents' lists, the
  first common one by date order. Several equally good bases (criss-cross) take the newest; the
  merge then says so.
- **Merge `theirs` into the current branch:** for each `.fg` that both sides changed since the
  base, `merge(base, ours, theirs)`. A file only one side changed is taken from that side. A
  file both sides changed that isn't a `.fg` (a STEP, a DXF) is a conflict of the whole file,
  ours kept.
- With no conflict, it is one commit with two parents, saved like any group save. With
  conflicts, the merged files are written and the merge waits for review. Nothing is committed
  until every conflict is resolved.

## The app (next)

- **Versions tab › Branches:** the current branch, the others, New Branch (from the current
  save) and Switch. Switch is refused while the open documents have unsaved changes, or the
  working files differ from the branch's last save: no work is ever written over.
- **Merge into current…:** lists what each side changed, file by file. Each conflict is shown in
  the Compare view, solid and ghost, with its statement's three texts and Ours / Theirs / Base
  buttons. Commit Merge stays off, with its reason, until every conflict is resolved.
- **Agents:** MCP tools `branch`, `switch` and `merge` with the same refusals, so an agent's
  work can be a branch the person reviews before merging.

## What is built in PR C

- `forge_lang::merge::merge(base, ours, theirs, dir)`: the statement merge above, with its
  conflicts typed (BothChanged, RemovedChanged, ChangedRemoved, BothAdded, Broken). Tests:
  `interface/forge-lang/tests/merge.rs`.
- `forge_git::Repo::merge_base(a, b)`. Tests: `kernel/forge-git/tests/merge_base.rs`.
- `forgecad merge BASE OURS THEIRS [-o OUT] [--json]`: the merge as a command, shaped as git's
  merge driver (`merge.forge.driver = forgecad merge %O %A %B`). Test: `forge-cli/tests/files_cli.rs`.

Branches, switch, merge commits and the review UI are not built yet. That is the follow-up, and
this note is its design.
