#!/usr/bin/env bash
# Smoke test through the reverse proxy (design 14.6 step 6).
#
#   deploy/smoke.sh https://localhost:8443
#
# Checks, in order: /_readiness is NOT public (403), [register -> verification mail (Mailpit) -> verify], login, list
# events, SPA / and /events (200), /api/v1/does-not-exist (404 JSON not_found), event /program (200 or 404 JSON),
# optional v1.4 approval-based registration check (201 status=pending + withdraw), and optional storage probe.
# Needs no inbox by default, so it is safe against a real deployment (design 14.6 step 6).
#
# Environment:
#   SMOKE_MAILPIT_URL  OPT-IN, local stack only (e.g. http://localhost:18025): registers a throw-away
#                      user @example.com and verifies it through that Mailpit. Never set it against a
#                      deployment that sends real mail: the verification mail would go to example.com.
#   SMOKE_EMAIL, SMOKE_PASSWORD   an existing, verified user: login only (no registration, even when
#                      SMOKE_MAILPIT_URL is set). Without both and without SMOKE_MAILPIT_URL, login is skipped.
#   SMOKE_CURL_OPTS   extra curl options (default "-k": the local certificate is self-signed;
#                     use "--cacert file" with a real one).
#   SMOKE_MAIL_WAIT   seconds to wait for the verification mail (default 40).
#   SMOKE_CHECK_REGISTRATION_EVENT_ID  optional event UUID to probe v1.4 POST /registrations (defaults to first
#                     listed event when Mailpit throw-away user logged in); fails if status="registered" (V56).
#   SMOKE_REQUIRE_REGISTRATION_CHECK   set to "1" to fail if registration smoke check cannot complete 201 pending.
#   SMOKE_RUN_STORAGE_PROBE  set to "1" to run `task submission_file_cleanup` via docker compose and check probe status.
#   SMOKE_ENV_FILE     env file for storage probe when SMOKE_RUN_STORAGE_PROBE=1 (default: deploy/.env.prod.local; "" for inline Compose).
#   SMOKE_COMPOSE_FILE single Compose file for storage probe when SMOKE_COMPOSE_FILES is unset (default: deploy/docker-compose.prod.yml).
#   SMOKE_COMPOSE_FILES comma-separated Compose file(s) for storage probe (overrides SMOKE_COMPOSE_FILE).
#   SMOKE_PROJECT_DIR  optional Compose --project-directory for resolving relative Compose files.
set -euo pipefail

BASE="${1:-${SMOKE_BASE_URL:-}}"
if [ -z "$BASE" ]; then
  echo "usage: $0 <base-url>   e.g. $0 https://localhost:8443" >&2
  exit 2
fi
BASE="${BASE%/}"
MAILPIT="${SMOKE_MAILPIT_URL:-}"
[ "$MAILPIT" = "off" ] && MAILPIT=""
MAIL_WAIT="${SMOKE_MAIL_WAIT:-40}"
# shellcheck disable=SC2206
CURL_OPTS=(-sS --max-time 20 ${SMOKE_CURL_OPTS:--k})

body="$(mktemp)"
hdrs="$(mktemp)"
cookie_jar="$(mktemp)"
trap 'rm -f "$body" "$hdrs" "$cookie_jar"' EXIT
status=0
failures=0
csrf_token=""

step() { printf '%-34s' "$1"; }
ok() { echo "ok   $*"; }
bad() { echo "FAIL $*"; failures=$((failures + 1)); }

ensure_csrf() {
  local code
  code="$(curl "${CURL_OPTS[@]}" -b "$cookie_jar" -c "$cookie_jar" -o "$body" -w '%{http_code}' "$BASE/api/v1/auth/csrf")" || code=000
  if [ "$code" = "200" ]; then
    csrf_token="$(json_top_field csrf_token < "$body")"
  fi
}

