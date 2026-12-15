#!/usr/bin/env bash
# Full application data backup (PostgreSQL database + MinIO/S3 object storage).
#
# Usage:
#   deploy/backup-app.sh [OPTIONS]
#
# Modes:
#   Production (on server):
#     deploy/backup-app.sh --env-file deploy/.env.prod
#
#   Remote fetch from workstation (runs on server over SSH, downloads & verifies locally):
#     deploy/backup-app.sh --remote deploy@your-server.example --ssh-key your-key.pem --env-file deploy/.env.prod
#
#   Local dev stack (docker-compose.yml):
#     deploy/backup-app.sh --dev
#
# Options:
#   --compose-file CSV    Comma-separated Compose file(s) (default: deploy/docker-compose.prod.yml)
#   --project-directory DIR  Compose project directory (optional)
#   --project-name NAME   Compose project name (optional)
#   --env-file PATH       Env file for Compose substitution (pass "" for inline Compose without .env)
#   --dev                 Target the local development Compose stack (docker-compose.yml)
#   --out-dir DIR         Directory where backup archives are stored (default: deploy/backups)
#   --retention-days N    Remove app-backup-*.tar.gz* older than N days; 0 disables (default: 14)
#   --with-sql            Also include plain compressed SQL (db.sql.gz) alongside custom-format db.dump
#   --skip-storage        Dump PostgreSQL only; skip MinIO/S3 object storage snapshot
#   --remote USER@HOST    Run the backup on a remote VM over SSH and download the verified bundle
#   --ssh-key, -i PATH    SSH private key path for --remote
#   --remote-dir DIR      Remote repository directory for --remote (default: fcajdn-page)
#   --no-keep-remote      Remove the temporary remote backup files after verified local download
#   -h, --help            Show this help message
set -euo pipefail
umask 077
# Prevent Git Bash / MSYS2 from rewriting container paths like /bin/sh or /tmp/bucket-data.
export MSYS_NO_PATHCONV=1
export MSYS2_ARG_CONV_EXCL="*"

root="$(pwd)"
if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]}" ]; then
  cand="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  if [ -f "$cand/deploy/docker-compose.prod.yml" ] || [ -f "$cand/docker-compose.yml" ]; then
    root="$cand"
  fi
fi
cd "$root"

env_file=""
env_file_explicit=0
compose_file=""
project_dir=""
project_name=""
dev_mode=0
out_dir="${BACKUP_DIR:-deploy/backups}"
retention_days="${BACKUP_RETENTION_DAYS:-14}"
with_sql=0
skip_storage=0
remote_target=""
ssh_key=""
remote_dir="fcajdn-page"
keep_remote=1

while [ $# -gt 0 ]; do
  case "$1" in
    --compose-file) compose_file="$2"; shift 2 ;;
    --project-directory) project_dir="$2"; shift 2 ;;
    --project-name) project_name="$2"; shift 2 ;;
    --env-file) env_file="$2"; env_file_explicit=1; shift 2 ;;
    --dev) dev_mode=1; shift ;;
    --out-dir) out_dir="$2"; shift 2 ;;
    --retention-days) retention_days="$2"; shift 2 ;;
    --with-sql) with_sql=1; shift ;;
    --skip-storage) skip_storage=1; shift ;;
    --remote) remote_target="$2"; shift 2 ;;
    --ssh-key|-i) ssh_key="$2"; shift 2 ;;
    --remote-dir) remote_dir="$2"; shift 2 ;;
    --no-keep-remote) keep_remote=0; shift ;;
    -h|--help) sed -n '2,28p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

case "$retention_days" in
  ''|*[!0-9]*) echo "invalid --retention-days: $retention_days" >&2; exit 2 ;;
esac

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    echo "neither sha256sum nor shasum found" >&2
    exit 1
  fi
}

verify_sha256() {
  local sum_file="$1" target_file="$2" expected actual
  expected="$(awk '{print $1}' "$sum_file")"
  actual="$(sha256_file "$target_file")"
  if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
    echo "checksum verification FAILED for $target_file (expected=$expected actual=$actual)" >&2
    exit 1
  fi
}

