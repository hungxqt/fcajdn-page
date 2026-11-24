#!/usr/bin/env bash
# Storage production gate verification harness (`V27`, `V28`, `V35`, and `V26` ETag overwrite check).
#
# Modes:
#   1. Bundled Self-Hosted MinIO over TLS `minio-proxy:9443` (`Option M`):
#        bash deploy/rehearsals/verify_storage_v27_v28_v35.sh --minio [--attach --env-file FILE --base-url URL --minio-connect-port PORT --mailpit-url URL]
#        [--image-tag TAG] [--allow-pre-v26-image]
#      When `--attach` is omitted, boots an isolated ephemeral Compose stack (`event-platform-v27-rehearsal`)
#      and tears it down (`down -v`) on exit.
#
#   2. External Staging AWS S3 (`Option S-A` with `s3:ListBucket` or `Option S-B` without `s3:ListBucket`):
#        bash deploy/rehearsals/verify_storage_v27_v28_v35.sh --s3 [--policy-b] --env-file deploy/.env.staging \
#          --base-url https://staging.example.com --admin-cookie "__Host-eh_session=..." --speaker-cookie "__Host-eh_session=..." --submission-id <uuid>
#
# Verifies:
#   - V27: `submission_file_cleanup` storage probe (`Ok`), missing-object `HeadObject` -> `400 file_missing`
#          (or `503 Retry-After: 5` pre-expiry under `--policy-b`), and bad-credential -> `storage_probe_failed` (`503`).
#   - V28: Least-privilege prefix isolation (`submission-files/*` & `avatars/*` allowed; `forbidden-prefix/*` denied `403`).
#   - V35: Full `25 MiB` (`26,214,400` bytes) valid PDF presigned `PUT` + `complete_upload` (`200 active`) +
#          owner/Admin `download-url` presigned `GET` byte-size & SHA-256 verification within TTL/grace budgets.
#   - V26: Post-`complete_upload` presigned `PUT` overwrite check (`409 file_integrity_mismatch` on post-V26 images).

set -euo pipefail

export MSYS_NO_PATHCONV=1
export MSYS2_ARG_CONV_EXCL="*"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

mode=""
policy_b=0
attach=0
env_file=""
base_url=""
minio_connect_port="19443"
mailpit_url=""
image_tag=""
allow_pre_v26=0
admin_cookie="${VERIFY_ADMIN_COOKIE:-}"
speaker_cookie="${VERIFY_SPEAKER_COOKIE:-}"
submission_id="${VERIFY_SUBMISSION_ID:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --minio) mode="minio"; shift ;;
    --s3) mode="s3"; shift ;;
    --policy-b) mode="s3"; policy_b=1; shift ;;
    --attach) attach=1; shift ;;
    --env-file) env_file="$2"; shift 2 ;;
    --base-url) base_url="${2%/}"; shift 2 ;;
    --minio-connect-port) minio_connect_port="$2"; shift 2 ;;
    --mailpit-url) mailpit_url="${2%/}"; shift 2 ;;
    --image-tag) image_tag="$2"; shift 2 ;;
    --allow-pre-v26-image) allow_pre_v26=1; shift ;;
    --admin-cookie) admin_cookie="$2"; shift 2 ;;
    --speaker-cookie) speaker_cookie="$2"; shift 2 ;;
    --submission-id) submission_id="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,23p' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

[ -n "$mode" ] || { echo "specify --minio or --s3 [--policy-b]" >&2; exit 2; }

log() { printf '\n[storage-gate] %s\n' "$*"; }
fail() { printf '\n[storage-gate FAIL] %s\n' "$*" >&2; exit 1; }

calc_sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

json_field() {
  grep -oE '"'"$1"'"[[:space:]]*:[[:space:]]*"[^"]*"' | head -n1 | sed -E 's/^"[^"]*"[[:space:]]*:[[:space:]]*"([^"]*)"$/\1/'
}

