#!/usr/bin/env bash
# Rehearsal & gate verification suite for BL-07 (TC-MIG-05 a..h) and BL-08 (TC-MIG-09 host gate).
#
# Scope & realism boundary:
#   - REAL PostgreSQL 17 (`event_platform_rehearsal_m5`): executes real `deploy/m5_gate.sh` SQL/CSV/
#     pg_dump/checksum/tamper checks, real `pg_dump`/`pg_restore -l` pre-migrate backup verification,
#     real `pg_stat_activity` drain SQL checks, and real `seaql_migrations` inspection in `release.sh`.
#   - STUBBED `docker` CLI: mocks `docker build` / `docker compose stop|ps|run|up` so `release.sh`
#     lifecycle ordering and fail-closed guards can run on a workstation without spinning up live
#     containerized `api`/`worker`/`proxy` services. Full container stop-then-migrate rehearsal against
#     live older `api`+`worker` containers must still be executed on a Docker Compose host.
#
# Fails closed (non-zero) when PostgreSQL 17 is unreachable; set M5_REHEARSAL_ALLOW_SKIP_DB=1 only
# for explicit syntax-only runs when no DB exists. Never modifies event_platform_test*.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

log() {
  printf '[rehearsal] %s\n' "$*"
}

fail() {
  printf '[rehearsal FAIL] %s\n' "$*" >&2
  exit 1
}

assert_fails() {
  local desc="$1"
  shift
  if "$@" >/dev/null 2>&1; then
    fail "$desc (expected failure, got exit 0)"
  fi
  log "PASS (failed closed as expected): $desc"
}

assert_fails_matching() {
  local pattern="$1"
  local desc="$2"
  shift 2
  local out
  if out="$("$@" 2>&1)"; then
    fail "$desc (expected failure, got exit 0)"
  fi
  if ! printf '%s\n' "$out" | grep -qE "$pattern"; then
    printf '%s\n' "$out" >&2
    fail "$desc (failed, but output did not match /$pattern/)"
  fi
  log "PASS (failed closed with expected reason): $desc"
}

assert_succeeds() {
  local desc="$1"
  shift
  if ! "$@"; then
    fail "$desc (expected exit 0)"
  fi
  log "PASS: $desc"
}

log "Checking bash syntax on deploy scripts"
bash -n deploy/m5_gate.sh deploy/release.sh deploy/smoke.sh deploy/restore.sh deploy/loadtest/run.sh deploy/rehearsals/test_m5_gate_and_release.sh deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh deploy/rehearsals/verify_storage_v27_v28_v35.sh

tmp_root="$(mktemp -d "/tmp/m5_rehearsal.XXXXXX")"
if command -v cygpath >/dev/null 2>&1; then
  tmp_root="$(cygpath -u "$tmp_root")"
fi
shim_bin="$tmp_root/bin"
mkdir -p "$shim_bin"

# Ensure sub-invocations (`env bash` / subshells) use the active bash interpreter,
# avoiding Windows System32 WSL bash intercepting Git Bash / MSYS2 scripts.
printf '#!/bin/sh\nexec "%s" "$@"\n' "$BASH" > "$shim_bin/bash"
chmod +x "$shim_bin/bash"
export PATH="$shim_bin:$PATH"

pg_container=""
cleanup() {
  set +e
  if [ -n "${pg_admin_url:-}" ]; then
    "${M5_PSQL_BIN:-psql}" "$pg_admin_url" -X -c "DROP DATABASE IF EXISTS event_platform_rehearsal_m5 WITH (FORCE);" >/dev/null 2>&1 || true
  fi
  rm -rf "$tmp_root"
}
trap cleanup EXIT

# Resolve psql / pg_dump / pg_restore: native if present, else .exe (WSL), else container exec wrapper.
if command -v psql >/dev/null 2>&1 && command -v pg_dump >/dev/null 2>&1 && command -v pg_restore >/dev/null 2>&1; then
  export M5_PSQL_BIN="psql"
  export M5_PG_DUMP_BIN="pg_dump"
  export M5_PG_RESTORE_BIN="pg_restore"