read_env_var() {
  sed -n "s/^$1=//p" "$env_file" | tail -n1 | tr -d '\r' | sed 's/[[:space:]]\+#.*$//;s/[[:space:]]*$//;s/^["'"'"']//;s/["'"'"']$//'
}

cfg_val() {
  local svc="$1" key="$2"
  if [ -n "$env_file" ]; then
    read_env_var "$key"
    return 0
  fi
  if command -v jq >/dev/null 2>&1; then
    printf '%s' "$cfg_json" | jq -r --arg s "$svc" --arg k "$key" '.services[$s].environment[$k] // "" | tostring'
  else
    printf '%s' "$cfg_json" | python3 -c 'import json,sys; d=json.load(sys.stdin); v=d.get("services",{}).get(sys.argv[1],{}).get("environment",{}).get(sys.argv[2]); print("" if v is None else str(v))' "$svc" "$key"
  fi
}

# ---- Remote SSH orchestration mode ------------------------------------------------------------
if [ -n "$remote_target" ]; then
  [ "$dev_mode" = 0 ] || { echo "--remote cannot be combined with --dev" >&2; exit 2; }
  ssh_opts=(-o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new)
  if [ -n "$ssh_key" ]; then
    [ -f "$ssh_key" ] || { echo "SSH key not found: $ssh_key" >&2; exit 2; }
    ssh_opts+=(-i "$ssh_key")
  fi

  mkdir -p "$out_dir"
  remote_args=(--out-dir "deploy/backups" --retention-days "$retention_days")
  [ -n "$compose_file" ] && remote_args+=(--compose-file "$compose_file")
  [ -n "$project_dir" ] && remote_args+=(--project-directory "$project_dir")
  [ -n "$project_name" ] && remote_args+=(--project-name "$project_name")
  if [ "$env_file_explicit" = 1 ]; then
    remote_args+=(--env-file "$env_file")
  elif [ -n "$env_file" ]; then
    remote_args+=(--env-file "$env_file")
  fi
  [ "$with_sql" = 1 ] && remote_args+=(--with-sql)
  [ "$skip_storage" = 1 ] && remote_args+=(--skip-storage)

  quoted_args="$(printf ' %q' "${remote_args[@]}")"
  quoted_dir="$(printf '%q' "$remote_dir")"

  remote_log="$(mktemp)"
  tmp_archive=""
  tmp_sha=""
  trap 'rm -f "$remote_log" "$tmp_archive" "$tmp_sha"' EXIT

  echo "==> Running application backup on ${remote_target}:${remote_dir}"
  if ! tr -d '\r' < "${BASH_SOURCE[0]}" \
      | ssh "${ssh_opts[@]}" "$remote_target" \
          "rscript=\$(mktemp /tmp/backup-app.XXXXXX.sh); trap 'rm -f \"\$rscript\"' EXIT; cat > \"\$rscript\" && cd $quoted_dir && bash \"\$rscript\"$quoted_args < /dev/null" \
          > "$remote_log"; then
    cat "$remote_log" >&2
    exit 1
  fi
  cat "$remote_log"

  remote_archive="$(sed -n 's/^BACKUP_ARCHIVE=//p' "$remote_log" | tail -n1 | tr -d '\r')"
  remote_sha_file="$(sed -n 's/^BACKUP_SHA256_FILE=//p' "$remote_log" | tail -n1 | tr -d '\r')"
  [ -n "$remote_archive" ] && [ -n "$remote_sha_file" ] || {
    echo "failed to parse remote archive path from remote backup output" >&2
    exit 1
  }

  local_archive="$out_dir/$(basename "$remote_archive")"
  local_sha_file="$out_dir/$(basename "$remote_sha_file")"
  tmp_archive="${local_archive}.tmp"
  tmp_sha="${local_sha_file}.tmp"

  echo "==> Downloading backup archive -> $local_archive"
  scp "${ssh_opts[@]}" "${remote_target}:${remote_dir}/${remote_archive}" "$tmp_archive"
  scp "${ssh_opts[@]}" "${remote_target}:${remote_dir}/${remote_sha_file}" "$tmp_sha"

  verify_sha256 "$tmp_sha" "$tmp_archive"
  mv "$tmp_archive" "$local_archive"
  printf '%s  %s\n' "$(awk '{print $1}' "$tmp_sha")" "$(basename "$local_archive")" > "$local_sha_file"
  rm -f "$tmp_sha"
  chmod 600 "$local_archive" "$local_sha_file"

  if [ "$keep_remote" = 0 ]; then
    ssh "${ssh_opts[@]}" "$remote_target" "cd $quoted_dir && rm -f $(printf '%q' "$remote_archive") $(printf '%q' "$remote_sha_file")"
  fi

  if [ "$retention_days" -gt 0 ] 2>/dev/null; then
    find "$out_dir" -maxdepth 1 -type f -name "app-backup-*.tar.gz*" -mtime +"$retention_days" -delete
  fi

  size_bytes="$(wc -c < "$local_archive" | tr -d ' ')"
  echo "backup OK (downloaded): $local_archive (${size_bytes} bytes, sha256=$(awk '{print $1}' "$local_sha_file"))"
  exit 0
