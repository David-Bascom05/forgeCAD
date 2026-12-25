# Handoff: BIG-RENDER

All done and merged: render/big-models (head adcd26bc: big-model frame-time harness, assembly restage hitch fix, occlusion/background kept across a restage) landed in main via train 8 (5c3af846); nothing unpushed, nothing open.
To re-check frame time on a model: `sh research/big-render/bench.sh OUT MODEL.step` and `sh research/big-render/app.sh MODEL.step` (see research/big-render/README.md; GPU numbers need a real GPU).
