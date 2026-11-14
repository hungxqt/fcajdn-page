#!/bin/sh
# Generate a self-signed server certificate, then hand over to the stock entrypoint with ssl=on.
set -eu
if [ "$1" = "postgres" ] && [ "$(id -u)" = "0" ]; then
  dir=/var/lib/postgresql/tls
  mkdir -p "$dir"
  if [ ! -s "$dir/server.crt" ]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=postgres" \
      -keyout "$dir/server.key" -out "$dir/server.crt" 2>/dev/null
  fi
  chown postgres:postgres "$dir" "$dir/server.key" "$dir/server.crt"
  chmod 600 "$dir/server.key"
  set -- "$@" -c ssl=on -c ssl_cert_file="$dir/server.crt" -c ssl_key_file="$dir/server.key"
  echo "entrypoint-tls: ssl=on with a self-signed certificate (local use only)"
fi
exec docker-entrypoint.sh "$@"
