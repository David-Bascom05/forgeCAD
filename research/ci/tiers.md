# CI in two tiers, for a small runner budget

The repository runs on GitHub's free plan: a handful of runners at once. With every check on every
push to every pull request, a push queued about 40 jobs (~210 runner-minutes), and nothing merged
for hours. The owner said: "I'm just on a free plan I don't get many runners. If we have not merged one
god damn thing for hours that is the agents problem not mine. ... do what's best". So the checks now run
in two tiers. No check is dropped: each runs on the exact tree that lands, once per merge train
instead of once per push.

## Smoke tier: every push to a single pull request
- clippy.yml: the root workspace (every crate, every target) and forge-render, `-D warnings`
- data-guard, model-licences, removed-checks: the repository guards
- train-gates' pre-verify on what the diff reaches (tools/preverify/affected.py): `guards` (with
  review_guard), `hidden` (forge-model's hidden-inputs test), `clippy` (the selected packages, and
  forge-render's wasm32 lib) and `native` (the selected packages' tests)
- fmt, once #81 adds it

This is roughly 30 runner-minutes, most of it `native`. It's there to give a PR's owner a fast
first answer. It isn't what decides landing.

## Full tier: merge trains, main, merge groups, schedules and manual runs
Every check: web (cli, parity, wasm, clippy, gpu, browser), wasm, determinism, the Lean and Aeneas
workflows (aeneas, forge-bool-*, forge-cam, forge-curved, forge-exact, forge-machine, ieee754, lean,
lean-mesh-files, sheet-lean), node-mutation, poly4-oracle, and train-gates' full matrix (adding `wasm`
and the speed `gate`) with the geometry reference.

A job is in the full tier when its `if:` includes
`github.event_name != 'pull_request' || startsWith(github.head_ref, 'claude/repo-review-mbdrlj-merge-')`.
On a single pull request those jobs are skipped: they use no runner, and their run shows as skipped.

## The rule that keeps this safe
**Nothing reaches main except through a merge train whose full tier is green on its head.** A train
branch is main plus the PRs it lands, merged `--no-ff`. Its pull request tests exactly that tree.
Trains are stacked, so each one contains the one before, and landing them in order puts on main the
very trees that were tested. A single PR's green smoke tier is not enough to merge it. Hand it to the
merge manager, who puts it in a train.

## Dry run
For any PR, the set of checks run on the tree that lands is unchanged: the full tier runs on its train,
which contains it. On a PR's own pushes, the heavy workflows are skipped.
