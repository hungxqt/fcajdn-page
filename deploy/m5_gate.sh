#!/usr/bin/env bash
# Unified M5 Manifest + Disposition + Legacy Archive Gate (design 16.3.3, 19.3.4; BL-07 / V49).
# Keeps Q50/V50 non-destructive by default (events.speaker_id, speaker_applications,
# speaker_profiles remain intact unless explicitly approved under Q39).
#
# Usage:
#   deploy/m5_gate.sh export        [--m5-dir DIR] [--db-url URL | --compose-file CSV [--project-directory DIR] [--project-name NAME] [--env-file FILE] [--local] [--minio]]
#   deploy/m5_gate.sh mark-clean-db [--m5-dir DIR] [--db-url URL | --compose-file CSV [--project-directory DIR] [--project-name NAME] [--env-file FILE] [--local] [--minio]]
#   deploy/m5_gate.sh verify        [--m5-dir DIR] [--db-url URL | --compose-file CSV [--project-directory DIR] [--project-name NAME] [--env-file FILE] [--local] [--minio]] [--drop-legacy-tables] [--q39-approved]
#
# Subcommands:
#   export         Exports immutable events(id, pid, speaker_id) manifest CSV + md5 metadata,
#                  plus legacy speaker_applications & speaker_profiles pg_dump/CSV checksums.
#   mark-clean-db  Records Option A clean-DB artifact ONLY when live DB has 0 rows in
#                  events(speaker_id IS NOT NULL), speaker_applications, and speaker_profiles.
#   verify         Fails closed unless Option A clean-DB artifact matches a 0-row DB OR:
#                    1. speaker_id_manifest.csv & .meta exist, are untampered, and have header id,pid,speaker_id
#                    2. Live DB count + md5(id:pid:speaker_id ORDER BY id) match manifest (status drift ignored)
#                    3. dispositions.csv covers EVERY manifest event_id 1-to-1 with a closed-set value:
#                       backfilled | attendee_kept | draft_published | draft_deleted | not_assigned
#                    4. Legacy table backup (legacy_speaker_tables.dump + .sha256 + CSVs + counts) verifies.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

usage() {
  sed -n '2,22p' "$0"
}

[ $# -ge 1 ] || { usage >&2; exit 2; }
cmd="$1"
shift

case "$cmd" in
  export|mark-clean-db|verify) ;;
  -h|--help) usage; exit 0 ;;
  *) echo "unknown subcommand: $cmd" >&2; usage >&2; exit 2 ;;
esac

m5_dir="deploy/artifacts/m5"
db_url=""
compose_file="deploy/docker-compose.prod.yml"
compose_file_explicit=0
project_dir=""
project_name=""
env_file="deploy/.env.prod.local"
env_file_explicit=0
local_profile=0
minio_profile=0
drop_legacy_tables=0
q39_approved=0

while [ $# -gt 0 ]; do
  case "$1" in
    --m5-dir) m5_dir="$2"; shift 2 ;;
    --db-url) db_url="$2"; shift 2 ;;
    --compose-file) compose_file="$2"; compose_file_explicit=1; shift 2 ;;
    --project-directory) project_dir="$2"; shift 2 ;;
    --project-name) project_name="$2"; shift 2 ;;
    --env-file) env_file="$2"; env_file_explicit=1; shift 2 ;;
    --local) local_profile=1; shift ;;
    --minio) minio_profile=1; shift ;;
    --drop-legacy-tables) drop_legacy_tables=1; shift ;;
    --q39-approved) q39_approved=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ "$env_file_explicit" = 0 ] && { [ "$compose_file_explicit" = 1 ] || [ -n "$project_dir" ]; }; then
  [ -f "$env_file" ] || env_file=""
fi

