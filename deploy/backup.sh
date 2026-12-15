#!/usr/bin/env bash
# Logical Postgres backup using custom format (`pg_dump -Fc`) and retention pruning (design 14.7).
#
#   deploy/backup.sh [--compose-file deploy/docker-compose.prod.yml] [--project-directory DIR] [--project-name NAME] [--env-file deploy/.env.prod.local] [--out-dir deploy/backups] [--retention-days 14] [--kind scheduled|manual]
#
# Connects as `app_owner`, which owns `public` and holds SELECT + USAGE on `loco_queue`
# (review-a m11), so both application tables and `pg_loco_queue` are included cleanly.
set -euo pipefail
# Dumps hold all user PII and password hashes: owner-only directory and files.
umask 077

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

env_file="deploy/.env.prod.local"
env_file_explicit=0
compose_file="deploy/docker-compose.prod.yml"
compose_file_explicit=0
project_dir=""
project_name=""
out_dir="${BACKUP_DIR:-deploy/backups}"
retention_days="${BACKUP_RETENTION_DAYS:-14}"
backup_kind="${BACKUP_KIND:-scheduled}"

while [ $# -gt 0 ]; do
  case "$1" in
    --compose-file) compose_file="$2"; compose_file_explicit=1; shift 2 ;;
    --project-directory) project_dir="$2"; shift 2 ;;
    --project-name) project_name="$2"; shift 2 ;;
    --env-file) env_file="$2"; env_file_explicit=1; shift 2 ;;
    --out-dir) out_dir="$2"; shift 2 ;;
    --retention-days) retention_days="$2"; shift 2 ;;
    --kind) backup_kind="$2"; shift 2 ;;
    -h|--help) sed -n '2,8p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

case "$backup_kind" in
  scheduled|manual) ;;
  *) echo "invalid --kind '$backup_kind' (expected scheduled or manual)" >&2; exit 2 ;;
esac

if [ "$env_file_explicit" = 0 ] && { [ "$compose_file_explicit" = 1 ] || [ -n "$project_dir" ]; }; then
  [ -f "$env_file" ] || env_file=""
fi

if [ -n "$env_file" ]; then
  [ -f "$env_file" ] || { echo "env file not found: $env_file" >&2; exit 2; }
fi