# request METHOD PATH [JSON]: sets $status and $body using the HttpOnly session cookie jar + CSRF.
# Retries a 429 (proxy rate limit per IP) after Retry-After.
request() {
  local method="$1" path="$2" data="${3:-}" attempt args new_csrf
  if [ "$method" != "GET" ] && [ "$method" != "HEAD" ] && [ "$method" != "OPTIONS" ]; then
    [ -n "$csrf_token" ] || ensure_csrf
  fi
  args=("${CURL_OPTS[@]}" -b "$cookie_jar" -c "$cookie_jar" -o "$body" -w '%{http_code}' -X "$method" "$BASE$path")
  if [ "$method" != "GET" ] && [ "$method" != "HEAD" ] && [ "$method" != "OPTIONS" ]; then
    args+=(-H "Origin: $BASE")
    [ -n "$csrf_token" ] && args+=(-H "X-CSRF-Token: $csrf_token")
  fi
  [ -n "$data" ] && args+=(-H 'Content-Type: application/json' --data "$data")
  for attempt in 1 2 3 4; do
    status="$(curl "${args[@]}")" || status=000
    [ "$status" = "429" ] || break
    sleep 7
  done
  new_csrf="$(json_top_field csrf_token < "$body" 2>/dev/null || true)"
  [ -n "$new_csrf" ] && csrf_token="$new_csrf"
  return 0
}

json_field() { # json_field NAME < json: first string value of "NAME" in document order
  grep -oE '"'"$1"'"[[:space:]]*:[[:space:]]*"[^"]*"' | head -n1 | sed -E 's/^"[^"]*"[[:space:]]*:[[:space:]]*"([^"]*)"$/\1/'
}

json_top_field() { # json_top_field NAME < json: top-level string value of "NAME" (ignores nested objects/arrays)
  if command -v jq >/dev/null 2>&1; then
    jq -er --arg k "$1" '.[$k] | strings' 2>/dev/null || true
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json,sys; v=json.load(sys.stdin).get(sys.argv[1]); print(v if isinstance(v,str) else "")' "$1" 2>/dev/null || true
  else
    awk '
      BEGIN { depth=0; in_str=0; esc=0; out="" }
      {
        s=$0 "\n"
        n=length(s)
        for (i=1; i<=n; i++) {
          c=substr(s,i,1)
          if (in_str) {
            if (depth <= 1) out = out c
            if (esc) { esc=0 }
            else if (c == "\\") { esc=1 }
            else if (c == "\"") { in_str=0 }
          } else {
            if (c == "\"") {
              in_str=1
              if (depth <= 1) out = out c
            } else if (c == "{" || c == "[") {
              depth++
              if (depth <= 1) out = out c
            } else if (c == "}" || c == "]") {
              if (depth <= 1) out = out c
              if (depth > 0) depth--
            } else if (depth <= 1) {
              out = out c
            }
          }
        }
      }
      END { printf "%s", out }
    ' | json_field "$1"
  fi
}

echo "Smoke test against $BASE"

# 1. Readiness through the proxy
# Health endpoints are loopback-only at the proxy (SEC-04): from outside they must answer 403. The
# api's own readiness is proven by the compose healthchecks (release.sh waits for them). Set
# SMOKE_HEALTH_EXPECT=200 only when PROXY_HEALTH_ALLOW_CIDR admits this host.
step "GET /_readiness (not public)"
request GET /_readiness
want="${SMOKE_HEALTH_EXPECT:-403}"
if [ "$status" = "$want" ]; then ok "$status"; else bad "expected $want, got $status"; fi

step "GET /_metrics (not public)"
request GET /_metrics
if [ "$status" = "$want" ]; then ok "$status"; else bad "expected $want, got $status"; fi

# 2-4. Register, verification mail, verify
suffix="$(date +%s)-$RANDOM"
email="${SMOKE_EMAIL:-smoke-$suffix@example.com}"
if [ -n "$MAILPIT" ] && ! curl -sS --max-time 5 -o /dev/null "$MAILPIT/api/v1/info"; then
  echo "FAIL SMOKE_MAILPIT_URL is set but Mailpit is not reachable at $MAILPIT"; exit 1
