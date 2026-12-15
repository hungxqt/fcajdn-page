#!/usr/bin/env bash
# Provision a Dev user or admin account through the application's own registration,
# Mailpit email verification, and `task create_admin` CLI without hardcoding any password.
#
# Usage (run from /opt/fcajdn-page-dev on the Dev host, or with --deploy-dir):
#   deploy/provision-dev-account.sh --email dev-admin@example.test --name "Dev Admin" --role admin
#   deploy/provision-dev-account.sh --email dev-user@example.test  --name "Dev User"  --role user
#
# Password is read interactively (hidden prompt) or from DEV_ACCOUNT_PASSWORD env var (min 12 chars).
# Never pass passwords on the CLI and never commit credentials to Git.
set -euo pipefail

base_url="${DEV_BASE_URL:-https://dev-page.awsfcaj.tech}"
mailpit_url="${DEV_MAILPIT_URL:-http://127.0.0.1:28025}"
deploy_dir="${DEPLOY_DIR:-.}"
compose_files="${DEV_COMPOSE_FILES:-deploy/docker-compose.prod.yml,deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml}"
connect_to="${DEV_CURL_CONNECT_TO:-__auto__}"
email=""
name=""
role="user"
mail_wait="${DEV_MAIL_WAIT:-40}"
curl_insecure="${DEV_CURL_INSECURE:-1}"

usage() {
  sed -n '2,12p' "$0"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --email) email="$2"; shift 2 ;;
    --name) name="$2"; shift 2 ;;
    --role) role="$2"; shift 2 ;;
    --base-url) base_url="$2"; shift 2 ;;
    --mailpit-url) mailpit_url="$2"; shift 2 ;;
    --deploy-dir) deploy_dir="$2"; shift 2 ;;
    --compose-files|--compose-file) compose_files="$2"; shift 2 ;;
    --connect-to) connect_to="$2"; shift 2 ;;
    --strict-tls) curl_insecure=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

[ -n "$email" ] || { echo "::error::--email is required" >&2; exit 2; }
[ -n "$name" ] || { echo "::error::--name is required" >&2; exit 2; }
case "$role" in
  user|admin) ;;
  *) echo "::error::--role must be 'user' or 'admin' (got '$role')" >&2; exit 2 ;;
esac

password="${DEV_ACCOUNT_PASSWORD:-}"
if [ -z "$password" ]; then
  if [ ! -t 0 ]; then
    echo "Enter password via interactive TTY or set DEV_ACCOUNT_PASSWORD env var" >&2
    exit 2
  fi
  read -rsp "Password for ${email} (12-128 chars): " password
  echo
  read -rsp "Confirm password: " password_confirm
  echo
  [ "$password" = "$password_confirm" ] || { echo "Passwords do not match" >&2; exit 2; }
  unset password_confirm
fi

if [ "${#password}" -lt 12 ] || [ "${#password}" -gt 128 ]; then
  echo "Password length must be between 12 and 128 characters" >&2
  exit 2
fi

base_url="${base_url%/}"
mailpit_url="${mailpit_url%/}"
if [ "$connect_to" = "__auto__" ]; then
  if [ "$base_url" = "https://dev-page.awsfcaj.tech" ]; then
    connect_to="dev-page.awsfcaj.tech:443:127.0.0.1:18443"
  else
    connect_to=""
  fi
fi

curl_opts=(-sS --max-time 20)
[ "$curl_insecure" = 1 ] && curl_opts+=(-k)
[ -n "$connect_to" ] && curl_opts+=(--connect-to "$connect_to")

cookie_jar="$(mktemp)"
body_file="$(mktemp)"
trap 'rm -f "$cookie_jar" "$body_file"' EXIT

json_get() {
  local key="$1"
  if command -v jq >/dev/null 2>&1; then
    jq -r --arg k "$key" '.[$k] // "" | if type == "string" then . else "" end'
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json,sys; d=json.load(sys.stdin); v=d.get(sys.argv[1],""); print(v if isinstance(v,str) else "")' "$key"
  else
    echo "Neither jq nor python3 is installed" >&2
    return 1
  fi
}

build_json() {
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json,os,sys; print(json.dumps({k: os.environ[v] for k,v in zip(sys.argv[1::2], sys.argv[2::2])}))' "$@"
  elif command -v jq >/dev/null 2>&1; then
    local jq_expr="{" args=() i=1
    while [ "$#" -gt 0 ]; do
      local k="$1" env_k="$2"
      shift 2
      [ "$i" -gt 1 ] && jq_expr+=", "
      jq_expr+="\"${k}\": \$v${i}"
      args+=(--arg "v${i}" "${!env_k}")
      i=$((i + 1))
    done
    jq_expr+="}"
    jq -n "${args[@]}" "$jq_expr"
  else
    echo "Neither python3 nor jq is installed" >&2
    return 1
  fi
}

