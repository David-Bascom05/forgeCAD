#!/bin/sh
# Point-in-time restore (docs/deploy.md): a whole Postgres cluster from a base backup plus the WAL
# archive, up to a moment. Stop forge-server and Postgres first; PGDATA is replaced (moved aside
# to PGDATA.before-restore, never deleted).
#   restore-pitr.sh BASE_DIR PGDATA ["2026-11-30 14:05:00+00"]   (no time: as far as the WAL goes)
# Then start Postgres: it replays the archive and ends recovery at the target.
set -eu
base=$1
pgdata=$2
target=${3:-}
wal=${FORGE_WAL:-$(dirname "$(dirname "$base")")/wal}
test -f "$base/base.tar.gz" || { echo "restore-pitr: $base: no base.tar.gz" >&2; exit 2; }
if [ -e "$pgdata" ]; then
  mv "$pgdata" "$pgdata.before-restore"
fi
mkdir -p "$pgdata"
chmod 700 "$pgdata"
tar -xzf "$base/base.tar.gz" -C "$pgdata"
{
  echo "restore_command = 'cp $wal/%f %p'"
  if [ -n "$target" ]; then
    echo "recovery_target_time = '$target'"
  fi
  echo "recovery_target_action = 'promote'"
} >> "$pgdata/postgresql.auto.conf"
touch "$pgdata/recovery.signal"
echo "PGDATA $pgdata is the base backup $base, set to replay $wal${target:+ to $target}: start Postgres"