fi
password="${SMOKE_PASSWORD:-Smoke-Password-$suffix}"
registered=0
if [ -n "$MAILPIT" ] && [ -z "${SMOKE_EMAIL:-}" ]; then
  step "POST /auth/register"
  request POST /api/v1/auth/register "{\"email\":\"$email\",\"password\":\"$password\",\"name\":\"Smoke Test\"}"
  if [ "$status" = "202" ] || [ "$status" = "201" ]; then ok "$status"; registered=1; else bad "expected 202, got $status: $(cat "$body")"; fi

  if [ "$registered" = 1 ]; then
    step "verification mail in Mailpit"
    token=""
    for _ in $(seq 1 "$MAIL_WAIT"); do
      id="$(curl -sS --max-time 5 -G "$MAILPIT/api/v1/search" --data-urlencode "query=to:$email" | json_field ID || true)"
      if [ -n "$id" ]; then
        token="$(curl -sS --max-time 5 "$MAILPIT/api/v1/message/$id" | grep -o 'verify-email?token=[A-Za-z0-9_-]*' | head -n1 | cut -d= -f2 || true)"
        [ -n "$token" ] && break
      fi
      sleep 1
    done
    if [ -n "$token" ]; then ok "arrived (token redacted)"; else bad "no verification mail within ${MAIL_WAIT}s"; fi

    if [ -n "$token" ]; then
      step "POST /auth/verify-email"
      request POST /api/v1/auth/verify-email "{\"token\":\"$token\"}"
      if [ "$status" = "200" ]; then ok "200"; else bad "expected 200, got $status: $(cat "$body")"; fi
    fi
  fi
else
  echo "register and verify skipped (set SMOKE_MAILPIT_URL on a local stack)"
fi

# 5. Login
logged_in=0
if [ "$registered" = 1 ] || { [ -n "${SMOKE_EMAIL:-}" ] && [ -n "${SMOKE_PASSWORD:-}" ]; }; then
  step "POST /auth/login"
  csrf_token=""
  request POST /api/v1/auth/login "{\"email\":\"$email\",\"password\":\"$password\"}"
  if [ "$status" = "200" ]; then
    if grep -qE '"(access_token|refresh_token)"' "$body"; then
      bad "login response must not expose token secrets"
    elif grep -qE '(^|[[:space:]])(__Host-)?eh_session[[:space:]]' "$cookie_jar" && [ -n "$csrf_token" ]; then
      ok "200 (HttpOnly session cookie + CSRF)"
      logged_in=1
    else
      bad "200 without HttpOnly session cookie or csrf_token"
    fi
  else
    bad "expected 200, got $status"
  fi
else
  echo "login skipped (no registered user: set SMOKE_EMAIL and SMOKE_PASSWORD)"
fi

if [ "$logged_in" = 1 ]; then
  step "GET /api/v1/me (cookie session)"
  request GET /api/v1/me
  if [ "$status" = "200" ] && grep -q '"email"' "$body"; then ok "200"; else bad "expected 200 from /api/v1/me, got $status"; fi
fi

# 6. List events (public; sent with session cookie when logged in)
step "GET /api/v1/events"
request GET /api/v1/events
if [ "$status" = "200" ] && grep -q '"data"' "$body"; then ok "200"; else bad "expected 200 with data, got $status"; fi

first_event_id=""
if [ "$status" = "200" ]; then
  first_event_id="$(grep -oE '"id"[[:space:]]*:[[:space:]]*"[0-9a-fA-F-]{36}"' "$body" | head -n1 | sed -E 's/.*"([0-9a-fA-F-]{36})".*/\1/' || true)"
fi

# 7. SPA root HTML
step "GET / (SPA index.html)"
request GET /
if [ "$status" = "200" ] && grep -qiE '<div id="root">|<!doctype html>' "$body"; then
  ok "200"
else
  bad "expected 200 with SPA root/doctype, got $status"
fi

# 7a. Hashed SPA bundle under /assets/*: gzip + immutable + single HSTS; missing asset never immutable
asset_path="$(grep -oE '/assets/[^"'"'"' >]+\.js' "$body" | head -n1 || true)"
if [ -n "$asset_path" ]; then
  step "GET /assets/*.js (gzip+cache)"
  asset_code="$(curl "${CURL_OPTS[@]}" -H 'Accept-Encoding: gzip' -D "$hdrs" -o /dev/null -w '%{http_code}' "$BASE$asset_path")" || asset_code=000
  tr -d '\r' < "$hdrs" > "${hdrs}.clean" && mv "${hdrs}.clean" "$hdrs"
  hsts_count="$(grep -ci '^strict-transport-security:' "$hdrs" || true)"
  if [ "$asset_code" = "200" ] \
    && grep -qi '^content-encoding:[[:space:]]*gzip' "$hdrs" \
    && grep -qi '^cache-control:.*immutable' "$hdrs" \
    && [ "$hsts_count" = "1" ]; then
    ok "200 (gzip, immutable, 1x HSTS)"
  else
    bad "expected 200 + gzip + immutable + 1x HSTS on $asset_path (code=$asset_code, hsts=$hsts_count)"
  fi