fi

# ---- Local / On-host Compose backup mode ------------------------------------------------------
if [ "$dev_mode" = 1 ]; then
  compose_args=(-f docker-compose.yml)
  pg_db="event_platform_development"
  pg_user="loco"
  pg_pw="loco"
  pg_ssl="disable"
  db_host="postgres"
  db_port="5432"
  storage_provider="minio"
  storage_bucket="${STORAGE_BUCKET:-event-platform-dev}"
  mc_user="${STORAGE_ACCESS_KEY_ID:-minioadmin}"
  mc_pw="${STORAGE_SECRET_ACCESS_KEY:-minioadmin}"
  minio_url="http://minio:9000"
  env_label="development"
else
  compose_file="${compose_file:-deploy/docker-compose.prod.yml}"
  if [ "$env_file_explicit" = 0 ] && [ "$compose_file" = "deploy/docker-compose.prod.yml" ] && [ -z "$project_dir" ]; then
    if [ -f "deploy/.env.prod" ]; then
      env_file="deploy/.env.prod"
    elif [ -f "deploy/.env.prod.local" ]; then
      env_file="deploy/.env.prod.local"
    fi
  fi
  if [ -n "$env_file" ]; then
    [ -f "$env_file" ] || { echo "env file not found: $env_file (pass --env-file PATH, --env-file \"\", or --dev)" >&2; exit 2; }
  fi

  compose_args=()
  [ -n "$project_dir" ] && compose_args+=(--project-directory "$project_dir")
  [ -n "$project_name" ] && compose_args+=(-p "$project_name")
  IFS=',' read -ra _ba_cfs <<< "$compose_file"
  for cf in "${_ba_cfs[@]}"; do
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

  cfg_json=""
  if [ -z "$env_file" ]; then
    cfg_json="$(docker compose "${compose_args[@]}" config --format json)"
  fi

  pg_db="$(cfg_val postgres POSTGRES_DB)"; pg_db="${pg_db:-event_platform}"
  pg_user="app_owner"
  pg_pw="$(cfg_val postgres APP_OWNER_PASSWORD)"
  pg_ssl="$(cfg_val db-grants PGSSLMODE)"
  [ -n "$pg_ssl" ] || pg_ssl="$(cfg_val api DB_SSLMODE)"
  db_host="$(cfg_val db-grants PGHOST)"
  [ -n "$db_host" ] || db_host="$(cfg_val api DB_HOST)"
  db_port="$(cfg_val db-grants PGPORT)"
  [ -n "$db_port" ] || db_port="$(cfg_val api DB_PORT)"
  if [ -z "$env_file" ] && { [ -z "$db_host" ] || [ -z "$db_port" ] || [ -z "$pg_ssl" ]; }; then
    api_db_url="$(cfg_val api DATABASE_URL)"
    [ -n "$db_host" ] || db_host="$(printf '%s' "$api_db_url" | sed -n 's#^[^@]*@\([^:/?]*\).*#\1#p')"
    [ -n "$db_port" ] || db_port="$(printf '%s' "$api_db_url" | sed -n 's#^[^@]*@[^:/?]*:\([0-9][0-9]*\).*#\1#p')"
    [ -n "$pg_ssl" ] || pg_ssl="$(printf '%s' "$api_db_url" | sed -n 's#.*[?&]sslmode=\([^&]*\).*#\1#p')"
  fi
  pg_ssl="${pg_ssl:-require}"
  db_host="${db_host:-postgres}"
  db_port="${db_port:-5432}"
  storage_provider="$(cfg_val api STORAGE_PROVIDER)"
  if [ -z "$storage_provider" ]; then
    if compose config --services 2>/dev/null | grep -qx 'minio'; then
      storage_provider="minio"
    else
      storage_provider="s3"
    fi
  fi
  storage_bucket="$(cfg_val api STORAGE_BUCKET)"
  mc_user="$(cfg_val minio MINIO_ROOT_USER)"
  [ -n "$mc_user" ] || mc_user="$(cfg_val api STORAGE_ACCESS_KEY_ID)"
  mc_pw="$(cfg_val minio MINIO_ROOT_PASSWORD)"
  [ -n "$mc_pw" ] || mc_pw="$(cfg_val api STORAGE_SECRET_ACCESS_KEY)"
  minio_url="http://minio:9000"
  app_host="$(cfg_val api HOST || true)"
  if [[ "$pg_db" == *_dev ]] || [[ "$app_host" == *dev.* ]] || [[ "$project_name" == *dev* ]]; then
    env_label="dev"
  else
    env_label="production"
  fi

  [ -n "$pg_pw" ] || { echo "APP_OWNER_PASSWORD is empty (pass --env-file or inline Compose secrets override)" >&2; exit 2; }
