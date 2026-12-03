#!/bin/sh
# opencount.sh CHECKOUT NAME [OUT]: build benchparts from CHECKOUT at the gate's fixed source path
# (/tmp/forge-gate-src, x86-64-v2, CARGO_TARGET_DIR /home/user/tgt-NAME), then count the three
# electronics `open` lines exactly as tools/speed/gate.sh does. With OUT, also keep each line's
# callgrind profile as OUT.<line>.cg (for callgrind_annotate).
set -e
co=$(cd "$1" && pwd); name=$2; out=${3:-}
src=/tmp/forge-gate-src
export RUSTFLAGS="-C target-cpu=x86-64-v2" CARGO_TARGET_DIR=/home/user/tgt-$name
export CARGO_INCREMENTAL=0
mkdir -p "$src"
(cd "$co" && git ls-files -co --exclude-standard -z | python3 -I tools/speed/srcsync.py "$src")
(cd "$src" && cargo build -q --release -p forge-lang --example benchparts)
gd=$(mktemp -d /tmp/forge-gate.XXXXXX)
cp "$CARGO_TARGET_DIR/release/examples/benchparts" "$gd/"
mkdir -p "$gd/parts" "$gd/tmp/forge-benchparts" "$gd/elec"
cp "$co"/interface/forge-lang/parts/bench/*.fg "$gd/parts/"
cp "$co"/examples/electronics/fan-controller/*.fg "$gd/elec/" 2>/dev/null || true
cc -O2 -fno-builtin -ffreestanding -shared -fPIC -o "$gd/fixedrandom.so" "$co/tools/speed/fixedrandom.c"
# the gate's own environment for the electronics lines (read from the checkout's gate.sh)
elec=$(grep -o 'FORGE_BENCH_ELECTRONICS=[^ ]*' "$co/tools/speed/gate.sh" | head -1 || true)
for e in fan-board:fan-controller.fg density:compact-density.fg fan-schematic:controller.fg; do
  f=${e#*:}; key=${e%%:*}
  if [ -n "$out" ]; then cg="$out.$key.cg"; else cg=/dev/null; fi
  n=$(cd / && env -i PATH=/usr/bin:/bin HOME=/tmp LD_PRELOAD="$gd/fixedrandom.so" \
      FORGE_BENCH_PARTS="$gd/parts" FORGE_BENCH_ELECTRONICS="$gd/elec" TMPDIR="$gd/tmp" FORGECAD_CACHE=off \
      taskset -c 0 setarch -R valgrind --fair-sched=yes --tool=callgrind --cache-sim=no \
      --callgrind-out-file="$cg" --toggle-collect=benchparts::main "$gd/benchparts" open "$f" 2>&1 >/dev/null |
      awk '/Collected :/{n=$NF}/Process terminating/{bad=1}END{if(!bad&&n!=""&&n>0)print n}')
  echo "$key open ${n:-FAIL}"
done
rm -rf "$gd"
