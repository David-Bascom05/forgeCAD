#!/bin/sh
# forgeCAD's nightly backup (docs/deploy.md), run by forgecad-backup.timer as the postgres user:
#   1. a pg_dump of the database (custom format) to the backup disk, kept 14 days;
#   2. on Sundays (or with FORGE_BASE=1), a base backup for point-in-time recovery from the WAL
#      archive (postgresql-forgecad.conf), keeping the two newest.
# FORGE_DB (forgecad), FORGE_BACKUP (/backup/forgecad); PG* variables pick the server as psql does.
# When it ends, well or not, it writes FORGE_STAMPS/backup-last.json (FORGE_STAMPS: FORGE_BACKUP
# by default) = {"time": unix seconds, "ok": true|false, "size": the dump's bytes, "file": the
# dump}, which forge-server reads (--backup-stamps DIR; GET /api/server, Home › Settings › Server).
set -eu
db=${FORGE_DB:-forgecad}
dir=${FORGE_BACKUP:-/backup/forgecad}
stamps=${FORGE_STAMPS:-$dir}
mkdir -p "$dir/dumps" "$dir/base" "$dir/wal" "$stamps"
stamp=$(date -u +%Y%m%dT%H%M%SZ)
file="$dir/dumps/$db-$stamp.dump"
ok=false
# the stamp, written whole (a rename) however the script ends
write_stamp() {
  size=0
  if [ "$ok" = true ] && [ -f "$file" ]; then size=$(wc -c < "$file" | tr -d ' '); fi
  name=$(printf '%s' "$file" | sed 's/[\\"]/\\&/g')
  printf '{"time":%s,"ok":%s,"size":%s,"file":"%s"}\n' "$(date -u +%s)" "$ok" "$size" "$name" \
    > "$stamps/backup-last.json.part" && mv "$stamps/backup-last.json.part" "$stamps/backup-last.json"
}
trap write_stamp EXIT
pg_dump --format=custom --file="$file.part" "$db"
mv "$file.part" "$file"
find "$dir/dumps" -name "$db-*.dump" -mtime +14 -delete
if [ "${FORGE_BASE:-}" = 1 ] || [ "$(date -u +%u)" = 7 ]; then
  pg_basebackup --pgdata="$dir/base/$stamp.part" --format=tar --gzip --wal-method=none --checkpoint=fast
  mv "$dir/base/$stamp.part" "$dir/base/$stamp"
  ls -1d "$dir"/base/2* 2>/dev/null | sort | head -n -2 | xargs -r rm -rf
fi
ok=true
echo "backup: $file"