elif command -v psql.exe >/dev/null 2>&1 && command -v pg_dump.exe >/dev/null 2>&1 && command -v pg_restore.exe >/dev/null 2>&1; then
  export M5_PSQL_BIN="psql.exe"
  export M5_PG_DUMP_BIN="pg_dump.exe"
  export M5_PG_RESTORE_BIN="pg_restore.exe"
else
  docker_cli="docker"
  command -v docker >/dev/null 2>&1 || docker_cli="docker.exe"
  # Absolute path: the release.sh mock below puts a stub `docker` first on PATH, which must not
  # intercept the psql/pg_dump shims (they use `docker exec`).
  docker_cli="$(command -v "$docker_cli")"
  pg_container="$("$docker_cli" ps --format '{{.Names}}' 2>/dev/null | grep -E 'postgres' | head -n1 || true)"
  if [ -z "$pg_container" ]; then
    if [ "${M5_REHEARSAL_ALLOW_SKIP_DB:-0}" = "1" ]; then
      log "WARN: Neither native psql/pg_dump nor Postgres container found; DB checks skipped via M5_REHEARSAL_ALLOW_SKIP_DB=1."
      exit 0
    fi
    fail "Neither native psql/pg_dump nor a running Postgres Docker container was found (set M5_REHEARSAL_ALLOW_SKIP_DB=1 only for deliberate syntax-only runs)."
  fi
  log "Using Postgres tools inside Docker container: $pg_container"

  cat > "$shim_bin/psql" <<EOF
#!/usr/bin/env bash
set -euo pipefail
url="\$1"; shift
prefix="\${url%%@*}"
suffix="\${url#*@}"
path_part="/\${suffix#*/}"
container_url="\${prefix}@127.0.0.1:5432\${path_part}"
exec "$docker_cli" exec -i "$pg_container" psql "\$container_url" "\$@"
EOF
  cat > "$shim_bin/pg_dump" <<EOF
#!/usr/bin/env bash
set -euo pipefail
url="\$1"; shift
prefix="\${url%%@*}"
suffix="\${url#*@}"
path_part="/\${suffix#*/}"
container_url="\${prefix}@127.0.0.1:5432\${path_part}"
exec "$docker_cli" exec -i "$pg_container" pg_dump "\$container_url" "\$@"
EOF
  cat > "$shim_bin/pg_restore" <<EOF
#!/usr/bin/env bash
set -euo pipefail
exec "$docker_cli" exec -i "$pg_container" pg_restore "\$@"
EOF
  chmod +x "$shim_bin/psql" "$shim_bin/pg_dump" "$shim_bin/pg_restore"
  export PATH="$shim_bin:$PATH"
  export M5_PSQL_BIN="$shim_bin/psql"
  export M5_PG_DUMP_BIN="$shim_bin/pg_dump"
  export M5_PG_RESTORE_BIN="$shim_bin/pg_restore"
fi

base_pg="${REHEARSAL_PG_URL:-postgres://loco:loco@127.0.0.1:55432/postgres}"
pg_admin_url="$base_pg"
base_no_q="${base_pg%%\?*}"
base_q="${base_pg#"$base_no_q"}"
rehearsal_db_url="${base_no_q%/*}/event_platform_rehearsal_m5${base_q}"

if ! "$M5_PSQL_BIN" "$pg_admin_url" -X -tAc "SELECT 1" >/dev/null 2>&1; then
  if [ "${M5_REHEARSAL_ALLOW_SKIP_DB:-0}" = "1" ]; then
    log "WARN: Local Postgres not reachable at $pg_admin_url; DB checks skipped via M5_REHEARSAL_ALLOW_SKIP_DB=1 (bash -n passed)."
    exit 0
  fi
  fail "Local Postgres 17 is not reachable at $pg_admin_url (set M5_REHEARSAL_ALLOW_SKIP_DB=1 only for deliberate syntax-only runs)."
fi

"$M5_PSQL_BIN" "$pg_admin_url" -X -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS event_platform_rehearsal_m5 WITH (FORCE);" >/dev/null
"$M5_PSQL_BIN" "$pg_admin_url" -X -v ON_ERROR_STOP=1 -c "CREATE DATABASE event_platform_rehearsal_m5;" >/dev/null