compose_args=()
[ -n "$project_dir" ] && compose_args+=(--project-directory "$project_dir")
[ -n "$project_name" ] && compose_args+=(-p "$project_name")
IFS=',' read -ra _bk_cfs <<< "$compose_file"
for cf in "${_bk_cfs[@]}"; do
  cf="${cf#"${cf%%[![:space:]]*}"}"
  cf="${cf%"${cf##*[![:space:]]}"}"
  [ -n "$cf" ] || continue
  cf_path="$cf"
  if [[ "$cf_path" != /* ]] && [ -n "$project_dir" ]; then
    cf_path="${project_dir%/}/${cf_path}"
  fi
  [ -f "$cf_path" ] || { echo "compose file not found: $cf_path" >&2; exit 2; }
  compose_args+=(-f "$cf_path")
done
[ -n "$env_file" ] && compose_args+=(--env-file "$env_file")

compose() {
  docker compose "${compose_args[@]}" "$@"
}

env_val() {
  sed -n "s/^$1=//p" "$env_file" | head -n1 | tr -d '\r'
}

cfg_val() {
  local svc="$1" key="$2"
  if command -v jq >/dev/null 2>&1; then
    printf '%s' "$cfg_json" | jq -r --arg s "$svc" --arg k "$key" '.services[$s].environment[$k] // "" | tostring'
  else
    printf '%s' "$cfg_json" | python3 -c 'import json,sys; d=json.load(sys.stdin); v=d.get("services",{}).get(sys.argv[1],{}).get("environment",{}).get(sys.argv[2]); print("" if v is None else str(v))' "$svc" "$key"
  fi
}

if [ -n "$env_file" ]; then
  pg_db="$(env_val POSTGRES_DB)"
  owner_pw="$(env_val APP_OWNER_PASSWORD)"
  sslmode="$(env_val DB_SSLMODE)"
  db_host="$(env_val DB_HOST)"
else
  cfg_json="$(compose config --format json)"
  pg_db="$(cfg_val postgres POSTGRES_DB)"
  owner_pw="$(cfg_val postgres APP_OWNER_PASSWORD)"
  sslmode="$(cfg_val db-grants PGSSLMODE)"
  [ -n "$sslmode" ] || sslmode="$(cfg_val api DB_SSLMODE)"
  db_host="$(cfg_val db-grants PGHOST)"
  [ -n "$db_host" ] || db_host="$(cfg_val api DB_HOST)"
  if [ -z "$db_host" ] || [ -z "$sslmode" ]; then
    api_db_url="$(cfg_val api DATABASE_URL)"
    [ -n "$db_host" ] || db_host="$(printf '%s' "$api_db_url" | sed -n 's#^[^@]*@\([^:/?]*\).*#\1#p')"
    [ -n "$sslmode" ] || sslmode="$(printf '%s' "$api_db_url" | sed -n 's#.*[?&]sslmode=\([^&]*\).*#\1#p')"
  fi
fi
pg_db="${pg_db:-event_platform}"
sslmode="${sslmode:-require}"
db_host="${db_host:-postgres}"

[ -n "$owner_pw" ] || { echo "APP_OWNER_PASSWORD is empty (pass --env-file or inline Compose secrets override)" >&2; exit 2; }

if [ "$db_host" != "postgres" ]; then
  echo "refusing to run: DB_HOST='$db_host' is not the Compose 'postgres' service. This script runs" >&2
  echo "pg_dump inside that container; for managed Postgres use provider snapshots/PITR, or run" >&2
  echo "pg_dump against DB_HOST yourself (docs/runbooks/db-restore.md section 1)." >&2
  exit 2
fi

mkdir -p "$out_dir"
ts="$(date -u +%Y%m%dT%H%M%SZ)"
dump_file="$out_dir/${pg_db}_${ts}.dump"
tmp_file="${dump_file}.tmp"
trap 'rm -f "$tmp_file"' EXIT

start_epoch="$(date +%s)"
echo "backup: dumping database '$pg_db' -> $dump_file"

# Password and TLS mode pass through the environment (-e NAME, no value): never on a command line.
PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
  postgres pg_dump -U app_owner -Fc --no-owner --no-acl -d "$pg_db" > "$tmp_file"

[ -s "$tmp_file" ] || { echo "backup FAILED: dump file is empty" >&2; exit 1; }

# Verify archive header and table of contents before promoting.
toc="$(compose exec -T postgres pg_restore -l < "$tmp_file")"
grep -q "TABLE public events" <<<"$toc" || { echo "backup FAILED: 'events' missing from TOC" >&2; exit 1; }

mv "$tmp_file" "$dump_file"

calc_sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    echo "backup FAILED: neither sha256sum nor shasum is installed" >&2
    exit 1
  fi
}

dump_sha="$(calc_sha256_file "$dump_file")"
printf '%s  %s\n' "$dump_sha" "$(basename "$dump_file")" > "${dump_file}.sha256"

if [ "$retention_days" -gt 0 ] 2>/dev/null; then
  find "$out_dir" -maxdepth 1 -type f \( -name "${pg_db}_*.dump" -o -name "${pg_db}_*.dump.sha256" \) -mtime +"$retention_days" -delete
fi

end_epoch="$(date +%s)"
size_bytes="$(wc -c < "$dump_file" | tr -d ' ')"

has_backup_runs="$(PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
  postgres psql -X -tAc "SELECT to_regclass('public.backup_runs') IS NOT NULL" -U app_owner -d "$pg_db" | tr -d '[:space:]')"
if [ "$has_backup_runs" = "t" ]; then
  PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
    postgres psql -X -v ON_ERROR_STOP=1 -U app_owner -d "$pg_db" \
    -v kind="$backup_kind" -v sz="$size_bytes" -v sha="$dump_sha" <<'SQL'
INSERT INTO public.backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
VALUES (:'kind', now(), (:'sz')::bigint, :'sha', true);
DELETE FROM public.backup_runs WHERE completed_at < now() - interval '365 days';
SQL
fi

echo "backup OK: $dump_file (${size_bytes} bytes, sha256=${dump_sha}, $((end_epoch - start_epoch))s)"