fi

compose() {
  if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "Docker daemon is not reachable from this shell; on Windows run deploy/backup-app.ps1 or Git Bash." >&2
    exit 1
  fi
  docker compose "${compose_args[@]}" "$@"
}

mkdir -p "$out_dir"
ts="$(date -u +%Y%m%dT%H%M%SZ)"
bundle_name="app-backup-${env_label}-${ts}"
stage_dir="$out_dir/.tmp-${bundle_name}-$$"
archive_tmp="$out_dir/.tmp-${bundle_name}.tar.gz"
archive_final="$out_dir/${bundle_name}.tar.gz"
sha_final="${archive_final}.sha256"

cleanup() {
  rm -rf "$stage_dir" "$archive_tmp"
}
trap cleanup EXIT

mkdir -p "$stage_dir"
start_epoch="$(date +%s)"

echo "==> [1/4] Dumping PostgreSQL database '$pg_db' (custom format)"
run_pg_exec() {
  local tool="$1"; shift
  if [ "$db_host" = "postgres" ]; then
    PGPASSWORD="$pg_pw" PGSSLMODE="$pg_ssl" compose exec -T -e PGPASSWORD -e PGSSLMODE postgres \
      "$tool" -U "$pg_user" -d "$pg_db" "$@" < /dev/null
  elif [ "$dev_mode" = 0 ] && compose config --services 2>/dev/null | grep -qx "db-grants"; then
    PGPASSWORD="$pg_pw" PGSSLMODE="$pg_ssl" compose run -T --rm --no-deps \
      -e PGPASSWORD -e PGSSLMODE --entrypoint "$tool" db-grants \
      -h "$db_host" -p "$db_port" -U "$pg_user" -d "$pg_db" "$@" < /dev/null
  elif command -v "$tool" >/dev/null 2>&1; then
    PGPASSWORD="$pg_pw" PGSSLMODE="$pg_ssl" "$tool" -h "$db_host" -p "$db_port" -U "$pg_user" -d "$pg_db" "$@" < /dev/null
  else
    echo "unable to run $tool against external DB_HOST=$db_host (install postgresql client or use Compose)" >&2
    exit 1
  fi
}

run_pg_exec pg_dump -Fc --no-owner --no-acl > "$stage_dir/db.dump"
[ -s "$stage_dir/db.dump" ] || { echo "backup FAILED: db.dump is empty" >&2; exit 1; }

if [ "$db_host" = "postgres" ]; then
  compose exec -T postgres pg_restore -l < "$stage_dir/db.dump" > "$stage_dir/db.toc"
elif command -v pg_restore >/dev/null 2>&1; then
  pg_restore -l "$stage_dir/db.dump" > "$stage_dir/db.toc"
else
  compose run -T --rm --no-deps --entrypoint pg_restore db-grants -l < "$stage_dir/db.dump" > "$stage_dir/db.toc"
