# Handoff: MACHINE-LIB B (industrial machines, then post dialects), 2026-12-25

Done and on main:
- Machine library, worker B: 88 real machines from openly published specs (DMG MORI, Mazak, Okuma,
  DN Solutions, Hyundai WIA, Makino, Brother, FANUC Robodrill, Hermle, Matsuura, Kitamura, Romi,
  Bridgeport, Spinner), one TOML per vendor in kernel/forge-machine/data/machines/, per-value
  [[machine.cite]], stand-in bodies in parts/<vendor>/<machine>/. Branch machines/industrial-b
  (head d33a95b2) is merged. Notes: research/cam/machines/vendors-b.md; format gaps B1-B13 in
  research/cam/machines/FORMAT-GAPS.md; spec research and generator in research/cam/machines/b/.
- Post dialects: siemens (ISO mode), heidenhain (TNC 640 ISO), pathpilot, mach3, mach4,
  centroid-cnc12, masso in kernel/forge-post/data/ (every code cited); brother, mazak-eia,
  okuma-osp, syntec refused as Unavailable (no open manual: research/cam/posts/BLOCKED.md).
  forge-machine's shell (gcode.rs Lex/lex_rewrite, pct_block) reads them; L6 test green on all
  dialects. The content is on main (landed through other commits); branch posts/dialects
  (head b6a6ece4) is not an ancestor of main and can be deleted once someone confirms.

Not done (next step if wanted): per-dialect sample jobs on real library machines (heidenhain on a
Hermle, siemens on the Romi DCM 620-5X); mill-turn / twin-spindle machines (need format B12 and
a sub-spindle travel the makers publish). Open ledger rows: H.post-dialects
(verify/forge-cam/RESUME.md) and the dialect shell (verify/forge-machine/README.md): tested, not
in Lean.

Traps: machine data must be openly published, no sign-ups or third-party manual mirrors (David);
unknown rapids are HIGH stand-ins so t_min stays a lower bound (coordinator); new .fg parts need
the sweep-diff digest regenerated (needs `lake build sweep-ref` in verify/forge-exact first):
cargo run --release -p forge-exact-fuzz --bin sweep-diff -- --seeds 200 --tapers 300 --lofts 100 --digest verify/forge-exact/fuzz/tests/sweep-diff.digest
Tests: cargo test -p forge-machine -p forge-machine-lang -p forge-post
