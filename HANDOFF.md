# Handoff: FEA-RESEARCH

- Done: a research-only report, `research/fea/prior-art.md`, on branch `research/fea` (head 6b9a7febe, one commit on db5c0759d, pushed, no PR, not merged). It covers the FEA landscape, feature tiers, validation suites and their licensing, what the repo already has, a difficulty ranking, and a phased plan. A summary was sent to the coordinator. Nothing is unpushed; no work is in progress.
- Next step: the owner decides whether to merge it. main has since gained FEA code (mesher, results), so the report's section 4 ("what we already have", at db5c075) is out of date. Refresh it before merging (`git diff db5c0759d origin/main --stat -- kernel`). Trap: docs only; no active-patent text may go in the repo.