compose_cmd() {
  local args=() cf cf_path
  [ -n "$project_dir" ] && args+=(--project-directory "$project_dir")
  [ -n "$project_name" ] && args+=(-p "$project_name")
  [ "$local_profile" = 1 ] && args+=(--profile local)
  [ "$minio_profile" = 1 ] && args+=(--profile minio)
  IFS=',' read -ra _m5_cfs <<< "$compose_file"
  for cf in "${_m5_cfs[@]}"; do
    cf="${cf#"${cf%%[![:space:]]*}"}"
    cf="${cf%"${cf##*[![:space:]]}"}"
    [ -n "$cf" ] || continue
    cf_path="$cf"
    if [[ "$cf_path" != /* ]] && [ -n "$project_dir" ]; then
      cf_path="${project_dir%/}/${cf_path}"
    fi
    args+=(-f "$cf_path")
  done
  [ -n "$env_file" ] && args+=(--env-file "$env_file")
  docker compose "${args[@]}" "$@"
}

run_psql() {
  if [ -n "$db_url" ]; then
    "${M5_PSQL_BIN:-psql}" "$db_url" -X -v ON_ERROR_STOP=1 "$@"
  else
    [ -z "$env_file" ] || [ -f "$env_file" ] || { echo "m5_gate: env file not found: $env_file (or pass --db-url)" >&2; exit 2; }
    compose_cmd run -T --rm --no-deps --entrypoint psql db-grants -X -v ON_ERROR_STOP=1 "$@"
  fi
}

run_pg_dump() {
  if [ -n "$db_url" ]; then
    "${M5_PG_DUMP_BIN:-pg_dump}" "$db_url" "$@"
  else
    [ -z "$env_file" ] || [ -f "$env_file" ] || { echo "m5_gate: env file not found: $env_file (or pass --db-url)" >&2; exit 2; }
    compose_cmd run -T --rm --no-deps --entrypoint pg_dump db-grants "$@"
  fi
}

calc_md5_file() {
  local path="$1"
  if command -v md5sum >/dev/null 2>&1; then
    md5sum "$path" | awk '{print $1}'
  else
    md5 -q "$path"
  fi
}

calc_md5_stdin() {
  if command -v md5sum >/dev/null 2>&1; then
    md5sum | awk '{print $1}'
  else
    md5 -q
  fi
}

calc_sha256_file() {
  local path="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$path" | awk '{print $1}'
  else
    shasum -a 256 "$path" | awk '{print $1}'
  fi
}

read_meta_key() {
  local file="$1" key="$2"
  awk -F= -v k="$key" '$1 == k { sub(/^[^=]*=/, ""); print; found=1; exit } END { if (!found) exit 1 }' "$file" | tr -d '\r'
}

live_table_exists() {
  local table="$1"
  local exists
  exists="$(run_psql -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = '$table')" | tr -d '[:space:]')"
  [ "$exists" = "t" ]
}

live_column_exists() {
  local table="$1" col="$2"
  local exists
  exists="$(run_psql -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = '$table' AND column_name = '$col')" | tr -d '[:space:]')"
  [ "$exists" = "t" ]
}

live_speaker_manifest_stats() {
  # Returns "<row_count>|<checksum_md5>" over ONLY immutable columns (id, pid, speaker_id) ordered by id.
  run_psql -tAc "SELECT count(*)::bigint || '|' || COALESCE(md5(string_agg(id::text || ':' || pid::text || ':' || speaker_id::text, ',' ORDER BY id)), md5('')) FROM events WHERE speaker_id IS NOT NULL" | tr -d '[:space:]'
}

live_table_count() {
  local table="$1"
  if live_table_exists "$table"; then
    run_psql -tAc "SELECT count(*)::bigint FROM \"$table\"" | tr -d '[:space:]'
  else
    echo "missing"
  fi
}

compute_csv_manifest_stats() {
  local csv_path="$1"
  local header
  header="$(head -n1 "$csv_path" | tr -d '\r')"
  if [ "$header" != "id,pid,speaker_id" ]; then
    echo "m5_gate: invalid manifest header in $csv_path: '$header' (expected 'id,pid,speaker_id')" >&2
    return 1
  fi

  local row_count joined computed_md5
  if ! awk -F, '
    NR == 1 { next }
    {
      gsub(/\r/, "", $0)
      if ($0 == "") next
      if (NF != 3 || $1 !~ /^[0-9]+$/ || $2 == "" || $3 !~ /^[0-9]+$/) {
        print "malformed manifest row at line " NR ": " $0 > "/dev/stderr"
        exit 1
      }
      id = $1 + 0
      if (NR > 2 && id <= prev_id) {
        print "manifest rows are not strictly ordered by numeric id at line " NR > "/dev/stderr"
        exit 1
      }
      prev_id = id
    }
  ' "$csv_path"; then
    return 1
  fi

  row_count="$(awk 'NR > 1 { gsub(/\r/, "", $0); if ($0 != "") c++ } END { print c + 0 }' "$csv_path")"
  joined="$(awk -F, '
    NR == 1 { next }
    {
      gsub(/\r/, "", $0)
      if ($0 == "") next
      item = $1 ":" $2 ":" $3
      if (out == "") out = item; else out = out "," item
    }
    END { printf "%s", out }
  ' "$csv_path")"
  computed_md5="$(printf '%s' "$joined" | calc_md5_stdin)"
  printf '%s|%s\n' "$row_count" "$computed_md5"
}

export_cmd() {
  mkdir -p "$m5_dir"

  if ! live_table_exists "events"; then
    echo "m5_gate: table public.events does not exist" >&2
    exit 1
  fi
  if ! live_column_exists "events" "speaker_id"; then
    echo "m5_gate: events.speaker_id is missing; cannot export M5 manifest" >&2
    exit 1
  fi

  local stats row_count checksum_md5 csv_path meta_path csv_md5
  stats="$(live_speaker_manifest_stats)"
  row_count="${stats%%|*}"
  checksum_md5="${stats#*|}"
  csv_path="$m5_dir/speaker_id_manifest.csv"
  meta_path="$m5_dir/speaker_id_manifest.meta"

  run_psql -c "\copy (SELECT id, pid, speaker_id FROM events WHERE speaker_id IS NOT NULL ORDER BY id) TO STDOUT WITH (FORMAT csv, HEADER true)" \
    | tr -d '\r' > "$csv_path"

  local local_stats
  local_stats="$(compute_csv_manifest_stats "$csv_path")"
  if [ "$local_stats" != "$stats" ]; then
    echo "m5_gate: exported CSV stats ($local_stats) differ from live DB ($stats)" >&2
    exit 1
  fi

  csv_md5="$(calc_md5_file "$csv_path")"
  cat > "$meta_path" <<EOF
schema_columns=id,pid,speaker_id
row_count=$row_count
checksum_md5=$checksum_md5
csv_md5=$csv_md5
exported_at_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)
EOF

  local apps_present=false profiles_present=false
  local apps_count=0 profiles_count=0
  local apps_csv="$m5_dir/speaker_applications.csv"
  local profiles_csv="$m5_dir/speaker_profiles.csv"
  local legacy_dump="$m5_dir/legacy_speaker_tables.dump"
  local legacy_sha_file="$m5_dir/legacy_speaker_tables.dump.sha256"
  local legacy_meta="$m5_dir/legacy_tables.meta"
  local dump_tables=()

  if live_table_exists "speaker_applications"; then
    apps_present=true
    apps_count="$(live_table_count "speaker_applications")"
    run_psql -c "\copy (SELECT * FROM speaker_applications ORDER BY id) TO STDOUT WITH (FORMAT csv, HEADER true)" \
      | tr -d '\r' > "$apps_csv"
    dump_tables+=(-t public.speaker_applications)
  else
    rm -f "$apps_csv"
  fi

  if live_table_exists "speaker_profiles"; then
    profiles_present=true
    profiles_count="$(live_table_count "speaker_profiles")"
    run_psql -c "\copy (SELECT * FROM speaker_profiles ORDER BY id) TO STDOUT WITH (FORMAT csv, HEADER true)" \
      | tr -d '\r' > "$profiles_csv"
    dump_tables+=(-t public.speaker_profiles)
  else
    rm -f "$profiles_csv"
  fi

  local dump_sha256="none"
  local apps_csv_sha256="none"
  local profiles_csv_sha256="none"
  if [ "${#dump_tables[@]}" -gt 0 ]; then
    run_pg_dump -Fc --no-owner --no-acl "${dump_tables[@]}" > "$legacy_dump"
    [ -s "$legacy_dump" ] || { echo "m5_gate: legacy pg_dump produced empty file" >&2; exit 1; }
    dump_sha256="$(calc_sha256_file "$legacy_dump")"
    printf '%s  %s\n' "$dump_sha256" "legacy_speaker_tables.dump" > "$legacy_sha_file"
  fi
  [ -f "$apps_csv" ] && apps_csv_sha256="$(calc_sha256_file "$apps_csv")"
  [ -f "$profiles_csv" ] && profiles_csv_sha256="$(calc_sha256_file "$profiles_csv")"

  cat > "$legacy_meta" <<EOF
speaker_applications_present=$apps_present
speaker_applications_count=$apps_count
speaker_applications_csv_sha256=$apps_csv_sha256
speaker_profiles_present=$profiles_present
speaker_profiles_count=$profiles_count
speaker_profiles_csv_sha256=$profiles_csv_sha256
legacy_dump_sha256=$dump_sha256
exported_at_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)
EOF

  echo "[m5_gate] exported manifest: rows=$row_count checksum_md5=$checksum_md5 dir=$m5_dir"
  echo "[m5_gate] legacy snapshot: speaker_applications=$apps_count speaker_profiles=$profiles_count dump_sha256=$dump_sha256"
}

mark_clean_db_cmd() {
  mkdir -p "$m5_dir"

  if ! live_table_exists "events"; then
    echo "m5_gate: table public.events does not exist" >&2
    exit 1
  fi

  local speaker_rows=0 apps_rows=0 profiles_rows=0
  if live_column_exists "events" "speaker_id"; then
    local stats
    stats="$(live_speaker_manifest_stats)"
    speaker_rows="${stats%%|*}"
  fi
  if live_table_exists "speaker_applications"; then
    apps_rows="$(live_table_count "speaker_applications")"
  fi
  if live_table_exists "speaker_profiles"; then
    profiles_rows="$(live_table_count "speaker_profiles")"
  fi

  if [ "$speaker_rows" != "0" ] || [ "$apps_rows" != "0" ] || [ "$profiles_rows" != "0" ]; then
    echo "m5_gate: Option A clean-DB artifact refused: DB is NOT clean (events.speaker_id=$speaker_rows, speaker_applications=$apps_rows, speaker_profiles=$profiles_rows)" >&2
    exit 1
  fi

  cat > "$m5_dir/option_a_clean_db.meta" <<EOF
mode=option_a_clean_db
events_with_speaker_id=0
speaker_applications=0
speaker_profiles=0
recorded_at_utc=$(date -u +%Y-%m-%dT%H:%M:%SZ)
EOF
  echo "[m5_gate] recorded Option A clean-DB artifact at $m5_dir/option_a_clean_db.meta"
}

verify_legacy_exports() {
  local legacy_meta="$m5_dir/legacy_tables.meta"
  [ -f "$legacy_meta" ] || { echo "m5_gate: missing legacy metadata: $legacy_meta" >&2; return 1; }

  local apps_present profiles_present apps_exp_count profiles_exp_count dump_exp_sha
  local apps_csv_exp_sha profiles_csv_exp_sha
  apps_present="$(read_meta_key "$legacy_meta" "speaker_applications_present")"
  profiles_present="$(read_meta_key "$legacy_meta" "speaker_profiles_present")"
  apps_exp_count="$(read_meta_key "$legacy_meta" "speaker_applications_count")"
  profiles_exp_count="$(read_meta_key "$legacy_meta" "speaker_profiles_count")"
  apps_csv_exp_sha="$(read_meta_key "$legacy_meta" "speaker_applications_csv_sha256")"
  profiles_csv_exp_sha="$(read_meta_key "$legacy_meta" "speaker_profiles_csv_sha256")"
  dump_exp_sha="$(read_meta_key "$legacy_meta" "legacy_dump_sha256")"

  if [ "$apps_present" = "true" ] || [ "$profiles_present" = "true" ]; then
    local legacy_dump="$m5_dir/legacy_speaker_tables.dump"
    local legacy_sha_file="$m5_dir/legacy_speaker_tables.dump.sha256"
    [ -s "$legacy_dump" ] || { echo "m5_gate: missing or empty legacy pg_dump export: $legacy_dump" >&2; return 1; }
    [ -f "$legacy_sha_file" ] || { echo "m5_gate: missing legacy pg_dump checksum file: $legacy_sha_file" >&2; return 1; }

    local actual_dump_sha file_recorded_sha
    actual_dump_sha="$(calc_sha256_file "$legacy_dump")"
    file_recorded_sha="$(awk '{print $1; exit}' "$legacy_sha_file" | tr -d '\r')"
    if [ "$actual_dump_sha" != "$dump_exp_sha" ] || [ "$actual_dump_sha" != "$file_recorded_sha" ]; then
      echo "m5_gate: legacy pg_dump sha256 mismatch (actual=$actual_dump_sha meta=$dump_exp_sha shafile=$file_recorded_sha)" >&2
      return 1
    fi
  fi

  if [ "$apps_present" = "true" ]; then
    local apps_csv="$m5_dir/speaker_applications.csv"
    [ -f "$apps_csv" ] || { echo "m5_gate: missing legacy CSV: $apps_csv" >&2; return 1; }
    local actual_apps_sha
    actual_apps_sha="$(calc_sha256_file "$apps_csv")"
    if [ "$actual_apps_sha" != "$apps_csv_exp_sha" ]; then
      echo "m5_gate: speaker_applications.csv sha256 mismatch" >&2
      return 1
    fi
    if live_table_exists "speaker_applications"; then
      local live_apps_count
      live_apps_count="$(live_table_count "speaker_applications")"
      if [ "$live_apps_count" != "$apps_exp_count" ]; then
        echo "m5_gate: speaker_applications row drift (live=$live_apps_count manifest=$apps_exp_count)" >&2
        return 1
      fi
    fi
  elif [ "$apps_present" = "false" ]; then
    if live_table_exists "speaker_applications"; then
      local live_apps_count
      live_apps_count="$(live_table_count "speaker_applications")"
      if [ "$live_apps_count" != "0" ]; then
        echo "m5_gate: speaker_applications has live rows ($live_apps_count) while legacy_tables.meta claims speaker_applications_present=false" >&2
        return 1
      fi
    fi
  else
    echo "m5_gate: invalid speaker_applications_present='$apps_present' in $legacy_meta" >&2
    return 1
  fi

  if [ "$profiles_present" = "true" ]; then
    local profiles_csv="$m5_dir/speaker_profiles.csv"
    [ -f "$profiles_csv" ] || { echo "m5_gate: missing legacy CSV: $profiles_csv" >&2; return 1; }
    local actual_profiles_sha
    actual_profiles_sha="$(calc_sha256_file "$profiles_csv")"
    if [ "$actual_profiles_sha" != "$profiles_csv_exp_sha" ]; then
      echo "m5_gate: speaker_profiles.csv sha256 mismatch" >&2
      return 1
    fi
    if live_table_exists "speaker_profiles"; then
      local live_profiles_count
      live_profiles_count="$(live_table_count "speaker_profiles")"
      if [ "$live_profiles_count" != "$profiles_exp_count" ]; then
        echo "m5_gate: speaker_profiles row drift (live=$live_profiles_count manifest=$profiles_exp_count)" >&2
        return 1
      fi
    fi
  elif [ "$profiles_present" = "false" ]; then
    if live_table_exists "speaker_profiles"; then
      local live_profiles_count
      live_profiles_count="$(live_table_count "speaker_profiles")"
      if [ "$live_profiles_count" != "0" ]; then
        echo "m5_gate: speaker_profiles has live rows ($live_profiles_count) while legacy_tables.meta claims speaker_profiles_present=false" >&2
        return 1
      fi
    fi
  else
    echo "m5_gate: invalid speaker_profiles_present='$profiles_present' in $legacy_meta" >&2
    return 1
  fi

  return 0
}

verify_dispositions() {
  local manifest_csv="$1"
  local disp_csv="$2"
  local expected_rows="$3"

  [ -f "$disp_csv" ] || { echo "m5_gate: missing disposition report: $disp_csv" >&2; return 1; }

  local header
  header="$(head -n1 "$disp_csv" | tr -d '\r')"
  if [ "$header" != "event_id,disposition" ]; then
    echo "m5_gate: invalid disposition CSV header in $disp_csv: '$header' (expected 'event_id,disposition')" >&2
    return 1
  fi

  awk -F, -v expected="$expected_rows" '
    BEGIN {
      allowed["backfilled"] = 1
      allowed["attendee_kept"] = 1
      allowed["draft_published"] = 1
      allowed["draft_deleted"] = 1
      allowed["not_assigned"] = 1
    }
    FNR == NR {
      if (FNR == 1) next
      gsub(/\r/, "", $0)
      if ($0 == "") next
      manifest[$1] = 1
      manifest_count++
      next
    }
    {
      if (FNR == 1) next
      gsub(/\r/, "", $0)
      if ($0 == "") next
      if (NF != 2) {
        print "m5_gate: malformed disposition row at line " FNR ": " $0 > "/dev/stderr"
        bad = 1; exit 1
      }
      id = $1; val = $2
      gsub(/^[ \t]+|[ \t]+$/, "", id)
      gsub(/^[ \t]+|[ \t]+$/, "", val)
      if (!(id in manifest)) {
        print "m5_gate: extra event_id in dispositions.csv not present in manifest: " id > "/dev/stderr"
        bad = 1; exit 1
      }
      if (id in seen) {
        print "m5_gate: duplicate event_id in dispositions.csv: " id > "/dev/stderr"
        bad = 1; exit 1
      }
      if (!(val in allowed)) {
        print "m5_gate: invalid disposition value for event_id=" id ": \"" val "\" (allowed: backfilled, attendee_kept, draft_published, draft_deleted, not_assigned)" > "/dev/stderr"
        bad = 1; exit 1
      }
      seen[id] = val
      seen_count++
    }
    END {
      if (bad) exit 1
      if ((manifest_count + 0) != (expected + 0)) {
        print "m5_gate: internal manifest count mismatch: " manifest_count " vs " expected > "/dev/stderr"
        exit 1
      }
      for (id in manifest) {
        if (!(id in seen)) {
          print "m5_gate: missing disposition for manifest event_id=" id > "/dev/stderr"
          exit 1
        }
      }
      if ((seen_count + 0) != (manifest_count + 0)) {
        print "m5_gate: disposition count mismatch: seen=" seen_count " expected=" manifest_count > "/dev/stderr"
        exit 1
      }
    }
  ' "$manifest_csv" "$disp_csv"
}

verify_cmd() {
  if [ "$drop_legacy_tables" = 1 ] && [ "$q39_approved" != 1 ]; then
    echo "m5_gate: refusing destructive legacy contraction without explicit --q39-approved (Q50/V50 non-destructive gate)" >&2
    exit 1
  fi

  if ! live_table_exists "events"; then
    echo "m5_gate: table public.events does not exist" >&2
    exit 1
  fi
  if ! live_column_exists "events" "speaker_id"; then
    echo "m5_gate: events.speaker_id column is missing from live DB (unexpected destructive contraction)" >&2
    exit 1
  fi

  local manifest_csv="$m5_dir/speaker_id_manifest.csv"
  local manifest_meta="$m5_dir/speaker_id_manifest.meta"
  local disp_csv="$m5_dir/dispositions.csv"
  local clean_meta="$m5_dir/option_a_clean_db.meta"

  if [ -f "$manifest_csv" ] || [ -f "$manifest_meta" ]; then
    [ -f "$manifest_csv" ] || { echo "m5_gate: missing manifest CSV: $manifest_csv" >&2; exit 1; }
    [ -f "$manifest_meta" ] || { echo "m5_gate: missing manifest metadata: $manifest_meta" >&2; exit 1; }

    local schema_cols exp_count exp_md5 exp_csv_md5 actual_csv_md5 csv_stats live_stats
    schema_cols="$(read_meta_key "$manifest_meta" "schema_columns")"
    exp_count="$(read_meta_key "$manifest_meta" "row_count")"
    exp_md5="$(read_meta_key "$manifest_meta" "checksum_md5")"
    exp_csv_md5="$(read_meta_key "$manifest_meta" "csv_md5")"

    if [ "$schema_cols" != "id,pid,speaker_id" ]; then
      echo "m5_gate: invalid schema_columns in $manifest_meta: '$schema_cols' (must exclude mutable status column)" >&2
      exit 1
    fi

    actual_csv_md5="$(calc_md5_file "$manifest_csv")"
    if [ "$actual_csv_md5" != "$exp_csv_md5" ]; then
      echo "m5_gate: manifest CSV file checksum mismatch (tampered CSV or meta): actual=$actual_csv_md5 meta=$exp_csv_md5" >&2
      exit 1
    fi

    csv_stats="$(compute_csv_manifest_stats "$manifest_csv")"
    if [ "$csv_stats" != "${exp_count}|${exp_md5}" ]; then
      echo "m5_gate: manifest CSV stats ($csv_stats) do not match metadata (${exp_count}|${exp_md5})" >&2
      exit 1
    fi

    live_stats="$(live_speaker_manifest_stats)"
    if [ "$live_stats" != "$csv_stats" ]; then
      echo "m5_gate: live DB drift detected! live=$live_stats manifest=$csv_stats" >&2
      exit 1
    fi

    verify_dispositions "$manifest_csv" "$disp_csv" "$exp_count"
    verify_legacy_exports

    if [ "$drop_legacy_tables" = 1 ]; then
      echo "[m5_gate] verified manifest ($exp_count rows, md5=$exp_md5), dispositions, and legacy backups (Q39 approved)."
    else
      echo "[m5_gate] verified manifest ($exp_count rows, md5=$exp_md5), dispositions, and legacy backups; Q50/V50 non-destructive mode preserves speaker_id/speaker_applications/speaker_profiles."
    fi
    return 0
  fi

  if [ -f "$clean_meta" ]; then
    local mode
    mode="$(read_meta_key "$clean_meta" "mode")"
    if [ "$mode" != "option_a_clean_db" ]; then
      echo "m5_gate: invalid Option A clean-DB mode in $clean_meta: '$mode'" >&2
      exit 1
    fi

    local live_stats live_speaker_rows live_apps live_profiles
    live_stats="$(live_speaker_manifest_stats)"
    live_speaker_rows="${live_stats%%|*}"
    live_apps=0
    live_profiles=0
    live_table_exists "speaker_applications" && live_apps="$(live_table_count "speaker_applications")"
    live_table_exists "speaker_profiles" && live_profiles="$(live_table_count "speaker_profiles")"

    if [ "$live_speaker_rows" != "0" ] || [ "$live_apps" != "0" ] || [ "$live_profiles" != "0" ]; then
      echo "m5_gate: Option A clean-DB gate FAILED — live DB contains legacy rows (events.speaker_id=$live_speaker_rows, speaker_applications=$live_apps, speaker_profiles=$live_profiles)" >&2
      exit 1
    fi

    echo "[m5_gate] verified Option A clean-DB artifact against 0-row live DB; Q50/V50 non-destructive mode preserved."
    return 0
  fi

  echo "m5_gate: FAILED CLOSED — neither M5 manifest ($manifest_csv) nor Option A clean-DB artifact ($clean_meta) exists." >&2
  exit 1
}

case "$cmd" in
  export) export_cmd ;;
  mark-clean-db) mark_clean_db_cmd ;;
  verify) verify_cmd ;;
esac