log "Seeding isolated v1.3 pre-contraction fixture (legacy speaker_id + speaker_applications + speaker_profiles)"
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 <<'SQL'
CREATE TABLE seaql_migrations (
  version varchar NOT NULL PRIMARY KEY,
  applied_at bigint NOT NULL
);
INSERT INTO seaql_migrations (version, applied_at) VALUES
  ('m20220101_000001_users', 1),
  ('m20261201_000001_extend_users', 2),
  ('m20261215_000001_speakers', 3),
  ('m20261220_000001_events', 4),
  ('m20261225_000001_event_registrations', 5),
  ('m20261230_000001_notifications', 6),
  ('m20261301_000001_event_participations', 7),
  ('m20261302_000001_backfill_speakers', 8),
  ('m20261303_000001_transition_user_roles', 9),
  ('m20261304_000001_speaker_submission_files', 10);

CREATE TABLE events (
  id integer PRIMARY KEY,
  pid uuid NOT NULL,
  title text NOT NULL,
  status varchar NOT NULL,
  speaker_id integer NULL
);

CREATE TABLE speaker_applications (
  id integer PRIMARY KEY,
  user_id integer NOT NULL,
  status varchar NOT NULL
);

CREATE TABLE speaker_profiles (
  id integer PRIMARY KEY,
  user_id integer NOT NULL,
  bio text NULL
);

INSERT INTO events (id, pid, title, status, speaker_id) VALUES
  (1, '11111111-1111-4111-8111-111111111111', 'Backfilled Talk', 'published', 101),
  (2, '22222222-2222-4222-8222-222222222222', 'Attendee Collision Talk', 'published', 102),
  (3, '33333333-3333-4333-8333-333333333333', 'Draft Kept Talk', 'draft', 103),
  (4, '44444444-4444-4444-8444-444444444444', 'Published No Speaker', 'published', NULL);

INSERT INTO speaker_applications (id, user_id, status) VALUES
  (1, 101, 'approved'),
  (2, 102, 'approved');

INSERT INTO speaker_profiles (id, user_id, bio) VALUES
  (1, 101, 'Rust speaker');
SQL

# TC-MIG-05 (a): Missing manifest & Option A artifact fails closed
m5_missing="$tmp_root/m5_missing"
assert_fails "TC-MIG-05 (a) missing manifest fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_missing" --db-url "$rehearsal_db_url"

# Option A mark-clean-db must refuse non-empty DB
assert_fails "TC-MIG-05 (a-optA) mark-clean-db refuses non-empty legacy tables" \
  "$BASH" deploy/m5_gate.sh mark-clean-db --m5-dir "$m5_missing" --db-url "$rehearsal_db_url"

# Export legitimate M5 artifacts
m5_ok="$tmp_root/m5_ok"
assert_succeeds "TC-MIG-05 export manifest & legacy backups" \
  "$BASH" deploy/m5_gate.sh export --m5-dir "$m5_ok" --db-url "$rehearsal_db_url"

cat > "$m5_ok/dispositions.csv" <<'CSV'
event_id,disposition
1,backfilled
2,attendee_kept
3,draft_published
CSV

# Baseline pass
assert_succeeds "TC-MIG-05 baseline verify passes" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_ok" --db-url "$rehearsal_db_url"

# TC-MIG-05 (b): Tampered checksum in metadata fails closed
m5_bad_chk="$tmp_root/m5_bad_chk"
cp -R "$m5_ok" "$m5_bad_chk"
sed -i 's/^checksum_md5=.*/checksum_md5=00000000000000000000000000000000/' "$m5_bad_chk/speaker_id_manifest.meta"
assert_fails "TC-MIG-05 (b) tampered checksum fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_bad_chk" --db-url "$rehearsal_db_url"

# TC-MIG-05 (c): Missing disposition for one manifest event_id fails closed
m5_missing_disp="$tmp_root/m5_missing_disp"
cp -R "$m5_ok" "$m5_missing_disp"
grep -v '^2,' "$m5_ok/dispositions.csv" > "$m5_missing_disp/dispositions.csv"
assert_fails "TC-MIG-05 (c-missing) missing event_id disposition fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_missing_disp" --db-url "$rehearsal_db_url"

# TC-MIG-05 (f-extra / g-invalid): Extra event_id and invalid enum value fail closed
m5_extra_disp="$tmp_root/m5_extra_disp"
cp -R "$m5_ok" "$m5_extra_disp"
printf '4,not_assigned\n' >> "$m5_extra_disp/dispositions.csv"
assert_fails "TC-MIG-05 (extra) unknown event_id in disposition fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_extra_disp" --db-url "$rehearsal_db_url"

