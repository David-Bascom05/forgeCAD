# Handoff: IMPORT-SPEED

All my work is merged into main: import/speed-ks (dad66a8f), import/faces (54133466) and
import/mesh-floor (a23b19fd). That covers fast checked STEP reads, the slit fix, the far-face
refusal and its display path, and the mesher's chord floor. Nothing is unpushed and no PR of mine
is open.

- Left open: fix/undrawn-face (f7253c4d, not merged) was superseded by UX-LEAD's ux/undrawn-faces
  (not merged either). Drop it, or let whoever owns the undrawn-face UI decide.
- Next steps, traps and commands are in research/handoff/IMPORT-SPEED.md on main:
  - redo the mass pieces' parallel path within the 0.03% speed band;
  - the gap rule's tier-2 warning;
  - decoding STEP's \X2\ escapes as its own differential;
  - the corpus and identity tooling.
