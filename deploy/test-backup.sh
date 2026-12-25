#!/bin/sh
# The backup scripts tested end to end on a scratch Postgres cluster (CI: .github/workflows/
# hosted-deploy.yml): accounts made with forge-server --db, a nightly backup.sh (dump and base
# backup), more accounts, then
#   - restore.sh from the dump gives back exactly the accounts made before it;
#   - restore-pitr.sh to a moment between two later accounts gives back the first and not the
#     second (the WAL archive replayed to the target).
#   sh deploy/test-backup.sh [FORGE_SERVER]
# Run on the server's machine as a restore drill, with FORGE_STAMPS=DIR (forge-server's
# --backup-stamps), it writes DIR/restore-drill-last.json = {"time", "ok", "dump", "pitr"} when it
# ends, well or not (GET /api/server shows it).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
server=${1:-$here/../target/release/forge-server}
bin=$(pg_config --bindir 2>/dev/null || ls -d /usr/lib/postgresql/*/bin | sort -V | tail -1)
PATH=$bin:$PATH
t=$(mktemp -d)
port=$((54000 + $$ % 900))
export PGHOST=$t PGPORT=$port PGUSER=postgres
dump_ok=false
pitr_ok=false
drill() {
  [ -n "${FORGE_STAMPS:-}" ] || return 0
  ok=false
  if [ "$dump_ok" = true ] && [ "$pitr_ok" = true ]; then ok=true; fi
  mkdir -p "$FORGE_STAMPS"
  printf '{"time":%s,"ok":%s,"dump":%s,"pitr":%s}\n' "$(date -u +%s)" "$ok" "$dump_ok" "$pitr_ok" \
    > "$FORGE_STAMPS/restore-drill-last.json.part" &&
    mv "$FORGE_STAMPS/restore-drill-last.json.part" "$FORGE_STAMPS/restore-drill-last.json"
}
cleanup() { drill || true; pg_ctl -D "$t/data" -m immediate stop >/dev/null 2>&1 || true; rm -rf "$t"; }
trap cleanup EXIT
initdb -D "$t/data" -A trust -U postgres >/dev/null
mkdir -p "$t/backup/wal" "$t/project"
sed "s|/backup/forgecad|$t/backup|g" "$here/postgresql-forgecad.conf" >> "$t/data/postgresql.conf"
printf "port = %s\nunix_socket_directories = '%s'\nlisten_addresses = ''\n" "$port" "$t" >> "$t/data/postgresql.conf"
pg_ctl -D "$t/data" -l "$t/pg.log" -w start >/dev/null
createuser forgecad
createdb -O forgecad forgecad
url="postgresql://postgres@%2F$(printf %s "$t" | sed 's|/|%2F|g' | sed 's|^%2F||'):$port/forgecad"
add() { FORGE_PASSWORD="violet staircase under the rain" "$server" "$t/project" user add "$1" --db "$url" >/dev/null; }
names() { "$server" "$t/project" user list --db "$url" | cut -f1 | tr '\n' ' '; }
add ada
# (the scratch backup's own stamp stays in the scratch folder, never over the real one)
FORGE_DB=forgecad FORGE_BACKUP=$t/backup FORGE_STAMPS=$t/backup FORGE_BASE=1 sh "$here/backup.sh" >/dev/null
dump=$(ls "$t"/backup/dumps/*.dump)
base=$(ls -d "$t"/backup/base/2*)
add bo
psql -qAt -c "select pg_switch_wal()" forgecad >/dev/null
sleep 1
target=$(psql -qAt -c "select now()" forgecad)
sleep 1
add cy
psql -qAt -c "select pg_switch_wal()" forgecad >/dev/null
# the archive has the segments up to cy (archive_command runs as each one is switched out)
for _ in $(seq 1 50); do
  [ "$(psql -qAt -c "select last_archived_wal is not null and failed_count = 0 from pg_stat_archiver" forgecad)" = t ] && break
  sleep 0.2
done
test "$(names)" = "ada bo cy " || { echo "before: $(names)"; exit 1; }
# 1. the dump: ada only
FORGE_DB_OWNER=forgecad sh "$here/restore.sh" "$dump" forgecad >/dev/null
test "$(names)" = "ada " || { echo "dump restore gave: $(names)"; exit 1; }
dump_ok=true
echo "ok - restore.sh: the nightly dump gives back the accounts made before it"
# 2. point in time: ada and bo, not cy
pg_ctl -D "$t/data" -m fast -w stop >/dev/null
FORGE_WAL=$t/backup/wal sh "$here/restore-pitr.sh" "$base" "$t/data" "$target" >/dev/null
cp "$t/data.before-restore/postgresql.conf" "$t/data/postgresql.conf"
pg_ctl -D "$t/data" -l "$t/pg2.log" -w -t 120 start >/dev/null
for _ in $(seq 1 100); do
  [ "$(psql -qAt -c "select pg_is_in_recovery()" forgecad 2>/dev/null)" = f ] && break
  sleep 0.2
done
test "$(names)" = "ada bo " || { echo "pitr restore gave: $(names)"; cat "$t/pg2.log"; exit 1; }
pitr_ok=true
echo "ok - restore-pitr.sh: the base backup and the WAL archive give back the moment asked for"