fetch_csrf() {
  local code
  code="$(curl "${curl_opts[@]}" -b "$cookie_jar" -c "$cookie_jar" -o "$body_file" -w '%{http_code}' "${base_url}/api/v1/auth/csrf")"
  [ "$code" = "200" ] || { echo "Failed to fetch CSRF token (HTTP $code)" >&2; exit 1; }
  json_get csrf_token < "$body_file"
}

echo "Checking Mailpit readiness at ${mailpit_url}..."
curl -fsS --max-time 5 -o /dev/null "${mailpit_url}/api/v1/info" \
  || { echo "Mailpit is not reachable at ${mailpit_url}" >&2; exit 1; }

csrf="$(fetch_csrf)"
[ -n "$csrf" ] || { echo "Empty CSRF token" >&2; exit 1; }

export PROV_EMAIL="$email" PROV_PASS="$password" PROV_NAME="$name"
reg_payload="$(build_json email PROV_EMAIL password PROV_PASS name PROV_NAME)"
unset PROV_PASS password

reg_code="$(curl "${curl_opts[@]}" \
  -b "$cookie_jar" -c "$cookie_jar" \
  -H 'Content-Type: application/json' \
  -H "Origin: ${base_url}" \
  -H "X-CSRF-Token: ${csrf}" \
  -o "$body_file" -w '%{http_code}' \
  -X POST "${base_url}/api/v1/auth/register" \
  --data "$reg_payload")"
unset reg_payload

if [ "$reg_code" != "202" ] && [ "$reg_code" != "201" ]; then
  echo "Registration failed (HTTP $reg_code): $(cat "$body_file")" >&2
  exit 1
fi
echo "Registration accepted for ${email} (HTTP $reg_code); waiting for verification mail..."

token=""
for _ in $(seq 1 "$mail_wait"); do
  msg_id="$(
    curl -fsS --max-time 5 -G "${mailpit_url}/api/v1/search" --data-urlencode "query=to:${email}" \
      | {
          if command -v jq >/dev/null 2>&1; then
            jq -r '.messages[0].ID // ""'
          else
            python3 -c 'import json,sys; d=json.load(sys.stdin); msgs=d.get("messages") or []; print((msgs[0].get("ID") if msgs else "") or "")'
          fi
        }
  )"
  if [ -n "$msg_id" ]; then
    token="$(curl -fsS --max-time 5 "${mailpit_url}/api/v1/message/${msg_id}" | grep -oE 'verify-email\?token=[A-Za-z0-9_-]+' | head -n1 | cut -d= -f2 || true)"
    [ -n "$token" ] && break
  fi
  sleep 1
done

if [ -z "$token" ]; then
  echo "No verification email found in Mailpit for ${email} within ${mail_wait}s (if account already existed, verify or use existing credentials)." >&2
  exit 1
fi

csrf="$(fetch_csrf)"
export PROV_TOKEN="$token"
verify_payload="$(build_json token PROV_TOKEN)"
unset PROV_TOKEN token

verify_code="$(curl "${curl_opts[@]}" \
  -b "$cookie_jar" -c "$cookie_jar" \
  -H 'Content-Type: application/json' \
  -H "Origin: ${base_url}" \
  -H "X-CSRF-Token: ${csrf}" \
  -o "$body_file" -w '%{http_code}' \
  -X POST "${base_url}/api/v1/auth/verify-email" \
  --data "$verify_payload")"
unset verify_payload

if [ "$verify_code" != "200" ]; then
  echo "Email verification failed (HTTP $verify_code): $(cat "$body_file")" >&2
  exit 1
fi
echo "Verified email for ${email}."

if [ "$role" = "admin" ]; then
  deploy_abs="$(cd "$deploy_dir" && pwd -P)"
  compose_args=(--project-directory "$deploy_abs")
  IFS=',' read -ra raw_files <<< "$compose_files"
  for cf in "${raw_files[@]}"; do
    cf="${cf#"${cf%%[![:space:]]*}"}"
    cf="${cf%"${cf##*[![:space:]]}"}"
    [ -n "$cf" ] || continue
    case "$cf" in
      /*) compose_args+=(-f "$cf") ;;
      *) compose_args+=(-f "${deploy_abs}/${cf}") ;;
    esac
  done
  echo "Granting admin role via event_platform-cli task create_admin..."
  docker compose "${compose_args[@]}" exec -T api ./event_platform-cli task create_admin "email:${email}"
fi

echo "Dev account provisioning complete for ${email} (role=${role})."