m5_invalid_enum="$tmp_root/m5_invalid_enum"
cp -R "$m5_ok" "$m5_invalid_enum"
sed -i 's/attendee_kept/skipped/' "$m5_invalid_enum/dispositions.csv"
assert_fails "TC-MIG-05 (invalid enum) non-closed-set disposition fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_invalid_enum" --db-url "$rehearsal_db_url"

# TC-MIG-05 (d)/(e)/(g): Mutable status change (draft -> published) does NOT break manifest checksum; other valid dispositions pass
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "UPDATE events SET status = 'published' WHERE id = 3;" >/dev/null
cat > "$m5_ok/dispositions.csv" <<'CSV'
event_id,disposition
1,backfilled
2,attendee_kept
3,draft_deleted
CSV
assert_succeeds "TC-MIG-05 (d/e/g) immutable manifest ignores events.status changes" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_ok" --db-url "$rehearsal_db_url"

# All closed-set values valid (including not_assigned)
cat > "$m5_ok/dispositions.csv" <<'CSV'
event_id,disposition
1,backfilled
2,attendee_kept
3,not_assigned
CSV
assert_succeeds "TC-MIG-05 closed-set supports not_assigned" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_ok" --db-url "$rehearsal_db_url"

# Legacy pg_dump corruption / missing or tampered negative presence flags fail closed
m5_bad_legacy="$tmp_root/m5_bad_legacy"
cp -R "$m5_ok" "$m5_bad_legacy"
rm -f "$m5_bad_legacy/legacy_speaker_tables.dump"
assert_fails "TC-MIG-05 missing legacy pg_dump fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_bad_legacy" --db-url "$rehearsal_db_url"

m5_tamper_apps="$tmp_root/m5_tamper_apps"
cp -R "$m5_ok" "$m5_tamper_apps"
sed 's/^speaker_applications_present=true$/speaker_applications_present=false/' "$m5_ok/legacy_tables.meta" > "$m5_tamper_apps/legacy_tables.meta"
assert_fails_matching "has live rows" \
  "TC-MIG-05 tampered speaker_applications_present=false fails closed when live table has rows" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_tamper_apps" --db-url "$rehearsal_db_url"

m5_tamper_profiles="$tmp_root/m5_tamper_profiles"
cp -R "$m5_ok" "$m5_tamper_profiles"
sed 's/^speaker_profiles_present=true$/speaker_profiles_present=false/' "$m5_ok/legacy_tables.meta" > "$m5_tamper_profiles/legacy_tables.meta"
assert_fails_matching "has live rows" \
  "TC-MIG-05 tampered speaker_profiles_present=false fails closed when live table has rows" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_tamper_profiles" --db-url "$rehearsal_db_url"

m5_tamper_both="$tmp_root/m5_tamper_both"
cp -R "$m5_ok" "$m5_tamper_both"
sed -e 's/^speaker_applications_present=true$/speaker_applications_present=false/' \
    -e 's/^speaker_profiles_present=true$/speaker_profiles_present=false/' \
    "$m5_ok/legacy_tables.meta" > "$m5_tamper_both/legacy_tables.meta"
rm -f "$m5_tamper_both/legacy_speaker_tables.dump" "$m5_tamper_both/legacy_speaker_tables.dump.sha256"
assert_fails_matching "has live rows" \
  "TC-MIG-05 tampered both *_present=false with deleted dump fails closed against live DB" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_tamper_both" --db-url "$rehearsal_db_url"

# Live speaker_id drift fails closed even when manifest CSV itself is self-consistent
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "UPDATE events SET speaker_id = 999 WHERE id = 4;" >/dev/null
assert_fails "TC-MIG-05 live DB speaker_id drift fails closed" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_ok" --db-url "$rehearsal_db_url"
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "UPDATE events SET speaker_id = NULL WHERE id = 4;" >/dev/null

# TC-MIG-05 (h): Q39 destructive flag refused without explicit --q39-approved
assert_fails "TC-MIG-05 (h) --drop-legacy-tables refused without --q39-approved" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_ok" --db-url "$rehearsal_db_url" --drop-legacy-tables

