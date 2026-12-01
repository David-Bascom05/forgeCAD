#!/bin/sh
# forgeCAD's nightly backup (docs/deploy.md), run by forgecad-backup.timer as the postgres user:
#   1. a pg_dump of the database (custom format) to the backup disk, kept 14 days;
#   2. on Sundays (or with FORGE_BASE=1), a base backup for point-in-time recovery from the WAL
#      archive (postgresql-forgecad.conf), keeping the two newest.
# FORGE_DB (forgecad), FORGE_BACKUP (/backup/forgecad); PG* variables pick the server as psql does.
set -eu
db=${FORGE_DB:-forgecad}
dir=${FORGE_BACKUP:-/backup/forgecad}
mkdir -p "$dir/dumps" "$dir/base" "$dir/wal"
stamp=$(date -u +%Y%m%dT%H%M%SZ)
pg_dump --format=custom --file="$dir/dumps/$db-$stamp.dump.part" "$db"
mv "$dir/dumps/$db-$stamp.dump.part" "$dir/dumps/$db-$stamp.dump"
find "$dir/dumps" -name "$db-*.dump" -mtime +14 -delete
if [ "${FORGE_BASE:-}" = 1 ] || [ "$(date -u +%u)" = 7 ]; then
  pg_basebackup --pgdata="$dir/base/$stamp.part" --format=tar --gzip --wal-method=none --checkpoint=fast
  mv "$dir/base/$stamp.part" "$dir/base/$stamp"
  ls -1d "$dir"/base/2* 2>/dev/null | sort | head -n -2 | xargs -r rm -rf
fi
echo "backup: $dir/dumps/$db-$stamp.dump"
