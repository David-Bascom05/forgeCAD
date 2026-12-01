#!/bin/sh
# The CAM release gate over every shipped example (examples/CERTIFY.txt): each machining
# document through `forgecad cam F certify`, each machine setup through `forgecad machine F`,
# its exit compared with the list's. Fails on any difference, and on an example the list lacks.
#   tools/ci/cam-certify.sh [FORGECAD]     (default: target/release/forgecad, built first)
set -u
cd "$(dirname "$0")/../.."
bin=${1:-target/release/forgecad}
if [ $# -eq 0 ]; then
  cargo build --release --locked -p forge-cli || exit 2
fi
list=examples/CERTIFY.txt
fail=0
# every example is listed (a machine setup is a .toml with a [setup] table)
for f in examples/machined/*_cam.fg examples/machined/*_turn.fg; do
  grep -qE "^[0-9]+ +$f( |$)" "$list" || { echo "MISSING from $list: $f"; fail=1; }
done
for f in examples/machine/*.toml; do
  grep -q '^\[setup\]' "$f" || continue
  grep -qE "^[0-9]+ +$f( |$)" "$list" || { echo "MISSING from $list: $f"; fail=1; }
done
while read -r want f _; do
  case "$want" in ''|\#*) continue ;; esac
  case "$f" in
    *.toml) "$bin" machine "$f" --json > /tmp/certify.$$ 2>&1 ;;
    *) "$bin" cam "$f" certify --json > /tmp/certify.$$ 2>&1 ;;
  esac
  got=$?
  if [ "$got" = "$want" ]; then
    echo "ok   $got $f"
  else
    echo "FAIL $f: exit $got, the list says $want"
    head -c 4000 /tmp/certify.$$; echo
    fail=1
  fi
done < "$list"
rm -f /tmp/certify.$$
exit $fail