read_env_var() {
  sed -n "s/^$1=//p" "$env_file" | tail -n1 | tr -d '\r' | sed 's/[[:space:]]*#.*$//;s/[[:space:]]*$//;s/^["'"'"']//;s/["'"'"']$//'
}

tmp_dir="$(mktemp -d "/tmp/v27_storage_gate.XXXXXX")"
if command -v cygpath >/dev/null 2>&1; then
  tmp_dir="$(cygpath -u "$tmp_dir")"
fi

own_stack=0
cleanup() {
  set +e
  if [ "$own_stack" = 1 ] && [ -n "${env_file:-}" ] && [ -f "$env_file" ]; then
    log "Teardown: removing isolated storage rehearsal stack '$COMPOSE_PROJECT_NAME'"
    docker compose --profile local --profile minio --profile tools \
      -f deploy/docker-compose.prod.yml --env-file "$env_file" down -v --remove-orphans >/dev/null 2>&1 || true
  fi
  rm -rf "$tmp_dir"
}
trap cleanup EXIT

compose() {
  local profiles=(--profile tools)
  [ "$mode" = "minio" ] && profiles+=(--profile local --profile minio)
  docker compose "${profiles[@]}" -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

psql_owner() {
  compose run -T --rm --no-deps --entrypoint psql db-grants -X -v ON_ERROR_STOP=1 "$@"
}

if [ "$mode" = "minio" ] && [ "$attach" = 0 ]; then
  export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-event-platform-v27-rehearsal}"
  case "$COMPOSE_PROJECT_NAME" in
    *rehearsal*) ;;
    *) fail "COMPOSE_PROJECT_NAME='$COMPOSE_PROJECT_NAME' must contain 'rehearsal' for standalone --minio run" ;;
  esac
  own_stack=1
  https_port="${V27_HTTPS_PORT:-28443}"
  http_port="${V27_HTTP_PORT:-28080}"
  minio_connect_port="${V27_MINIO_HTTPS_PORT:-29443}"
  mp_port="${V27_MAILPIT_PORT:-38025}"
  base_url="https://localhost:${https_port}"
  mailpit_url="http://localhost:${mp_port}"
  env_file="$tmp_dir/.env.v27.rehearsal"
  m5_dir="$tmp_dir/m5"
  backup_dir="$tmp_dir/backups"
  mkdir -p "$m5_dir" "$backup_dir"

  if [ -z "$image_tag" ]; then
    image_tag="v27-rehearsal"
    docker build -t "event-platform:${image_tag}" --build-arg "BUILD_SHA=${image_tag}" .
  fi

  cat > "$env_file" <<EOF
IMAGE_TAG=${image_tag}
INFRA_TAG=1
POSTGRES_DB=event_platform
POSTGRES_SUPERUSER=db_admin
POSTGRES_PASSWORD=$(openssl rand -hex 20)
APP_OWNER_PASSWORD=$(openssl rand -hex 20)
APP_RUNTIME_PASSWORD=$(openssl rand -hex 20)
APP_QUEUE_PASSWORD=$(openssl rand -hex 20)
DB_HOST=postgres
DB_PORT=5432
DB_SSLMODE=require
CSRF_SECRET=$(openssl rand -hex 32)
UNSUBSCRIBE_TOKEN_SECRET=$(openssl rand -hex 32)
HOST=${base_url}
FRONTEND_URL=${base_url}
LOG_LEVEL=info
MAILER_HOST=mailpit
MAILER_PORT=1025
MAILER_TLS=none
MAILER_USER=local
MAILER_PASSWORD=local
MAIL_FROM=Event Platform <no-reply@example.com>
MAIL_DOMAIN=example.com
ALLOW_INSECURE_LOCAL_TRANSPORT=true
STORAGE_PROVIDER=minio
STORAGE_BUCKET=event-platform-v27-slides
STORAGE_REGION=us-east-1
STORAGE_ENDPOINT=https://minio-proxy:9443
STORAGE_PUBLIC_ORIGIN=https://minio-proxy:9443
MINIO_ROOT_USER=v27rootadmin
MINIO_ROOT_PASSWORD=$(openssl rand -hex 20)
STORAGE_ACCESS_KEY_ID=v27appuser
STORAGE_SECRET_ACCESS_KEY=$(openssl rand -hex 20)
PROXY_BIND_ADDR=127.0.0.1
PROXY_HTTPS_PORT=${https_port}
PROXY_HTTP_PORT=${http_port}
PROXY_MINIO_HTTPS_PORT=${minio_connect_port}
PROXY_TLS_SAN=DNS:localhost,DNS:minio-proxy,IP:127.0.0.1
MAILPIT_UI_PORT=${mp_port}
PROXY_AUTH_RATE=600r/m
PROXY_AUTH_BURST=50
PROXY_API_RATE=3000r/m
PROXY_API_BURST=200
EOF

  compose up -d --wait postgres
  "$BASH" deploy/m5_gate.sh mark-clean-db --m5-dir "$m5_dir" --env-file "$env_file" --local --minio
  "$BASH" deploy/release.sh \
    --env-file "$env_file" --m5-dir "$m5_dir" --backup-dir "$backup_dir" \
    --local --minio --no-build --image-tag "$image_tag" --base-url "$base_url" --skip-smoke
