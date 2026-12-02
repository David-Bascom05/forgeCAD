#!/usr/bin/env bash
# Runs each command line read from stdin, in order, even after one fails, then fails at the
# end naming every command that failed. For CI steps that run a list of independent scripts
# (the browser e2e steps in web.yml): one failing script no longer hides the ones after it,
# and the step stays as strict as before (any failure fails it).
#
# Blank lines and lines starting with # are skipped. Each command runs in its own bash -e,
# in the step's working directory, with the step's environment.
#
#   bash "$GITHUB_WORKSPACE/tools/ci/each.sh" <<'EOF'
#   node web/tests/a.cjs "$GITHUB_WORKSPACE/target/web"
#   node web/tests/b.cjs "$GITHUB_WORKSPACE/target/web"
#   EOF
set -u
failed=()
ran=0
while IFS= read -r line || [ -n "$line" ]; do
  cmd="${line#"${line%%[![:space:]]*}"}"
  [ -z "$cmd" ] && continue
  [ "${cmd:0:1}" = "#" ] && continue
  ran=$((ran + 1))
  echo "::group::$cmd"
  start=$SECONDS
  # stdin from /dev/null: a command must not eat the rest of the list
  bash -e -c "$cmd" </dev/null
  rc=$?
  echo "::endgroup::"
  if [ "$rc" -ne 0 ]; then
    echo "::error::failed (exit $rc, $((SECONDS - start)) s): $cmd"
    failed+=("$cmd")
  else
    echo "ok ($((SECONDS - start)) s): $cmd"
  fi
done
if [ "$ran" -eq 0 ]; then
  echo "::error::each.sh: no commands given"
  exit 1
fi
if [ "${#failed[@]}" -ne 0 ]; then
  echo "${#failed[@]} of $ran failed:"
  printf '  %s\n' "${failed[@]}"
  exit 1
fi
echo "all $ran passed"