fi

step "GET /assets/missing (no immutable)"
miss_code="$(curl "${CURL_OPTS[@]}" -D "$hdrs" -o /dev/null -w '%{http_code}' "$BASE/assets/nonexistent-smoke-${suffix}.js")" || miss_code=000
tr -d '\r' < "$hdrs" > "${hdrs}.clean" && mv "${hdrs}.clean" "$hdrs"
miss_hsts="$(grep -ci '^strict-transport-security:' "$hdrs" || true)"
if { [ "$miss_code" = "200" ] || [ "$miss_code" = "404" ]; } \
  && ! grep -qi '^cache-control:.*immutable' "$hdrs" \
  && [ "$miss_hsts" = "1" ]; then
  ok "$miss_code (not immutable, 1x HSTS)"
else
  bad "missing asset must have 1x HSTS and never immutable (code=$miss_code, hsts=$miss_hsts)"
fi

# 8. SPA client route fallback
step "GET /events (SPA fallback)"
request GET /events
if [ "$status" = "200" ] && grep -qiE '<div id="root">|<!doctype html>' "$body"; then
  ok "200"
else
  bad "expected 200 with SPA root/doctype, got $status"
fi

# 9. API fallback returns JSON 404 not_found, never SPA HTML (V21)
step "GET /api/v1/does-not-exist"
request GET /api/v1/does-not-exist
if [ "$status" = "404" ] && grep -q '"not_found"' "$body" && ! grep -qiE '<!doctype html>|<div id="root">' "$body"; then
  ok "404 JSON not_found"
else
  bad "expected 404 JSON not_found, got $status"
fi

# 10. Public event program route (API-16)
if [ -n "$first_event_id" ]; then
  step "GET /api/v1/events/${first_event_id}/program"
  request GET "/api/v1/events/${first_event_id}/program"
  if [ "$status" = "200" ] && grep -q '"data"' "$body"; then
    ok "200"
  else
    bad "expected 200 with data, got $status"
  fi
else
  step "GET /api/v1/events/.../program (empty DB)"
  request GET /api/v1/events/00000000-0000-4000-8000-000000000000/program
  if [ "$status" = "404" ] && grep -q '"not_found"' "$body" && ! grep -qiE '<!doctype html>|<div id="root">' "$body"; then
    ok "404 JSON not_found"
  else
    bad "expected 404 JSON not_found, got $status"
  fi
fi

# 10b. Public community partners route (P3-F01)
step "GET /api/v1/community-partners"
request GET /api/v1/community-partners
if [ "$status" = "200" ] && grep -q '"data"' "$body"; then
  ok "200"
else
  bad "expected 200 with data, got $status"
fi

# 10c. Public calendar feed conditional ETag/304 + VTIMEZONE check (P4-F07)
step "GET /api/v1/events/feed.ics (ETag + VTIMEZONE + 304)"
feed_status="$(curl "${CURL_OPTS[@]}" -D "$hdrs" -o "$body" -w '%{http_code}' "$BASE/api/v1/events/feed.ics")" || feed_status=000
tr -d '\r' < "$hdrs" > "${hdrs}.clean" && mv "${hdrs}.clean" "$hdrs"
feed_etag="$(awk 'tolower($1) == "etag:" { print $2; exit }' "$hdrs")"
if [ "$feed_status" = "200" ] && grep -q 'BEGIN:VTIMEZONE' "$body" && grep -q 'TZID:Asia/Ho_Chi_Minh' "$body" && [ -n "$feed_etag" ]; then
  feed_304="$(curl "${CURL_OPTS[@]}" -H "If-None-Match: $feed_etag" -o /dev/null -w '%{http_code}' "$BASE/api/v1/events/feed.ics")" || feed_304=000
  if [ "$feed_304" = "304" ]; then
    ok "200 VTIMEZONE + 304 ETag"
  else
    bad "expected 304 on If-None-Match for /api/v1/events/feed.ics, got $feed_304"
  fi