fi

grep -q "TABLE public events" "$stage_dir/db.toc" || { echo "backup FAILED: 'events' missing from db.toc" >&2; exit 1; }
grep -q "TABLE public users" "$stage_dir/db.toc" || { echo "backup FAILED: 'users' missing from db.toc" >&2; exit 1; }

if [ "$with_sql" = 1 ]; then
  echo "    also dumping compressed plain SQL (db.sql.gz)"
  run_pg_exec pg_dump --no-owner --no-acl | gzip -c > "$stage_dir/db.sql.gz"
  [ -s "$stage_dir/db.sql.gz" ] || { echo "backup FAILED: db.sql.gz is empty" >&2; exit 1; }
fi

echo "==> [2/4] Recording non-secret database row counts"
if grep -q "TABLE public user_sessions" "$stage_dir/db.toc"; then
  sessions_expr="(SELECT count(*) FROM public.user_sessions)::text"
else
  sessions_expr="'absent'"
fi
row_counts="$(
  run_pg_exec psql -X -tAc "
    SELECT 'users=' || (SELECT count(*) FROM public.users)
        || ' events=' || (SELECT count(*) FROM public.events)
        || ' participations=' || (SELECT count(*) FROM public.event_participations)
        || ' attendee_applications=' || (SELECT count(*) FROM public.attendee_applications)
        || ' speaker_submissions=' || (SELECT count(*) FROM public.speaker_submissions)
        || ' submission_files=' || (SELECT count(*) FROM public.speaker_submission_files)
        || ' avatars=' || (SELECT count(*) FROM public.user_avatars)
        || ' event_banners=' || (SELECT count(*) FROM public.event_banners)
        || ' user_sessions=' || ${sessions_expr}
        || ' outbox_events=' || (SELECT count(*) FROM public.outbox_events)
        || ' email_notifications=' || (SELECT count(*) FROM public.email_notifications)
        || ' admin_audit_logs=' || (SELECT count(*) FROM public.admin_audit_logs)
        || ' migrations=' || (SELECT count(*) FROM public.seaql_migrations);
  " | tr -d '\r' | tail -n1
)"

