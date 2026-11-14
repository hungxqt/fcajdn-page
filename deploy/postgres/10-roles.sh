#!/bin/sh
# Runs once, at first initialisation of the data directory, as the superuser.
set -eu
: "${APP_OWNER_PASSWORD:?}" "${APP_RUNTIME_PASSWORD:?}" "${APP_QUEUE_PASSWORD:?}"
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
  -v dbname="$POSTGRES_DB" \
  -v owner_pw="$APP_OWNER_PASSWORD" \
  -v runtime_pw="$APP_RUNTIME_PASSWORD" \
  -v queue_pw="$APP_QUEUE_PASSWORD" \
  -f /opt/roles.sql