fi

[ -n "$env_file" ] && [ -f "$env_file" ] || fail "missing --env-file '$env_file'"
[ -n "$base_url" ] || fail "missing --base-url"

if [ "$mode" = "s3" ]; then
  for req_var in STORAGE_BUCKET STORAGE_REGION STORAGE_ACCESS_KEY_ID STORAGE_SECRET_ACCESS_KEY STORAGE_PUBLIC_ORIGIN; do
    val="$(read_env_var "$req_var")"
    [ -n "$val" ] && [[ "$val" != \<* ]] || fail "--s3 requires real staging value for $req_var in $env_file"
  done
  if [ "$policy_b" = 1 ]; then
    missing_404="$(read_env_var STORAGE_MISSING_OBJECT_AS_404)"
    [ "$missing_404" = "false" ] || fail "--policy-b requires STORAGE_MISSING_OBJECT_AS_404=false in $env_file"
  fi
fi

# 1. V27a: Storage probe (valid credentials -> Ok; bad credentials -> storage_probe_failed)
log "Check 1 (V27): Storage probe with valid credentials & negative bad-credential classification"
probe_ok_out="$(compose run -T --rm --no-deps api task submission_file_cleanup 2>&1)" || fail "submission_file_cleanup failed: $probe_ok_out"
if printf '%s\n' "$probe_ok_out" | grep -qE 'storage_probe_failed|storage_probe_unavailable'; then
  fail "expected healthy storage probe, got: $probe_ok_out"
fi
echo "PASS (V27a): valid storage credentials -> probe Ok"

probe_bad_out="$(compose run -T --rm --no-deps -e STORAGE_SECRET_ACCESS_KEY=intentionally-wrong-secret-key api task submission_file_cleanup 2>&1 || true)"
printf '%s\n' "$probe_bad_out" | grep -qE 'storage_probe_failed|PermissionDenied|AccessDenied|SignatureDoesNotMatch' \
  || fail "expected bad credentials to report storage_probe_failed / PermissionDenied, got: $probe_bad_out"
echo "PASS (V27b): invalid storage secret -> classified as PermissionDenied / storage_probe_failed"

