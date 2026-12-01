#!/bin/sh
# Restores forgeCAD's database from a nightly dump (docs/deploy.md). Stop forge-server first.
#   restore.sh DUMP [DB]      DB (forgecad) is dropped and made again from DUMP
# For a restore to a moment after the last dump, see restore-pitr.sh.
set -eu
dump=$1
db=${2:-${FORGE_DB:-forgecad}}
owner=${FORGE_DB_OWNER:-forgecad}
test -f "$dump" || { echo "restore: $dump: no such dump" >&2; exit 2; }
# the dump is read before anything is dropped: a bad file changes nothing
pg_restore --list "$dump" > /dev/null
dropdb --if-exists "$db"
createdb --owner="$owner" "$db"
pg_restore --no-owner --role="$owner" --dbname="$db" --exit-on-error "$dump"
echo "restored $db from $dump"
