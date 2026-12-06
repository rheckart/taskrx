#!/usr/bin/env bash
# Offsite S4 WAL-safe SQLite backup of taskrx-relay on the VPS (/docker/taskrx/backup.sh).
# Implements the CLI expected by /etc/systemd/system/taskrx-backup@.service:
#
#   backup.sh frequent        hot VACUUM INTO offsite under taskrx/relay/frequent/ (hourly)
#   backup.sh nightly         hot VACUUM INTO offsite under taskrx/relay/nightly/, then prune 28d
#   backup.sh restore-check   download newest nightly DB, verify PRAGMA integrity_check and row count
set -euo pipefail

MODE="${1:-}"
STACK="${TASKRX_STACK:-/docker/taskrx}"
STATE="$STACK/backup-state"
WORK="$STACK/backup-work"
ENV_FILE="${TASKRX_BACKUP_ENV:-/docker/caballus/backup.env}"
RELAY_CONTAINER="${RELAY_CONTAINER:-taskrx-relay-1}"
RELAY_IMAGE="${TASKRX_RELAY_IMAGE:-taskrx-relay:latest}"
RETENTION=28d
RCLONE_IMAGE=rclone/rclone:1.74.0

say() { printf '==> %s\n' "$*"; }
die() { printf 'taskrx-relay backup: %s\n' "$*" >&2; exit 1; }

case "$MODE" in
  frequent | nightly | restore-check) ;;
  *) die "usage: backup.sh frequent|nightly|restore-check" ;;
esac

umask 077

[ -r "$ENV_FILE" ] || die "cannot read $ENV_FILE"
BUCKET=$(sed -nE 's/^CABALLUS_BACKUP_BUCKET=(.*)$/\1/p' "$ENV_FILE" | tail -n 1)
[ -n "$BUCKET" ] || die "CABALLUS_BACKUP_BUCKET is empty in $ENV_FILE"
REMOTE="s4:$BUCKET/taskrx/relay"

mkdir -p "$WORK" "$STATE"
chmod 755 "$STATE"

# One job at a time: a restore check must not download a file the prune is deleting.
exec 9>"$STACK/backup.lock"
flock -w 900 9 || die "another backup job has held the lock for fifteen minutes"

rclone() {
  docker run --rm --env-file "$ENV_FILE" -e RCLONE_CONFIG=/dev/null -v "$WORK:/work" "$RCLONE_IMAGE" "$@"
}

sqlite_verify() {
  local filename="$1"
  local sql="$2"
  docker run --rm --user 0 --entrypoint sqlite3 -v "$WORK:/work:ro" "$RELAY_IMAGE" "/work/$filename" "$sql"
}

stamp() {
  date -u +%Y-%m-%dT%H:%M:%SZ > "$STATE/.$1.next"
  chmod 644 "$STATE/.$1.next"
  mv "$STATE/.$1.next" "$STATE/$1"
}

NOW=$(date -u +%Y%m%dT%H%M%SZ)

cleanup() {
  rm -f "$WORK"/*.db "$WORK"/*.db.tmp
}
trap cleanup EXIT

dump() {
  local target="$1"
  local basename_target
  basename_target="$(basename "$target")"
  local container_tmp="/tmp/relay-backup-$NOW.db"

  # /tmp inside the container is a tmpfs mount, so docker cp cannot see it; stream via stdout instead.
  docker exec "$RELAY_CONTAINER" sh -c \
    "trap 'rm -f \"$container_tmp\"' EXIT && rm -f '$container_tmp' && sqlite3 /data/relay.db 'PRAGMA busy_timeout = 5000;' \"VACUUM INTO '$container_tmp';\" >/dev/null && cat '$container_tmp'" \
    > "$target"

  [ -s "$target" ] || die "VACUUM INTO wrote nothing"
  local check
  check="$(sqlite_verify "$basename_target" "PRAGMA integrity_check;")"
  [ "$check" = "ok" ] || die "Backup integrity check failed: $check"
}

case "$MODE" in
  frequent)
    dump "$WORK/$NOW.db"
    rclone copyto "/work/$NOW.db" "$REMOTE/frequent/$NOW.db"
    stamp last-backup
    say "relay/frequent/$NOW.db is offsite"
    ;;

  nightly)
    dump "$WORK/$NOW.db"
    rclone copyto "/work/$NOW.db" "$REMOTE/nightly/$NOW.db"
    stamp last-backup
    say "relay/nightly/$NOW.db is offsite"
    rclone delete --min-age "$RETENTION" "$REMOTE/frequent"
    rclone delete --min-age "$RETENTION" "$REMOTE/nightly"
    # Keep legacy Convex Postgres dumps rolling off at 28d so Caballus's 31d bucket-wide check stays green.
    rclone delete --min-age "$RETENTION" --include '*.dump' "s4:$BUCKET/taskrx/frequent"
    rclone delete --min-age "$RETENTION" --include '*.dump' "s4:$BUCKET/taskrx/nightly"
    say "pruned everything older than $RETENTION under $REMOTE"
    ;;

  restore-check)
    LATEST=$(rclone lsf --files-only --include '*.db' "$REMOTE/nightly" | sort | tail -n 1)
    [ -n "$LATEST" ] || die "there is no nightly dump under $REMOTE/nightly"

    TAKEN="${LATEST:0:4}-${LATEST:4:2}-${LATEST:6:2}T${LATEST:9:2}:${LATEST:11:2}:${LATEST:13:2}Z"
    AGE_HOURS=$(( ( $(date -u +%s) - $(date -u -d "$TAKEN" +%s) ) / 3600 ))
    [ "$AGE_HOURS" -le 26 ] || die "the newest nightly, $LATEST, is $AGE_HOURS hours old"

    rclone copyto "$REMOTE/nightly/$LATEST" "/work/$LATEST"
    [ -s "$WORK/$LATEST" ] || die "downloaded nightly $LATEST is empty"

    CHECK="$(sqlite_verify "$LATEST" "PRAGMA integrity_check;")"
    [ "$CHECK" = "ok" ] || die "restored backup failed PRAGMA integrity_check: $CHECK"

    LIVE=$(docker exec "$RELAY_CONTAINER" sqlite3 /data/relay.db "SELECT count(*) FROM events;")
    RESTORED=$(sqlite_verify "$LATEST" "SELECT count(*) FROM events;")
    say "events: live $LIVE, restored $RESTORED"
    if [ "$LIVE" -gt 0 ] && [ "$RESTORED" -eq 0 ]; then
      die "events has $LIVE rows live and none in the restore of $LATEST"
    fi

    stamp last-restore-check
    say "$LATEST verified intact and counted"
    ;;
esac