storage_summary="skipped"
if [ "$skip_storage" = 0 ]; then
  echo "==> [3/4] Snapshotting object storage ($storage_provider / bucket=$storage_bucket)"
  if [ "$storage_provider" = "minio" ]; then
    [ -n "$storage_bucket" ] && [ -n "$mc_user" ] && [ -n "$mc_pw" ] || {
      echo "MinIO bucket/credentials missing for object storage backup" >&2
      exit 2
    }
    minio_profile_args=()
    if [ "$dev_mode" = 0 ] && ! compose config --services 2>/dev/null | grep -qx 'minio'; then
      minio_profile_args=(--profile minio)
    fi
    compose "${minio_profile_args[@]}" run -T --rm --no-deps \
      -e "MC_BACKUP_URL=$minio_url" \
      -e "MC_BACKUP_USER=$mc_user" \
      -e "MC_BACKUP_PASS=$mc_pw" \
      -e "MC_BACKUP_BUCKET=$storage_bucket" \
      --entrypoint /bin/sh minio-init -c '
        set -eu
        export HOME=/tmp MC_CONFIG_DIR=/tmp/.mc
        mc alias set src "$MC_BACKUP_URL" "$MC_BACKUP_USER" "$MC_BACKUP_PASS" >/dev/null
        mkdir -p /tmp/bucket-data
        if mc stat "src/$MC_BACKUP_BUCKET" >/dev/null 2>&1; then
          mc mirror --quiet --overwrite "src/$MC_BACKUP_BUCKET" /tmp/bucket-data >/dev/null
        fi
        tar -czf - -C /tmp/bucket-data .
      ' > "$stage_dir/storage.tar.gz"
    [ -s "$stage_dir/storage.tar.gz" ] || { echo "backup FAILED: storage.tar.gz is empty" >&2; exit 1; }
    storage_toc="$(tar -tzf "$stage_dir/storage.tar.gz")" || {
      echo "backup FAILED: storage.tar.gz is not a valid gzip tar archive" >&2
      exit 1
    }
    printf '%s\n' "$storage_toc" | sed 's#^\./##' | grep -v '^$' > "$stage_dir/storage.manifest.txt" || : > "$stage_dir/storage.manifest.txt"
    storage_du="$(
      compose "${minio_profile_args[@]}" run -T --rm --no-deps \
        -e "MC_BACKUP_URL=$minio_url" \
        -e "MC_BACKUP_USER=$mc_user" \
        -e "MC_BACKUP_PASS=$mc_pw" \
        -e "MC_BACKUP_BUCKET=$storage_bucket" \
        --entrypoint /bin/sh minio-init -c '
          set -eu
          export HOME=/tmp MC_CONFIG_DIR=/tmp/.mc
          mc alias set src "$MC_BACKUP_URL" "$MC_BACKUP_USER" "$MC_BACKUP_PASS" >/dev/null
          mc du "src/$MC_BACKUP_BUCKET" 2>/dev/null || echo "0B	0 objects	missing"
        ' | tail -n1 | tr -d '\r'
    )"
    storage_summary="minio bucket=$storage_bucket ($storage_du)"
  elif command -v aws >/dev/null 2>&1 && [ -n "$storage_bucket" ]; then
    mkdir -p "$stage_dir/s3-objects"
    endpoint_args=()
    ep="$(cfg_val api STORAGE_ENDPOINT || true)"
    [ -n "$ep" ] && endpoint_args=(--endpoint-url "$ep")
    AWS_ACCESS_KEY_ID="$(cfg_val api STORAGE_ACCESS_KEY_ID)" \
    AWS_SECRET_ACCESS_KEY="$(cfg_val api STORAGE_SECRET_ACCESS_KEY)" \
    AWS_DEFAULT_REGION="$(cfg_val api STORAGE_REGION)" \
      aws s3 sync "${endpoint_args[@]}" --no-progress "s3://${storage_bucket}" "$stage_dir/s3-objects"
    tar -czf "$stage_dir/storage.tar.gz" -C "$stage_dir/s3-objects" .
    find "$stage_dir/s3-objects" -type f | sed "s#^$stage_dir/s3-objects/##" | sort > "$stage_dir/storage.manifest.txt"
    rm -rf "$stage_dir/s3-objects"
    storage_summary="s3 bucket=$storage_bucket objects=$(wc -l < "$stage_dir/storage.manifest.txt" | tr -d ' ')"
  else
    echo "backup FAILED: STORAGE_PROVIDER='$storage_provider' requires 'aws' CLI or --skip-storage" >&2
    exit 1
  fi
else
  echo "==> [3/4] Skipping object storage (--skip-storage)"
fi

echo "==> [4/4] Writing manifest, checksums, and archive"
git_sha="unknown"
if command -v git >/dev/null 2>&1 && [ -d "$root/.git" ]; then
  git_sha="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
fi

cat > "$stage_dir/manifest.txt" <<EOF
created_at_utc=$ts
environment=$env_label
git_sha=$git_sha
database=$pg_db
db_counts=$row_counts
storage=$storage_summary
EOF

(
  cd "$stage_dir"
  for f in *; do
    [ -f "$f" ] && printf '%s  %s\n' "$(sha256_file "$f")" "$f"
  done > SHA256SUMS
)

tar -czf "$archive_tmp" -C "$stage_dir" .
tar -tzf "$archive_tmp" >/dev/null

mv "$archive_tmp" "$archive_final"
printf '%s  %s\n' "$(sha256_file "$archive_final")" "$(basename "$archive_final")" > "$sha_final"
chmod 600 "$archive_final" "$sha_final"

if [ "$retention_days" -gt 0 ] 2>/dev/null; then
  find "$out_dir" -maxdepth 1 -type f -name "app-backup-*.tar.gz*" -mtime +"$retention_days" -delete
fi

end_epoch="$(date +%s)"
size_bytes="$(wc -c < "$archive_final" | tr -d ' ')"
echo "backup OK: $archive_final (${size_bytes} bytes, $((end_epoch - start_epoch))s)"
echo "  db_counts: $row_counts"
echo "  storage:   $storage_summary"
echo "BACKUP_ARCHIVE=$archive_final"
echo "BACKUP_SHA256_FILE=$sha_final"
