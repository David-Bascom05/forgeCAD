#!/bin/sh
# The simulation exports' outside check: a venv outside the repo with lxml (the SDF schema). Test
# only; nothing in the workspace depends on it. forge-urdf's SDF and MJCF tests run check.py with
# $VENV/bin/python when it is there (FORGECAD_SIMCHECK_VENV, or this default), else the MJCF half
# with python3 alone. gz and the mujoco module, when installed, are further oracles, never linked.
set -e
VENV=${VENV:-${FORGECAD_SIMCHECK_VENV:-$HOME/.local/share/forgecad-simcheck/venv}}
[ -x "$VENV/bin/python" ] || "${PYTHON:-python3}" -m venv "$VENV"
# pinned: everyone judges the files with the same reader
"$VENV/bin/pip" install -q lxml==6.1.3
"$VENV/bin/python" -c "import lxml; print('lxml', lxml.__version__, 'in', '$VENV')"