# Option A positive path on genuinely empty DB
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "TRUNCATE speaker_applications, speaker_profiles; UPDATE events SET speaker_id = NULL;" >/dev/null
m5_clean="$tmp_root/m5_clean"
assert_succeeds "TC-MIG-05 Option A mark-clean-db on zero-row DB" \
  "$BASH" deploy/m5_gate.sh mark-clean-db --m5-dir "$m5_clean" --db-url "$rehearsal_db_url"
assert_succeeds "TC-MIG-05 Option A verify on zero-row DB" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_clean" --db-url "$rehearsal_db_url"
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "UPDATE events SET speaker_id = 101 WHERE id = 1;" >/dev/null
assert_fails "TC-MIG-05 Option A rejects non-zero DB rows" \
  "$BASH" deploy/m5_gate.sh verify --m5-dir "$m5_clean" --db-url "$rehearsal_db_url"

# Re-seed clean state matching m5_ok for TC-MIG-09 release.sh mock rehearsal
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 <<'SQL'
UPDATE events SET speaker_id = CASE id WHEN 1 THEN 101 WHEN 2 THEN 102 WHEN 3 THEN 103 ELSE NULL END;
INSERT INTO speaker_applications (id, user_id, status) VALUES (1, 101, 'approved'), (2, 102, 'approved');
INSERT INTO speaker_profiles (id, user_id, bio) VALUES (1, 101, 'Rust speaker');
SQL

# TC-MIG-09: Mock docker shim testing deploy/release.sh maintenance flow & ordering
mock_bin="$tmp_root/mock_bin"
mkdir -p "$mock_bin"
mock_env="$tmp_root/env.rehearsal"
mock_backups="$tmp_root/backups"
mock_log="$tmp_root/compose_trace.log"
cat > "$mock_env" <<'ENV'
STORAGE_PROVIDER=s3
PUBLIC_ORIGIN=https://rehearsal.example.test
ENV

cat > "$mock_bin/docker" <<EOF
#!$BASH
set -euo pipefail
sub="\$1"; shift || true
if [ "\$sub" = "build" ]; then
  echo "docker-build" >> "$mock_log"
  exit 0
fi
[ "\$sub" = "compose" ] || { echo "unexpected docker cmd: \$sub" >&2; exit 1; }

while [ \$# -gt 0 ]; do
  case "\$1" in
    --profile|-f|--env-file) shift 2 ;;
    *) break ;;
  esac
done

act="\$1"; shift || true
echo "compose:\$act:\$*" >> "$mock_log"

case "\$act" in
  ps)
    if printf '%s\n' "\$*" | grep -q -- '--status running'; then
      [ "\${MOCK_STILL_RUNNING:-0}" = "1" ] && echo "stuck_container_id"
      exit 0
    fi
    echo "event-platform:prev"
    ;;
  stop)
    exit 0
    ;;
  rm|build|up)
    exit 0
    ;;
  run)
    entrypoint=""
    while [ \$# -gt 0 ]; do
      case "\$1" in
        -T|--rm|--no-deps) shift ;;
        --entrypoint) entrypoint="\$2"; shift 2 ;;
        *) break ;;
      esac
    done
    svc="\${1:-}"; shift || true
    if [ "\$svc" = "db-grants" ] && [ "\$entrypoint" = "psql" ]; then
      # If pg_stat_activity query and MOCK_ACTIVE_APP_CONNS is set, simulate active session.
      if [ "\${MOCK_ACTIVE_APP_CONNS:-0}" != "0" ] && printf '%s\n' "\$*" | grep -q "pg_stat_activity"; then
        if printf '%s\n' "\$*" | grep -q "count(\*)"; then
          echo "\$MOCK_ACTIVE_APP_CONNS"
        else
          echo " 4242 | app_runtime | idle in transaction | api | 172.18.0.5"
        fi
        exit 0
      fi
      # Real query against rehearsal DB; handle table/pg_loco_queue probe
      exec "$M5_PSQL_BIN" "$rehearsal_db_url" "\$@"
    elif [ "\$svc" = "db-grants" ] && [ "\$entrypoint" = "pg_dump" ]; then
      exec "$M5_PG_DUMP_BIN" "$rehearsal_db_url" "\$@"
    elif [ "\$svc" = "db-grants" ] && [ "\$entrypoint" = "pg_restore" ]; then
      exec "$M5_PG_RESTORE_BIN" "\$@"
    elif [ "\$svc" = "migrate" ]; then
      echo "STEP_MIGRATE" >> "$mock_log"
      "$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "CREATE SCHEMA IF NOT EXISTS loco_queue; CREATE TABLE IF NOT EXISTS loco_queue.pg_loco_queue (id int); INSERT INTO seaql_migrations (version, applied_at) VALUES ('m20261305_000001_contract_legacy_speaker', 11), ('m20261401_000001_attendee_applications', 12), ('m20261120_123145_curated_registration_phase1', 13), ('m20261122_141653_curated_registration_phase2_contract', 14) ON CONFLICT DO NOTHING;" >/dev/null
    elif [ "\$svc" = "db-grants" ]; then
      echo "STEP_DB_GRANTS" >> "$mock_log"
    elif [ "\$svc" = "doctor" ]; then
      echo "STEP_DOCTOR" >> "$mock_log"
    fi
    exit 0
    ;;