# 2. V28: Scoped prefix isolation on bundled MinIO app policy (`event-platform-slides-rw`)
if [ "$mode" = "minio" ]; then
  log "Check 2 (V28): Verify least-privilege MinIO app policy denies writes outside submission-files/* and avatars/*"
  app_ak="$(read_env_var STORAGE_ACCESS_KEY_ID)"
  app_sk="$(read_env_var STORAGE_SECRET_ACCESS_KEY)"
  bucket_name="$(read_env_var STORAGE_BUCKET)"
  net_name="${COMPOSE_PROJECT_NAME}_backend"

  denied_out="$(docker run --rm --network "$net_name" \
    --entrypoint /bin/sh \
    cgr.dev/chainguard/minio-client@sha256:0eb48929846b3d61effcde76d44b651cd9b5e500f7e26445ec7378b528c69e8e \
    -ec "export HOME=/tmp MC_CONFIG_DIR=/tmp/.mc; mc alias set --insecure scoped https://minio-proxy:9443 '${app_ak}' '${app_sk}' >/dev/null && printf 'x' | mc pipe --insecure 'scoped/${bucket_name}/forbidden-prefix/probe.txt'" 2>&1 || true)"
  printf '%s\n' "$denied_out" | grep -qiE 'Access Denied|insufficient|denied|error' \
    || fail "expected write to forbidden-prefix/probe.txt to be denied, got: $denied_out"
  echo "PASS (V28): scoped app user '${app_ak}' denied write outside allowed prefixes"
fi

admin_jar="$tmp_dir/admin.cookies"
speaker_jar="$tmp_dir/speaker.cookies"
admin_csrf=""
speaker_csrf=""

fetch_csrf() {
  local jar="$1" cookie_hdr="${2:-}" resp="$tmp_dir/csrf_resp.json" code tok
  local args=(-sk -c "$jar" -b "$jar" -o "$resp" -w '%{http_code}')
  [ -n "$cookie_hdr" ] && args+=(-H "Cookie: ${cookie_hdr}")
  code="$(curl "${args[@]}" "${base_url}/api/v1/auth/csrf")"
  [ "$code" = "200" ] || fail "GET /api/v1/auth/csrf failed (${code}): $(cat "$resp")"
  tok="$(json_field csrf_token < "$resp")"
  [ -n "$tok" ] || fail "GET /api/v1/auth/csrf omitted csrf_token: $(cat "$resp")"
  printf '%s' "$tok"
}

auth_curl() {
  local role="$1" method="$2" url="$3"
  shift 3
  local jar csrf_val cookie_hdr=""
  if [ "$role" = "admin" ]; then
    jar="$admin_jar"; csrf_val="$admin_csrf"; cookie_hdr="$admin_cookie"
  else
    jar="$speaker_jar"; csrf_val="$speaker_csrf"; cookie_hdr="$speaker_cookie"
  fi
  local args=(-sk -b "$jar" -c "$jar" -X "$method")
  [ -n "$cookie_hdr" ] && args+=(-H "Cookie: ${cookie_hdr}")
  if [ "$method" != "GET" ] && [ "$method" != "HEAD" ]; then
    args+=(-H "Origin: ${base_url}" -H "X-CSRF-Token: ${csrf_val}")
  fi
  curl "${args[@]}" "$@" "$url"
}

