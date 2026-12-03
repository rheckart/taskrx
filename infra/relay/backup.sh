#!/usr/bin/env bash
# Hot WAL-safe SQLite backup for taskrx-relay using `VACUUM INTO` + `PRAGMA integrity_check`.
#
# Usage:
#   ./backup.sh                       # local hot backup into ./backups/
#   RELAY_CONTAINER=taskrx-relay-1 ./backup.sh   # snapshot from running Docker container
#   RELAY_DB_PATH=/var/lib/taskrx-relay/relay.db ./backup.sh
set -euo pipefail

STACK_DIR="${TASKRX_STACK:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
BACKUP_DIR="${TASKRX_BACKUP_DIR:-$STACK_DIR/backups}"
DB_PATH="${RELAY_DB_PATH:-}"
CONTAINER="${RELAY_CONTAINER:-}"
RETENTION_DAYS="${RETENTION_DAYS:-28}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUT_FILE="$BACKUP_DIR/relay-$STAMP.db"
TMP_OUT="$OUT_FILE.tmp"

die() {
  printf 'taskrx-relay backup: %s\n' "$*" >&2
  exit 1
}

umask 077
mkdir -p "$BACKUP_DIR"

cleanup() {
  rm -f "$TMP_OUT"
}
trap cleanup EXIT

if [ -n "$DB_PATH" ]; then
  [ -f "$DB_PATH" ] || die "SQLite database not found at $DB_PATH"
  sqlite3 "$DB_PATH" "PRAGMA busy_timeout = 5000; VACUUM INTO '$TMP_OUT';"
elif [ -n "$CONTAINER" ]; then
  CONTAINER_TMP="/tmp/relay-backup-$STAMP.db"
  docker exec "$CONTAINER" sh -c \
    "rm -f '$CONTAINER_TMP' && sqlite3 /data/relay.db \"PRAGMA busy_timeout = 5000; VACUUM INTO '$CONTAINER_TMP';\""
  docker cp "$CONTAINER:$CONTAINER_TMP" "$TMP_OUT"
  docker exec "$CONTAINER" rm -f "$CONTAINER_TMP"
elif [ -f "$STACK_DIR/data/relay.db" ]; then
  sqlite3 "$STACK_DIR/data/relay.db" "PRAGMA busy_timeout = 5000; VACUUM INTO '$TMP_OUT';"
else
  # Auto-detect running compose container in STACK_DIR
  CID="$(docker compose -f "$STACK_DIR/docker-compose.yml" ps -q relay 2>/dev/null || true)"
  if [ -z "$CID" ] && [ -f "$STACK_DIR/vps/docker-compose.yml" ]; then
    CID="$(docker compose -f "$STACK_DIR/vps/docker-compose.yml" ps -q relay 2>/dev/null || true)"
  fi
  [ -n "$CID" ] || die "Set RELAY_DB_PATH or RELAY_CONTAINER (or have a running relay compose container)"
  CONTAINER_TMP="/tmp/relay-backup-$STAMP.db"
  docker exec "$CID" sh -c \
    "rm -f '$CONTAINER_TMP' && sqlite3 /data/relay.db \"PRAGMA busy_timeout = 5000; VACUUM INTO '$CONTAINER_TMP';\""
  docker cp "$CID:$CONTAINER_TMP" "$TMP_OUT"
  docker exec "$CID" rm -f "$CONTAINER_TMP"
fi

[ -s "$TMP_OUT" ] || die "Backup file is empty: $TMP_OUT"
CHECK="$(sqlite3 "$TMP_OUT" "PRAGMA integrity_check;")"
[ "$CHECK" = "ok" ] || die "Backup integrity check failed: $CHECK"

mv "$TMP_OUT" "$OUT_FILE"
find "$BACKUP_DIR" -maxdepth 1 -type f -name 'relay-*.db' -mtime "+$RETENTION_DAYS" -delete

printf '==> Verified SQLite hot backup written to %s\n' "$OUT_FILE"