else
  bad "expected 200 + ETag + VTIMEZONE from /api/v1/events/feed.ics, got $feed_status"
fi

# 10d. Public Community Impact dashboard ETag/304 + public Cache-Control check (P4-F05)
step "GET /api/v1/community/impact (public Cache-Control + ETag + 304)"
impact_status="$(curl "${CURL_OPTS[@]}" -D "$hdrs" -o "$body" -w '%{http_code}' "$BASE/api/v1/community/impact?window=12m&granularity=monthly")" || impact_status=000
tr -d '\r' < "$hdrs" > "${hdrs}.clean" && mv "${hdrs}.clean" "$hdrs"
impact_etag="$(awk 'tolower($1) == "etag:" { print $2; exit }' "$hdrs")"
impact_cc="$(awk 'tolower($1) == "cache-control:" { print substr($0, index($0,$2)); exit }' "$hdrs")"
if [ "$impact_status" = "200" ] && [ -n "$impact_etag" ] && printf '%s' "$impact_cc" | grep -qi 'max-age=300'; then
  impact_304="$(curl "${CURL_OPTS[@]}" -H "If-None-Match: $impact_etag" -o /dev/null -w '%{http_code}' "$BASE/api/v1/community/impact?window=12m&granularity=monthly")" || impact_304=000
  if [ "$impact_304" = "304" ]; then
    ok "200 public max-age=300 + 304 ETag"
  else
    bad "expected 304 on If-None-Match for /api/v1/community/impact, got $impact_304"
  fi
else
  bad "expected 200 + ETag + Cache-Control: public, max-age=300 from /api/v1/community/impact, got status=$impact_status cc='$impact_cc'"
fi

# 10e. Recommendations fallback & privacy headers (P4-F06)
step "GET /api/v1/events/recommendations?limit=3 (P4-F06 fallback + privacy headers)"
rec_status="$(curl "${CURL_OPTS[@]}" -D "$hdrs" -o "$body" -w '%{http_code}' "$BASE/api/v1/events/recommendations?limit=3")" || rec_status=000
tr -d '\r' < "$hdrs" > "${hdrs}.clean" && mv "${hdrs}.clean" "$hdrs"
if [ "$rec_status" = "200" ] \
  && grep -qi '^cache-control:.*private.*no-store' "$hdrs" \
  && grep -qi '^vary:.*cookie' "$hdrs" \
  && grep -qE '"mode":[[:space:]]*"popular_fallback"' "$body"; then
  ok "200 popular_fallback + Cache-Control private, no-store + Vary: Cookie"
else
  bad "unexpected response from /api/v1/events/recommendations (status=$rec_status)"
fi

# 11. v1.4 approval-based registration check (V56: never auto-confirm 'registered')
reg_target_event="${SMOKE_CHECK_REGISTRATION_EVENT_ID:-}"
if [ -z "$reg_target_event" ] && [ "$registered" = 1 ] && [ -n "$first_event_id" ]; then
  reg_target_event="$first_event_id"
fi
if [ "$logged_in" = 1 ] && [ -n "$reg_target_event" ]; then
  step "POST /events/{id}/registrations (v1.4 pending)"
  request POST "/api/v1/events/${reg_target_event}/registrations" \
    '{"reason":"Smoke verification of v1.4 approval-based attendee registration."}'
  if [ "$status" = "201" ]; then
    reg_status="$(json_top_field status < "$body")"
    reg_pid="$(json_top_field id < "$body")"
    if [ "$reg_status" = "pending" ] && grep -qE '"registered_at"[[:space:]]*:[[:space:]]*null' "$body"; then
      ok "201 pending (registered_at=null)"
    else
      bad "V56 violation: expected status=pending with registered_at=null, got status='$reg_status' ($(cat "$body"))"
    fi
    if [ -n "$reg_pid" ]; then
      step "POST /me/registrations/{id}/cancel (withdraw)"
      request POST "/api/v1/me/registrations/${reg_pid}/cancel" "{}"
      if [ "$status" = "200" ]; then ok "200 withdrawn"; else bad "expected 200 withdrawing smoke application, got $status"; fi
    fi
  elif [ "${SMOKE_REQUIRE_REGISTRATION_CHECK:-0}" = "1" ]; then
    bad "expected 201 pending on registration smoke check, got $status: $(cat "$body")"
  elif grep -q '"status"[[:space:]]*:[[:space:]]*"registered"' "$body"; then
    bad "V56 violation: response returned status=registered without admin approval"
  else
    echo "skip (got $status on $reg_target_event)"
  fi
