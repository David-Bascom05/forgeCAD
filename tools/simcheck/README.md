# simcheck: the SDF and MJCF exports' outside check

The schemas the exports are judged against, as their makers publish them, and `check.py`, which
runs them. This is test tooling: nothing ForgeCAD builds or ships reads these files.

- `sdf-1.6/*.xsd`: SDFormat 1.6's XML Schema, as published at http://sdformat.org/schemas/
  (generated from the sdformat project's descriptions). Apache-2.0: `LICENSE-sdformat.txt`.
  sdformat.org publishes no schema for later versions, so the SDF export writes 1.6. Gazebo,
  classic and current, reads it; sdformat converts it up.
- `mujoco/XMLschema.rst`: MuJoCo's published XML schema (the documentation's generated tree of
  every element, where it may appear and its attributes), from the MuJoCo repository's
  `doc/XMLschema.rst`. Apache-2.0: `LICENSE-mujoco.txt`. MuJoCo publishes no XSD; `check.py`
  reads this tree.

```
tools/simcheck/setup.sh                    # a venv with lxml, outside the repo
python3 tools/simcheck/check.py sdf  F.sdf ..
python3 tools/simcheck/check.py mjcf F.xml ..
```

`gz sdf -k` and MuJoCo's own loader (`import mujoco`) are used too when they are installed. They
are outside oracles only, run as a process or a module, and never linked.
