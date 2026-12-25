# Handoff: TOOLPATH-RESEARCH (2026-12-25)

**What I did.** Research only (no kernel code), for CAM toolpath quality:
- notes on roughing and linking, feeds and speeds, and surface finish;
- a Fusion benchmark with a 69-item testable checklist;
- gap tables across the Fusion toolpath set;
- open-source oracles;
- public benchmark datasets (parts and G-code);
- head-to-head CAM comparison studies;
- the Fusion 360 Gallery fetch script and its CI licence guard.

I also answered design questions from TOOLPATH-QUALITY on its adaptive clearing (peel passes,
links through cleared area).

**Branches.**
- `tools/data-guard` @01ae693f: **merged** into main (`tools/fetch-fusion-gallery.sh`,
  `tools/ci/no-fusion-gallery.py`, `.github/workflows/data-guard.yml`, `/.cache/` in .gitignore).
- `research/toolpath-quality-clean` @321109c3: **not merged**, no PR. One commit off main d20dddfa
  with 11 notes under `research/cam/toolpath-quality/` and `research/cam/benchmarks/`. It was
  handed to TRAIN-CONDUCTOR for a merge train. This is the branch to land.
- `research/toolpath-quality` @368c58e1: the old working branch. **Never merge it**: its history
  holds material David ruled out of the repo. Delete it only if David says so.

**Where I stopped.** Everything is pushed; nothing is unfinished locally.

**Next step.** Land `research/toolpath-quality-clean` through a train. It needs a rebase or merge
onto current main if it conflicts; it touches only new files.

**Traps.**
- David's standing rule: nothing about other people's patents goes in the repo (notes, comments,
  docs or commit messages). Describe algorithms by what they do and why they are good
  engineering.
- Fusion 360 Gallery data is fetch-only and never committed; the data-guard CI enforces it.

**Commands.**
- `git fetch origin research/toolpath-quality-clean`
- `python3 -I tools/ci/no-fusion-gallery.py`
- `tools/fetch-fusion-gallery.sh segmentation-step`
