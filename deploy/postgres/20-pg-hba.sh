#!/bin/sh
# Runs once, at first initialisation, after 10-roles.sh. Replaces the stock pg_hba.conf (which ends in
# `host all all all scram-sha-256`, any user, with or without TLS) with an explicit one (SEC-10):
#   - unix socket (inside this container only: init, healthcheck, backup.sh, restore.sh): scram, any role,
#     so the superuser is reachable by `docker compose exec` and by nothing on the network;
#   - TCP: TLS only, and only the three application roles. The superuser has no TCP rule, so it is
#     refused from every address, loopback included.
# The file is read by the final server start; the temporary init server keeps the stock rules.
# An existing data volume keeps its old file: apply the same content by hand (docs/runbooks).
set -eu
cat > "$PGDATA/pg_hba.conf" <<'HBA'
# TYPE      DATABASE  USER                                ADDRESS     METHOD
local       all       all                                             scram-sha-256
hostssl     all       app_owner,app_runtime,app_queue     0.0.0.0/0   scram-sha-256
hostssl     all       app_owner,app_runtime,app_queue     ::/0        scram-sha-256
hostnossl   all       all                                 0.0.0.0/0   reject
hostnossl   all       all                                 ::/0        reject
host        all       all                                 0.0.0.0/0   reject
host        all       all                                 ::/0        reject
HBA