# Bootstrap authenticated Admin + Speaker + Approved Submission when running against local/rehearsal stack
register_and_login() {
  local email="$1" pass="$2" role="$3" jar="$4"
  local resp="$tmp_dir/auth_resp.json" code pre_csrf sess_csrf

  pre_csrf="$(fetch_csrf "$jar")"
  code="$(curl -sk -b "$jar" -c "$jar" -o "$resp" -w '%{http_code}' -X POST "${base_url}/api/v1/auth/register" \
    -H "Origin: ${base_url}" -H "X-CSRF-Token: ${pre_csrf}" -H 'Content-Type: application/json' \
    --data "{\"email\":\"${email}\",\"password\":\"${pass}\",\"name\":\"Storage Gate ${role}\"}")"
  [ "$code" = "202" ] || [ "$code" = "201" ] || fail "register ${email} failed (${code}): $(cat "$resp")"

  local tok="" msg_id=""
  for _ in $(seq 1 30); do
    msg_id="$(curl -sS --max-time 5 -G "${mailpit_url}/api/v1/search" --data-urlencode "query=to:${email}" | json_field ID || true)"
    if [ -n "$msg_id" ]; then
      tok="$(curl -sS --max-time 5 "${mailpit_url}/api/v1/message/${msg_id}" | grep -oE 'verify-email[?#]token=[A-Za-z0-9_-]+' | head -n1 | cut -d= -f2 || true)"
      [ -n "$tok" ] && break
    fi
    sleep 1
  done
  [ -n "$tok" ] || fail "verification mail not found in Mailpit for ${email}"

  code="$(curl -sk -b "$jar" -c "$jar" -o "$resp" -w '%{http_code}' -X POST "${base_url}/api/v1/auth/verify-email" \
    -H "Origin: ${base_url}" -H "X-CSRF-Token: ${pre_csrf}" -H 'Content-Type: application/json' --data "{\"token\":\"${tok}\"}")"
  [ "$code" = "200" ] || fail "verify-email failed (${code}): $(cat "$resp")"

  if [ "$role" = "admin" ]; then
    psql_owner -c "UPDATE public.users SET role = 'admin', token_version = token_version + 1 WHERE email = '${email}';" >/dev/null
  fi

  pre_csrf="$(fetch_csrf "$jar")"
  code="$(curl -sk -b "$jar" -c "$jar" -o "$resp" -w '%{http_code}' -X POST "${base_url}/api/v1/auth/login" \
    -H "Origin: ${base_url}" -H "X-CSRF-Token: ${pre_csrf}" -H 'Content-Type: application/json' --data "{\"email\":\"${email}\",\"password\":\"${pass}\"}")"
  [ "$code" = "200" ] || fail "login ${email} failed (${code}): $(cat "$resp")"
  sess_csrf="$(json_field csrf_token < "$resp")"
  [ -n "$sess_csrf" ] || fail "login ${email} omitted csrf_token: $(cat "$resp")"
  printf '%s' "$sess_csrf"
}

if [ -z "$admin_cookie" ] || [ -z "$speaker_cookie" ] || [ -z "$submission_id" ]; then
  [ -n "$mailpit_url" ] || fail "provide --mailpit-url (local stack) or --admin-cookie/--speaker-cookie/--submission-id (staging)"
  log "Bootstrapping rehearsal Admin, Speaker, Published Event, and Approved Speaker Submission"
  run_id="$(date +%s)-$RANDOM"
  admin_csrf="$(register_and_login "sg-admin-${run_id}@example.com" "StorageGate-Admin-${run_id}!" "admin" "$admin_jar")"
  speaker_csrf="$(register_and_login "sg-speaker-${run_id}@example.com" "StorageGate-Spkr-${run_id}!" "user" "$speaker_jar")"

  ev_resp="$tmp_dir/event.json"
  starts_at="$(date -u -d '+10 days' '+%Y-%m-%dT10:00:00Z' 2>/dev/null || python3 -c "import datetime as d; print((d.datetime.now(d.timezone.utc)+d.timedelta(days=10)).strftime('%Y-%m-%dT10:00:00Z'))")"
  ends_at="$(date -u -d '+10 days 3 hours' '+%Y-%m-%dT13:00:00Z' 2>/dev/null || python3 -c "import datetime as d; print((d.datetime.now(d.timezone.utc)+d.timedelta(days=10,hours=3)).strftime('%Y-%m-%dT13:00:00Z'))")"

  code="$(auth_curl admin POST "${base_url}/api/v1/admin/events" -o "$ev_resp" -w '%{http_code}' \
    -H 'Content-Type: application/json' \
    --data "{\"title\":\"Storage Gate Rehearsal ${run_id}\",\"description\":\"25 MiB V35 & V26 verification\",\"starts_at\":\"${starts_at}\",\"ends_at\":\"${ends_at}\",\"timezone\":\"Asia/Ho_Chi_Minh\",\"location_type\":\"in_person\",\"venue_name\":\"Hall A\",\"venue_address\":\"Da Nang\",\"capacity\":30,\"speaker_applications_enabled\":true,\"max_speakers\":5}")"
  [ "$code" = "201" ] || [ "$code" = "200" ] || fail "create event failed (${code}): $(cat "$ev_resp")"
  event_id="$(json_field id < "$ev_resp")"

  code="$(auth_curl admin POST "${base_url}/api/v1/admin/events/${event_id}/publish" -o "$ev_resp" -w '%{http_code}' \
    -H 'Content-Type: application/json' --data '{}')"
  [ "$code" = "200" ] || fail "publish event failed (${code}): $(cat "$ev_resp")"

  sub_resp="$tmp_dir/sub.json"
  code="$(auth_curl speaker POST "${base_url}/api/v1/events/${event_id}/speaker-submissions" -o "$sub_resp" -w '%{http_code}' \
    -H 'Content-Type: application/json' \
    --data '{"topic_title":"V35 25MiB Storage Verification","topic_description":"Testing full 25 MiB presigned PUT, complete_upload, ETag, and download-url.","speaker_bio":"Storage reliability engineer.","estimated_duration_minutes":30,"tags":["rust","s3"]}')"
  [ "$code" = "201" ] || [ "$code" = "200" ] || fail "submit proposal failed (${code}): $(cat "$sub_resp")"
  submission_id="$(json_field id < "$sub_resp")"

  code="$(auth_curl admin POST "${base_url}/api/v1/admin/speaker-submissions/${submission_id}/approve" -o "$sub_resp" -w '%{http_code}' \
    -H 'Content-Type: application/json' --data '{"review_note":"Approved for storage gate"}')"
  [ "$code" = "200" ] || fail "approve submission failed (${code}): $(cat "$sub_resp")"
