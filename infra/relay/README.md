# Self-Hosted TaskRx E2EE Relay

`taskrx-relay` replaces the self-hosted Convex + Postgres + Clerk stack with a single hardened Rust + SQLite WAL service (`< 128 MB` RAM) storing only client-encrypted event envelopes (`e2ee_v1` / `sealed_notice_v1`), passwordless email login challenges, revocable per-device tokens, a 5-minute Fastmail JMAP mailbox poller, and an RxNorm lookup proxy.

## Local Development

```bash
cp infra/relay/.env.example infra/relay/.env
docker compose -f infra/relay/docker-compose.yml up -d --build
curl -fsS http://127.0.0.1:8080/health
```

Or run directly with Cargo:

```bash
cd apps/relay
RELAY_DEV_ECHO_CODE=1 RELAY_DB_PATH=./data/relay.db cargo run -- serve
```

## Configuration

| Variable               | Default                        | Purpose                                                       |
| ---------------------- | ------------------------------ | ------------------------------------------------------------- |
| `RELAY_LISTEN_ADDR`    | `0.0.0.0:8080`                 | Bind host/port (`PORT` also supported)                        |
| `RELAY_DB_PATH`        | `./data/relay.db`              | SQLite WAL file path                                          |
| `RELAY_ALLOWED_EMAILS` | _(empty)_                      | Optional comma-separated allowlist for `/v1/auth/start`       |
| `RELAY_DEV_ECHO_CODE`  | `0`                            | Set `1` in dev only to return `"devCode"` in `/v1/auth/start` |
| `AUTH_JMAP_TOKEN`      | _(falls back to `JMAP_TOKEN`)_ | Fastmail API token for login code emails                      |
| `AUTH_FROM_EMAIL`      | _(unset)_                      | Sender address for login codes (unset = log to stderr)        |
| `JMAP_TOKEN`           | _(unset)_                      | Fastmail API token for 5-min mailbox poller (unset = no-op)   |

## Zero-Data-Loss VPS Migration Runbook (`Convex -> taskrx-relay`)

Follow these steps in order to cut `https://taskrx.caballus.tech` over from Convex (`infra/convex/vps/docker-compose.yml`) to `taskrx-relay` (`infra/relay/vps/docker-compose.yml`) without losing any reminder, supply count, occurrence history, notice, or watched sender:

### 1. Export the live Convex database (before stopping Convex)

From `packages/convex` (or `/docker/taskrx` on the VPS):

```bash
cd packages/convex
npx convex export --path /tmp/convex-export
```

Verify the exported directory contains `reminders/documents.jsonl`, `reminderInstances/documents.jsonl`, `notices/documents.jsonl`, `watchSources/documents.jsonl`, and `mailboxState/documents.jsonl`.

### 2. Prepare the E2EE Recovery Key and build the relay image

Generate a fresh 256-bit Recovery Key (`TRXK-...`) or use your existing Android/Desktop Recovery Key:

```bash
# Build the container image from the repo root
docker build -f infra/relay/Dockerfile -t taskrx-relay:latest .
```

### 3. Run the idempotent migrator into `relay.db`

```bash
mkdir -p /tmp/taskrx-relay-data
cd apps/relay
cargo run --release -- migrate-convex \
  --input /tmp/convex-export \
  --email you@example.com \
  --recovery-key "TRXK-XXXX-..." \
  --db /tmp/taskrx-relay-data/relay.db
```

Verify the printed counts (`reminders_imported`, `instances_imported`, `notices_imported`, `watch_sources_imported`, `events_inserted`, `latest_seq`, `watched_emails_count`, `mailbox_cursor`) match your Convex export. Re-running the same command must report `events_inserted: 0` (100% idempotent).

Also confirm SQLite integrity and WAL checkpoint before copying to the VPS:

```bash
sqlite3 /tmp/taskrx-relay-data/relay.db "PRAGMA wal_checkpoint(TRUNCATE); PRAGMA integrity_check;"
```

### 4. Deploy to the VPS (`/docker/taskrx`)

1. Save and upload the container image + migrated `relay.db` to the VPS:
   ```bash
   docker save taskrx-relay:latest | gzip > /tmp/taskrx-relay.tar.gz
   scp /tmp/taskrx-relay.tar.gz /tmp/taskrx-relay-data/relay.db vps:/tmp/
   scp infra/relay/vps/docker-compose.yml infra/relay/backup.sh vps:/docker/taskrx/
   ```
2. On the VPS, load the image, configure `/docker/taskrx/.env` (`chmod 600`, `RELAY_DEV_ECHO_CODE=0`, `RELAY_ALLOWED_EMAILS`, `JMAP_TOKEN`, `AUTH_FROM_EMAIL`), and stop the old Convex backend stack **only after** confirming a final Convex export / backup:
   ```bash
   docker load < /tmp/taskrx-relay.tar.gz
   cd /docker/taskrx
   docker compose down
   ```
3. Populate the `taskrx_relay_data` volume with the migrated `relay.db` (owned by UID `10001`), keeping the legacy `taskrx_data` volume intact for rollback:
   ```bash
   docker volume create taskrx_relay_data
   docker run --rm -v taskrx_relay_data:/data -v /tmp:/src alpine:3.21 \
     sh -c "cp /src/relay.db /data/relay.db && chown -R 10001:10001 /data && chmod 700 /data && chmod 600 /data/relay.db"
   ```
   Also copy `infra/relay/vps/backup.sh` to `/docker/taskrx/backup.sh` so the VPS systemd S4 backup timers (`frequent`, `nightly`, `restore-check`) back up `relay.db` cleanly.
4. Start the relay and verify health + Traefik route:
   ```bash
   cd /docker/taskrx
   docker compose up -d
   docker compose ps
   curl -fsS https://taskrx.caballus.tech/health
   ```
   _(Reminder from `infra/convex/README.md`: if Traefik does not pick up the container after a Docker daemon restart, run `docker restart traefik-traefik-1`.)_

### 5. Verify clients before cleaning up legacy Convex/Postgres

1. Sign in on Desktop and Android using your email code and enter your `TRXK-...` Recovery Key.
2. Verify all active/stopped medications, `pillsRemaining` counts, schedule horizons, historical adherence, notices, and watched senders match.
3. Keep the `pg-taskrx` database dump and `convex-export` archive offline for 30 days before removing the legacy `taskrx` Postgres database.

## Hot Backups

Run `VACUUM INTO` hot backups without stopping the relay:

```bash
chmod +x infra/relay/backup.sh
RELAY_CONTAINER=taskrx-relay-1 ./infra/relay/backup.sh
```

Each backup runs `PRAGMA integrity_check;` before replacing the output file under `backups/` and prunes backups older than 28 days (`RETENTION_DAYS`).