esac
EOF
chmod +x "$mock_bin/docker"

# Release without --maintenance MUST fail closed when M5 contraction is pending
assert_fails_matching "non-backward-compatible migration" \
  "TC-MIG-09 non-maintenance release refuses pending non-compat M5 migration" \
  env PATH="$mock_bin:$PATH" "$BASH" deploy/release.sh --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

# Maintenance release MUST fail closed if app_runtime/app_queue sessions remain in pg_stat_activity
assert_fails_matching "pg_stat_activity" \
  "TC-MIG-09 maintenance release fails closed when pg_stat_activity reports active app connections" \
  env PATH="$mock_bin:$PATH" MOCK_ACTIVE_APP_CONNS=2 RELEASE_DRAIN_WAIT_SECS=0 \
  "$BASH" deploy/release.sh --maintenance --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

# Verify compose never reached migrate during aborted runs
if grep -q "STEP_MIGRATE" "$mock_log"; then
  fail "TC-MIG-09 aborted release must NOT run migrate"
fi

# Maintenance release MUST fail closed if api/worker container stays running
assert_fails_matching "remain running before migrate" \
  "TC-MIG-09 maintenance release fails closed when api/worker containers stay running" \
  env PATH="$mock_bin:$PATH" MOCK_STILL_RUNNING=1 \
  "$BASH" deploy/release.sh --maintenance --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

# Full clean maintenance run succeeds in strict stop -> drain -> backup -> m5_gate -> migrate -> grants -> doctor -> worker -> api -> proxy order
: > "$mock_log"
assert_succeeds "TC-MIG-09 full maintenance release succeeds end-to-end" \
  env PATH="$mock_bin:$PATH" RELEASE_DRAIN_WAIT_SECS=0 \
  "$BASH" deploy/release.sh --maintenance --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

# Verify backup .dump, .toc, and .sha256 exist and verify
dump_count="$(find "$mock_backups" -name 'pre-migrate-*.dump' | wc -l | tr -d '[:space:]')"
[ "$dump_count" = "1" ] || fail "Expected 1 verified pre-migrate backup dump, found $dump_count"
dump_file="$(find "$mock_backups" -name 'pre-migrate-*.dump' | head -n1)"
[ -s "${dump_file}.toc" ] || fail "Expected non-empty backup TOC"
[ -s "${dump_file}.sha256" ] || fail "Expected backup .sha256 file"
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$mock_backups" && sha256sum -c "$(basename "$dump_file").sha256" >/dev/null) || fail "Backup sha256 verification failed"
fi

# Verify strict ordering in mock compose log
stop_line="$(grep -n '^compose:stop:-t ' "$mock_log" | head -n1 | cut -d: -f1)"
migrate_line="$(grep -n '^STEP_MIGRATE$' "$mock_log" | head -n1 | cut -d: -f1)"
grants_line="$(grep -n '^STEP_DB_GRANTS$' "$mock_log" | head -n1 | cut -d: -f1)"
doctor_line="$(grep -n '^STEP_DOCTOR$' "$mock_log" | head -n1 | cut -d: -f1)"
worker_line="$(grep -nE '^compose:up:.* worker( scheduler)?$' "$mock_log" | head -n1 | cut -d: -f1)"
api_line="$(grep -n '^compose:up:.* api$' "$mock_log" | head -n1 | cut -d: -f1)"
proxy_line="$(grep -n '^compose:up:.* proxy$' "$mock_log" | head -n1 | cut -d: -f1)"