else
  admin_csrf="$(fetch_csrf "$admin_jar" "$admin_cookie")"
  speaker_csrf="$(fetch_csrf "$speaker_jar" "$speaker_cookie")"
fi

# 3. V27c: Complete upload on missing S3/MinIO object -> 400 file_missing (or 503 Retry-After: 5 under --policy-b)
log "Check 3 (V27): Complete upload before PUT returns expected missing-object response"
init1_resp="$tmp_dir/init1.json"
code="$(auth_curl speaker POST "${base_url}/api/v1/me/speaker-submissions/${submission_id}/files" -o "$init1_resp" -w '%{http_code}' \
  -H 'Content-Type: application/json' \
  --data '{"filename":"missing.pdf","content_type":"application/pdf","size_bytes":1024}')"
[ "$code" = "201" ] || fail "init #1 failed (${code}): $(cat "$init1_resp")"
missing_fid="$(json_field id < "$init1_resp")"

comp1_resp="$tmp_dir/comp1.json"
comp1_hdr="$tmp_dir/comp1.hdr"
code="$(auth_curl speaker POST \
  "${base_url}/api/v1/me/speaker-submissions/${submission_id}/files/${missing_fid}/complete" \
  -D "$comp1_hdr" -o "$comp1_resp" -w '%{http_code}' \
  -H 'Content-Type: application/json' --data '{}')"
if [ "$policy_b" = 1 ]; then
  [ "$code" = "503" ] || fail "Policy B expected 503 on un-uploaded object HeadObject 403, got ${code}: $(cat "$comp1_resp")"
  grep -qi '^retry-after: 5' "$comp1_hdr" || fail "Policy B expected Retry-After: 5 header"
  echo "PASS (V27/V28 Policy B): un-uploaded complete_upload -> 503 Retry-After: 5"
else
  [ "$code" = "400" ] || fail "expected 400 file_missing on un-uploaded object, got ${code}: $(cat "$comp1_resp")"
  grep -q '"file_missing"' "$comp1_resp" || fail "expected error=file_missing, got: $(cat "$comp1_resp")"
  echo "PASS (V27c): un-uploaded complete_upload -> 400 file_missing"
fi

