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

Rounds:
1. 14:45: 25 runs on heads inside trains. Queue 234 → 222.
2. ~16:20: 121 runs on the merge manager's own CI/fix PRs (#97, #100, #101, #104, #114, #116–#125,
   #127, #128), every head verified inside train 2 or 4. An earlier filter skipped these, because their
   branches share the train prefix (`claude/repo-review-mbdrlj-merge-`). Train branches are now matched
   only as `merge-<number>`.
3. Then 32 runs: #111 (inside train 5), and the heads of PRs that each merge main and push once after
   the trains land (#89, #90, #93, #94, #96, #99, #105, #108, #109, #110, #113, #115). That push supersedes
   these runs; the same concurrency group would cancel them then.
Queue after round 3: 123 queued, down from 226 before round 2.

| PR | head | run id | workflow | covered by / reason |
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
| #97 | 06bbdd8e613e | 46371904625 | web | #102 |
| #100 | f91912565cc7 | 46373281636 | web | #102 |
| #100 | f91912565cc7 | 46373281683 | train_gates | #102 |
| #101 | 763b388cb7e3 | 46372964775 | web | #102 |
| #114 | d1301be08881 | 46408948128 | web | #102 |
| #114 | d1301be08881 | 46408948155 | train_gates | #102 |
| #128 | fffa5aad0aad | 46444742794 | wasm | #102 |
| #128 | fffa5aad0aad | 46444742922 | aeneas | #102 |
| #128 | fffa5aad0aad | 46444742998 | model-licences | #102 |
| #128 | fffa5aad0aad | 46444742929 | web | #102 |
| #128 | fffa5aad0aad | 46444742759 | sheet-lean | #102 |
| #128 | fffa5aad0aad | 46444742596 | forge-bool-core-proof | #102 |
| #128 | fffa5aad0aad | 46444742883 | ieee754 | #102 |
| #128 | fffa5aad0aad | 46444742531 | determinism | #102 |
| #128 | fffa5aad0aad | 46444742973 | forge-bool-proof | #102 |
| #128 | fffa5aad0aad | 46444742825 | forge-machine | #102 |
| #128 | fffa5aad0aad | 46444742841 | removed-checks | #102 |
| #128 | fffa5aad0aad | 46444743013 | data-guard | #102 |
| #128 | fffa5aad0aad | 46444742706 | lean | #102 |
| #128 | fffa5aad0aad | 46444742902 | poly4-oracle | #102 |
| #128 | fffa5aad0aad | 46444742520 | clippy | #102 |
| #128 | fffa5aad0aad | 46444742867 | lean-mesh-files | #102 |
| #128 | fffa5aad0aad | 46444743170 | forge-curved | #102 |
| #128 | fffa5aad0aad | 46444742725 | node-mutation | #102 |
| #128 | fffa5aad0aad | 46444742824 | forge-bool-fallback | #102 |
| #128 | fffa5aad0aad | 46444742699 | forge-exact | #102 |
| #128 | fffa5aad0aad | 46444742761 | forge-cam | #102 |
| #128 | fffa5aad0aad | 46444742591 | train_gates | #102 |
| #127 | 704ba05d7a10 | 46444678951 | forge-cam | #102 |
| #127 | 704ba05d7a10 | 46444679131 | poly4-oracle | #102 |
| #127 | 704ba05d7a10 | 46444679029 | data-guard | #102 |
| #127 | 704ba05d7a10 | 46444679210 | wasm | #102 |
| #127 | 704ba05d7a10 | 46444679017 | forge-exact | #102 |
| #127 | 704ba05d7a10 | 46444679062 | aeneas | #102 |
| #127 | 704ba05d7a10 | 46444679457 | removed-checks | #102 |
| #127 | 704ba05d7a10 | 46444679095 | clippy | #102 |
| #127 | 704ba05d7a10 | 46444679026 | lean | #102 |
| #127 | 704ba05d7a10 | 46444679378 | train_gates | #102 |
| #127 | 704ba05d7a10 | 46444679145 | web | #102 |
| #127 | 704ba05d7a10 | 46444679150 | model-licences | #102 |
| #127 | 704ba05d7a10 | 46444678977 | determinism | #102 |
| #104 | f213804ebdab | 46375427525 | web | #107 |
| #116 | b77b3d85e942 | 46421511758 | web | #107 |
| #117 | d3ffe8ed3354 | 46428926015 | train_gates | #107 |
| #117 | d3ffe8ed3354 | 46428926093 | web | #107 |
| #117 | d3ffe8ed3354 | 46428926089 | determinism | #107 |
| #118 | cbe558d796c9 | 46430038362 | web | #107 |
| #118 | cbe558d796c9 | 46430040238 | wasm | #107 |
| #118 | cbe558d796c9 | 46430038438 | aeneas | #107 |
| #118 | cbe558d796c9 | 46430038679 | removed-checks | #107 |
| #118 | cbe558d796c9 | 46430039088 | train_gates | #107 |
| #118 | cbe558d796c9 | 46430038978 | model-licences | #107 |
| #118 | cbe558d796c9 | 46430038839 | clippy | #107 |
| #119 | 37da4f7f99d8 | 46430053327 | forge-cam | #107 |
| #119 | 37da4f7f99d8 | 46430053008 | clippy | #107 |
| #119 | 37da4f7f99d8 | 46430052970 | removed-checks | #107 |
| #119 | 37da4f7f99d8 | 46430053010 | train_gates | #107 |
| #119 | 37da4f7f99d8 | 46430052862 | data-guard | #107 |
| #119 | 37da4f7f99d8 | 46430052854 | web | #107 |
| #119 | 37da4f7f99d8 | 46430053443 | wasm | #107 |
| #119 | 37da4f7f99d8 | 46430053632 | model-licences | #107 |
| #120 | 450fce9b2170 | 46430072684 | clippy | #107 |
| #120 | 450fce9b2170 | 46430068902 | model-licences | #107 |
| #120 | 450fce9b2170 | 46430069114 | train_gates | #107 |
| #120 | 450fce9b2170 | 46430068596 | web | #107 |
| #120 | 450fce9b2170 | 46430069129 | wasm | #107 |
| #120 | 450fce9b2170 | 46430068448 | forge-machine | #107 |
| #120 | 450fce9b2170 | 46430068362 | removed-checks | #107 |
| #120 | 450fce9b2170 | 46430068600 | data-guard | #107 |
| #121 | a61105f23487 | 46430083516 | train_gates | #107 |
| #121 | a61105f23487 | 46430080468 | model-licences | #107 |
| #121 | a61105f23487 | 46430080384 | clippy | #107 |
| #121 | a61105f23487 | 46430080867 | ieee754 | #107 |
| #121 | a61105f23487 | 46430080541 | data-guard | #107 |
| #121 | a61105f23487 | 46430080495 | wasm | #107 |
| #121 | a61105f23487 | 46430080833 | removed-checks | #107 |
| #121 | a61105f23487 | 46430081027 | web | #107 |
| #122 | 12d9a05f11a9 | 46430089153 | web | #107 |
| #122 | 12d9a05f11a9 | 46430089383 | data-guard | #107 |
| #122 | 12d9a05f11a9 | 46430089941 | removed-checks | #107 |
| #122 | 12d9a05f11a9 | 46430088865 | lean | #107 |
| #122 | 12d9a05f11a9 | 46430088803 | wasm | #107 |
| #122 | 12d9a05f11a9 | 46430088783 | clippy | #107 |
| #122 | 12d9a05f11a9 | 46430088797 | train_gates | #107 |
| #122 | 12d9a05f11a9 | 46430088779 | model-licences | #107 |
| #123 | 632ef7542114 | 46430102153 | clippy | #107 |
| #123 | 632ef7542114 | 46430102049 | removed-checks | #107 |
| #123 | 632ef7542114 | 46430102147 | wasm | #107 |
| #123 | 632ef7542114 | 46430102015 | train_gates | #107 |
| #123 | 632ef7542114 | 46430102636 | data-guard | #107 |
| #123 | 632ef7542114 | 46430102076 | model-licences | #107 |
| #123 | 632ef7542114 | 46430102012 | web | #107 |
| #123 | 632ef7542114 | 46430102373 | node-mutation | #107 |
| #124 | 4360c2c190dd | 46430117354 | sheet-lean | #107 |
| #124 | 4360c2c190dd | 46430117591 | clippy | #107 |
| #124 | 4360c2c190dd | 46430117269 | removed-checks | #107 |
| #124 | 4360c2c190dd | 46430116799 | model-licences | #107 |
| #124 | 4360c2c190dd | 46430116667 | data-guard | #107 |
| #124 | 4360c2c190dd | 46430116762 | web | #107 |
| #124 | 4360c2c190dd | 46430117059 | train_gates | #107 |
| #125 | 0cc663b5d758 | 46430516275 | removed-checks | #107 |
| #125 | 0cc663b5d758 | 46430516194 | data-guard | #107 |
| #125 | 0cc663b5d758 | 46430516841 | sheet-lean | #107 |
| #125 | 0cc663b5d758 | 46430516675 | forge-curved | #107 |
| #125 | 0cc663b5d758 | 46430516774 | poly4-oracle | #107 |
| #125 | 0cc663b5d758 | 46430516132 | lean-mesh-files | #107 |
| #125 | 0cc663b5d758 | 46430516761 | web | #107 |
| #125 | 0cc663b5d758 | 46430516739 | forge-cam | #107 |
| #125 | 0cc663b5d758 | 46430516898 | forge-bool-core-proof | #107 |
| #125 | 0cc663b5d758 | 46430516632 | forge-exact | #107 |
| #125 | 0cc663b5d758 | 46430516776 | node-mutation | #107 |
| #125 | 0cc663b5d758 | 46430516757 | forge-machine | #107 |
| #125 | 0cc663b5d758 | 46430516828 | forge-bool-fallback | #107 |
| #125 | 0cc663b5d758 | 46430516666 | aeneas | #107 |
| #125 | 0cc663b5d758 | 46430516162 | wasm | #107 |
| #125 | 0cc663b5d758 | 46430516068 | model-licences | #107 |
| #125 | 0cc663b5d758 | 46430516606 | lean | #107 |
| #125 | 0cc663b5d758 | 46430516524 | clippy | #107 |
| #125 | 0cc663b5d758 | 46430516742 | train_gates | #107 |
| #125 | 0cc663b5d758 | 46430516629 | ieee754 | #107 |
| #125 | 0cc663b5d758 | 46430516725 | determinism | #107 |
| #111 | b1b5a5f328f9 | 46394070438 | train_gates | #112 (train 5) |
| #111 | b1b5a5f328f9 | 46394070371 | web | #112 (train 5) |
| #89 | 6c500ba330be | 46400237489 | web | superseded by its merge-main push after #96 |
| #89 | 6c500ba330be | 46400237350 | aeneas | superseded by its merge-main push after #96 |
| #89 | 6c500ba330be | 46400237294 | train_gates | superseded by its merge-main push after #96 |
| #89 | 6c500ba330be | 46400237319 | determinism | superseded by its merge-main push after #96 |
| #90 | 99b1ae432b41 | 46374407965 | web | superseded by its merge-main push after train 1 |
| #93 | 094edcfb4e07 | 46398118252 | aeneas | superseded by its merge-main push after trains 1-2 |
| #93 | 094edcfb4e07 | 46398118335 | determinism | superseded by its merge-main push after trains 1-2 |
| #93 | 094edcfb4e07 | 46398118225 | train_gates | superseded by its merge-main push after trains 1-2 |
| #94 | 63f900002e5a | 46399850330 | train_gates | superseded by its merge-main push after trains 2-4 |
| #94 | 63f900002e5a | 46399850167 | web | superseded by its merge-main push after trains 2-4 |
| #94 | 63f900002e5a | 46399850303 | determinism | superseded by its merge-main push after trains 2-4 |
| #94 | 63f900002e5a | 46399850314 | aeneas | superseded by its merge-main push after trains 2-4 |
| #94 | 63f900002e5a | 46399850400 | fea_verify | superseded by its merge-main push after trains 2-4 |
| #96 | 1ba2b21d538e | 46371242547 | determinism | superseded by its merge-main push after train 2 |
| #96 | 1ba2b21d538e | 46371242482 | web | superseded by its merge-main push after train 2 |
| #99 | 9db1ce94b8f9 | 46380028931 | determinism | superseded by its merge-main push after trains 1-2 |
| #99 | 9db1ce94b8f9 | 46380029245 | train_gates | superseded by its merge-main push after trains 1-2 |
| #99 | 9db1ce94b8f9 | 46380028967 | web | superseded by its merge-main push after trains 1-2 |
| #109 | 1d5e3021e6da | 46393268655 | aeneas | superseded by its merge-main push after train 2 |
| #109 | 1d5e3021e6da | 46393268845 | determinism | superseded by its merge-main push after train 2 |
| #109 | 1d5e3021e6da | 46393268597 | web | superseded by its merge-main push after train 2 |
| #110 | 163ff3fb9aed | 46399868686 | web | superseded by #94's merge-up |
| #113 | b6788c941e13 | 46409199277 | web | superseded by #94's merge-up |
| #115 | 53c69cd35fb7 | 46418212300 | determinism | superseded by #94's merge-up |
| #115 | 53c69cd35fb7 | 46418211999 | aeneas | superseded by #94's merge-up |
| #115 | 53c69cd35fb7 | 46418212200 | web | superseded by #94's merge-up |
| #108 | fb53a8f806a3 | 46383369578 | determinism | superseded by #93's merge-up |
| #108 | fb53a8f806a3 | 46383369500 | web | superseded by #93's merge-up |
| #105 | ec21d7293199 | 46377527179 | determinism | superseded by its fmt re-run after #81 |
| #105 | ec21d7293199 | 46377527137 | web | superseded by its fmt re-run after #81 |