[ -n "$stop_line" ] && [ -n "$migrate_line" ] && [ -n "$grants_line" ] && [ -n "$doctor_line" ] && [ -n "$worker_line" ] && [ -n "$api_line" ] && [ -n "$proxy_line" ] \
  || fail "Missing expected lifecycle stages in $mock_log"
[ "$stop_line" -lt "$migrate_line" ] || fail "stop must precede migrate ($stop_line vs $migrate_line)"
[ "$migrate_line" -lt "$grants_line" ] || fail "migrate must precede db-grants"
[ "$grants_line" -lt "$doctor_line" ] || fail "db-grants must precede doctor"
[ "$doctor_line" -lt "$worker_line" ] || fail "doctor must precede worker start"
[ "$worker_line" -lt "$api_line" ] || fail "worker start must precede api start"
[ "$api_line" -lt "$proxy_line" ] || fail "api start must precede proxy start"

# V56: Simulate already-on-v1.3 database (m20261305 applied, m20261401 pending) upgrading to v1.4
"$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "DELETE FROM seaql_migrations WHERE version = 'm20261401_000001_attendee_applications';" >/dev/null

assert_fails_matching "m20261401_000001_attendee_applications" \
  "V56 non-maintenance release refuses pending non-compat v1.4 migration (m20261401)" \
  env PATH="$mock_bin:$PATH" "$BASH" deploy/release.sh --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

: > "$mock_log"
assert_succeeds "V56 v1.3 -> v1.4 maintenance release succeeds with stop -> drain -> backup -> migrate -> grants -> start order" \
  env PATH="$mock_bin:$PATH" RELEASE_DRAIN_WAIT_SECS=0 \
  "$BASH" deploy/release.sh --maintenance --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"

v14_applied="$("$M5_PSQL_BIN" "$rehearsal_db_url" -X -tAc "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = 'm20261401_000001_attendee_applications')" | tr -d '[:space:]')"
[ "$v14_applied" = "t" ] || fail "V56 rehearsal expected m20261401_000001_attendee_applications to be recorded"

# Curated registration (plan gate 10.D): Phase 1 (event-domain wipe) and Phase 2 (legacy schema
# drop) are irreversible, so an unattended release must fail closed while either is pending.
for curated in m20261120_123145_curated_registration_phase1 m20261122_141653_curated_registration_phase2_contract; do
  grep -q "'$curated'" deploy/release.sh || fail "release.sh pending_non_compat VALUES list is missing $curated"
  grep -qE ",$curated[,\"]" deploy/release.sh || fail "release.sh cold-database pending_non_compat list is missing $curated"
  [ "$("$M5_PSQL_BIN" "$rehearsal_db_url" -X -tAc "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '$curated')" | tr -d '[:space:]')" = "t" ]     || fail "mock maintenance migrate should have recorded $curated"
  "$M5_PSQL_BIN" "$rehearsal_db_url" -X -v ON_ERROR_STOP=1 -c "DELETE FROM seaql_migrations WHERE version = '$curated';" >/dev/null
  assert_fails_matching "non-backward-compatible migration.*$curated"     "curated registration non-maintenance release refuses pending $curated"     env PATH="$mock_bin:$PATH" "$BASH" deploy/release.sh --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"
  : > "$mock_log"
  assert_succeeds "curated registration maintenance release with pending $curated succeeds in the maintenance window"     env PATH="$mock_bin:$PATH" RELEASE_DRAIN_WAIT_SECS=0     "$BASH" deploy/release.sh --maintenance --env-file "$mock_env" --s3 --skip-smoke --m5-dir "$m5_ok" --backup-dir "$mock_backups"
  grep -q '^STEP_MIGRATE$' "$mock_log" || fail "maintenance release must run migrate for pending $curated"
done

log "ALL TC-MIG-05 (a..h), TC-MIG-09, V56 v1.4 and curated-registration host rehearsal checks PASSED!"