else
  echo "registration v1.4 smoke check skipped (no authenticated session or target event)"
fi

# 12. Optional storage probe via submission_file_cleanup (when SMOKE_RUN_STORAGE_PROBE=1)
if [ "${SMOKE_RUN_STORAGE_PROBE:-0}" = "1" ]; then
  step "storage probe (submission_file_cleanup)"
  if [ "${SMOKE_ENV_FILE+set}" = "set" ]; then
    env_file="$SMOKE_ENV_FILE"
  else
    env_file="deploy/.env.prod.local"
  fi
  compose_files_raw="${SMOKE_COMPOSE_FILES:-${SMOKE_COMPOSE_FILE:-deploy/docker-compose.prod.yml}}"
  project_dir="${SMOKE_PROJECT_DIR:-}"
  probe_compose_args=(--profile tools)
  [ -n "$project_dir" ] && probe_compose_args+=(--project-directory "$project_dir")
  compose_ok=1
  compose_count=0
  IFS=',' read -ra _smoke_cfs <<< "$compose_files_raw"
  for cf in "${_smoke_cfs[@]}"; do
    cf="${cf#"${cf%%[![:space:]]*}"}"
    cf="${cf%"${cf##*[![:space:]]}"}"
    [ -n "$cf" ] || continue
    cf_path="$cf"
    if [[ "$cf_path" != /* ]] && [ -n "$project_dir" ]; then
      cf_path="${project_dir%/}/${cf_path}"
    fi
    if [ -f "$cf_path" ]; then
      probe_compose_args+=(-f "$cf_path")
      compose_count=$((compose_count + 1))
    else
      compose_ok=0
    fi
  done
  [ "$compose_count" -gt 0 ] || compose_ok=0
  env_ok=1
  if [ -n "$env_file" ]; then
    if [ -f "$env_file" ]; then
      probe_compose_args+=(--env-file "$env_file")
    else
      env_ok=0
    fi
  fi
  if command -v docker >/dev/null 2>&1 && [ "$compose_ok" = 1 ] && [ "$env_ok" = 1 ]; then
    if probe_out="$(docker compose "${probe_compose_args[@]}" run --rm --no-deps api task submission_file_cleanup 2>&1)"; then
      if printf '%s\n' "$probe_out" | grep -q 'storage_probe_failed'; then
        bad "storage_probe_failed reported by submission_file_cleanup"
      elif printf '%s\n' "$probe_out" | grep -q 'storage_probe_unavailable'; then
        bad "storage_probe_unavailable reported by submission_file_cleanup"
      else
        ok "submission_file_cleanup storage probe passed"
      fi
    else
      bad "submission_file_cleanup failed to execute"
    fi
    if logo_out="$(docker compose "${probe_compose_args[@]}" run --rm --no-deps api task sponsor_logo_cleanup 2>&1)"; then
      if printf '%s\n' "$logo_out" | grep -q 'storage_permission_denied'; then
        bad "storage_permission_denied reported by sponsor_logo_cleanup"
      else
        ok "sponsor_logo_cleanup task passed"
      fi
    else
      bad "sponsor_logo_cleanup failed to execute"
    fi
  else
    bad "SMOKE_RUN_STORAGE_PROBE=1 set, but docker or $compose_files_raw / ${env_file:-<none>} not available"
  fi
else
  echo "storage probe skipped (set SMOKE_RUN_STORAGE_PROBE=1 to run submission_file_cleanup)"
fi

echo
if [ "$failures" -eq 0 ]; then
  echo "SMOKE PASSED"
else
  echo "SMOKE FAILED ($failures check(s))"
  exit 1
fi