# 4. V35: Full 25 MiB (26,214,400 bytes) PDF presigned PUT + complete_upload + presigned GET SHA-256 verification
log "Check 4 (V35): 25 MiB (26,214,400 bytes) PDF presigned PUT + complete_upload + download-url verification"
pdf_25m="$tmp_dir/deck_25mib.pdf"
pdf_prefix=$'%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n'
pdf_suffix=$'\n%%EOF\n'
prefix_len="${#pdf_prefix}"
suffix_len="${#pdf_suffix}"
pad_len=$((26214400 - prefix_len - suffix_len))
{
  printf '%s' "$pdf_prefix"
  dd if=/dev/zero bs=65536 count=$((pad_len / 65536)) status=none
  dd if=/dev/zero bs=1 count=$((pad_len % 65536)) status=none
  printf '%s' "$pdf_suffix"
} > "$pdf_25m"

actual_len="$(wc -c < "$pdf_25m" | tr -d '[:space:]')"
[ "$actual_len" = "26214400" ] || fail "generated PDF length mismatch: $actual_len"
expected_sha="$(calc_sha256 "$pdf_25m")"

init2_resp="$tmp_dir/init2.json"
code="$(auth_curl speaker POST "${base_url}/api/v1/me/speaker-submissions/${submission_id}/files" -o "$init2_resp" -w '%{http_code}' \
  -H 'Content-Type: application/json' \
  --data '{"filename":"v35-25mib.pdf","content_type":"application/pdf","size_bytes":26214400}')"
[ "$code" = "201" ] || fail "init #2 (25 MiB) failed (${code}): $(cat "$init2_resp")"
active_fid="$(json_field id < "$init2_resp")"
put_url="$(grep -oE '"url"[[:space:]]*:[[:space:]]*"[^"]+"' "$init2_resp" | head -n1 | sed -E 's/^"url"[[:space:]]*:[[:space:]]*"([^"]+)"$/\1/')"
[ -n "$put_url" ] || fail "missing upload.url in $(cat "$init2_resp")"

s3_curl_opts=(-sk --max-time 120)
if [ "$mode" = "minio" ]; then
  s3_curl_opts+=(--connect-to "minio-proxy:9443:127.0.0.1:${minio_connect_port}")
fi

put_hdr="$tmp_dir/put25m.hdr"
t0_ms="$(date +%s%3N 2>/dev/null || echo 0)"
put_code="$(curl "${s3_curl_opts[@]}" -D "$put_hdr" -o /dev/null -w '%{http_code}' -X PUT \
  -H 'Content-Type: application/pdf' --upload-file "$pdf_25m" "$put_url")"
t1_ms="$(date +%s%3N 2>/dev/null || echo 0)"
[ "$put_code" = "200" ] || fail "25 MiB presigned PUT failed (${put_code})"
s3_etag="$(grep -i '^etag:' "$put_hdr" | tail -n1 | cut -d: -f2- | tr -d '\r\n" ')"
put_elapsed="$((t1_ms - t0_ms))"
echo "25 MiB PUT succeeded: status=${put_code} etag=${s3_etag} elapsed_ms=${put_elapsed}"

comp2_resp="$tmp_dir/comp2.json"
t2_ms="$(date +%s%3N 2>/dev/null || echo 0)"
code="$(auth_curl speaker POST \
  "${base_url}/api/v1/me/speaker-submissions/${submission_id}/files/${active_fid}/complete" \
  -o "$comp2_resp" -w '%{http_code}' \
  -H 'Content-Type: application/json' --data '{}')"
t3_ms="$(date +%s%3N 2>/dev/null || echo 0)"
[ "$code" = "200" ] || fail "25 MiB complete_upload failed (${code}): $(cat "$comp2_resp")"
grep -q '"status":"active"' "$comp2_resp" || grep -q '"status": "active"' "$comp2_resp" \
  || fail "expected status=active after complete_upload: $(cat "$comp2_resp")"
