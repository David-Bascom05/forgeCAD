# Queued CI runs cancelled for merge trains

The owner approved this on 2026-11-30 ("You are allowed to cancel ques runs"), under the master's
conditions:
- only QUEUED runs, never running ones;
- only `pull_request` runs whose head sha is a PR's current head that is already inside a pushed merge
  train (verified: the sha is an ancestor of the train branch), while that train's own run is queued or
  running;
- never a run on `main` or on a train branch (`claude/repo-review-mbdrlj-merge-*`);
- if a PR is bisected out of its train or the train is abandoned, that PR's workflows are re-run on its
  head (or a new push runs them) before it is judged.

The train runs the same workflows on the PR's commit merged with everything ahead of it, which is the
tree that lands, so each cancelled run was a strict subset of a train run still to come.

Queue depth: 234 queued before, 222 after (new runs kept arriving meanwhile).

| PR | head | run id | workflow | covering train |
|---|---|---|---|---|
| #85 | 803884a2f09f | 46370844599 | determinism | #102 |
| #85 | 803884a2f09f | 46370844695 | web | #102 |
| #85 | 803884a2f09f | 46370844650 | train_gates | #102 |
| #86 | 3627b4616da7 | 46389385298 | web | #102 |
| #86 | 3627b4616da7 | 46389385299 | train_gates | #102 |
| #87 | ec8bcbd7a402 | 46364271646 | web | #102 |
| #87 | ec8bcbd7a402 | 46364271863 | determinism | #102 |
| #84 | 052e67e956a0 | 46380556222 | web | #102 |
| #84 | 052e67e956a0 | 46380556195 | aeneas | #102 |
| #84 | 052e67e956a0 | 46380556064 | determinism | #102 |
| #84 | 052e67e956a0 | 46380556128 | train_gates | #102 |
| #88 | f2f4dbd6e77b | 46359920848 | web | #102 |
| #95 | 24e7eb7e83d8 | 46370081011 | train_gates | #102 |
| #95 | 24e7eb7e83d8 | 46370081014 | web | #102 |
| #92 | 9551105e1a3f | 46362912612 | web | #103 |
| #92 | 9551105e1a3f | 46362912806 | determinism | #103 |
| #106 | d28a0489153d | 46382309517 | web | #107 |
| #106 | d28a0489153d | 46382309329 | aeneas | #107 |
| #106 | d28a0489153d | 46382309323 | determinism | #107 |
| #106 | d28a0489153d | 46382309332 | train_gates | #107 |
| #91 | 7f3eabd5318e | 46360197219 | determinism | #107 |
| #111 | b1b5a5f328f9 | 46394070391 | aeneas | #112 |
| #111 | b1b5a5f328f9 | 46394070506 | determinism | #112 |
| #111 | b1b5a5f328f9 | 46394070371 | web | #112 |
| #111 | b1b5a5f328f9 | 46394070438 | train_gates | #112 |