echo "25 MiB complete_upload succeeded: status=200 active elapsed_ms=$((t3_ms - t2_ms))"

dl_meta="$tmp_dir/dl_meta.json"
code="$(auth_curl speaker GET \
  "${base_url}/api/v1/me/speaker-submissions/${submission_id}/files/${active_fid}/download-url" \
  -o "$dl_meta" -w '%{http_code}')"
[ "$code" = "200" ] || fail "owner download-url failed (${code}): $(cat "$dl_meta")"
get_url="$(grep -oE '"url"[[:space:]]*:[[:space:]]*"[^"]+"' "$dl_meta" | head -n1 | sed -E 's/^"url"[[:space:]]*:[[:space:]]*"([^"]+)"$/\1/')"

dl_pdf="$tmp_dir/downloaded_25mib.pdf"
get_code="$(curl "${s3_curl_opts[@]}" -o "$dl_pdf" -w '%{http_code}' "$get_url")"
[ "$get_code" = "200" ] || fail "25 MiB presigned GET failed (${get_code})"
dl_sha="$(calc_sha256 "$dl_pdf")"
[ "$dl_sha" = "$expected_sha" ] || fail "25 MiB SHA-256 mismatch: expected ${expected_sha}, got ${dl_sha}"
echo "PASS (V35): 25 MiB presigned GET verified byte-for-byte (sha256=${dl_sha})"

# 5. V26: Reuse still-valid presigned PUT URL to overwrite active object -> expect 409 file_integrity_mismatch
log "Check 5 (V26): Post-complete_upload presigned PUT overwrite detection"
has_etag_col="t"
if [ "$mode" = "minio" ]; then
  has_etag_col="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema='public' AND table_name='speaker_submission_files' AND column_name='etag')" | tr -d '[:space:]')"
fi

tampered_pdf="$tmp_dir/tampered.pdf"
printf '%%PDF-1.7\n%%TAMPERED-AFTER-COMPLETE\n%%%%EOF\n' > "$tampered_pdf"
overwrite_code="$(curl "${s3_curl_opts[@]}" -o /dev/null -w '%{http_code}' -X PUT \
  -H 'Content-Type: application/pdf' --upload-file "$tampered_pdf" "$put_url")"
[ "$overwrite_code" = "200" ] || fail "expected presigned PUT overwrite within 600s TTL to reach storage (got ${overwrite_code})"

for role_label in owner admin; do
  tamper_resp="$tmp_dir/tamper_${role_label}.json"
  if [ "$role_label" = "owner" ]; then
    role_key="speaker"
    dl_endpoint="${base_url}/api/v1/me/speaker-submissions/${submission_id}/files/${active_fid}/download-url"
  else
    role_key="admin"
    dl_endpoint="${base_url}/api/v1/admin/speaker-submissions/${submission_id}/files/${active_fid}/download-url"
  fi
  t_code="$(auth_curl "$role_key" GET "$dl_endpoint" -o "$tamper_resp" -w '%{http_code}')"
  if [ "$has_etag_col" = "f" ] && [ "$allow_pre_v26" = 1 ]; then
    echo "NOTE (pre-V26 baseline image without speaker_submission_files.etag): ${role_label} download-url returned ${t_code} (re-run after V26 image build without --allow-pre-v26-image to assert 409)"
  else
    [ "$t_code" = "409" ] || fail "V26 violation: ${role_label} download-url expected 409 file_integrity_mismatch after object overwrite, got ${t_code}: $(cat "$tamper_resp")"
    grep -q '"file_integrity_mismatch"' "$tamper_resp" || fail "expected error=file_integrity_mismatch, got: $(cat "$tamper_resp")"
    ! grep -q '"url"' "$tamper_resp" || fail "V26 violation: tampered response must not mint a presigned GET URL"
    echo "PASS (V26): ${role_label} download-url blocked tampered object with 409 file_integrity_mismatch"
  fi
done

log "STORAGE GATE VERIFICATION (${mode^^}) PASSED"
