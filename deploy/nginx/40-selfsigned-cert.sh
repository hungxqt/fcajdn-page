#!/bin/sh
# Generate a self-signed certificate at container start when none is provided.
# Production: mount a real certificate and key at /etc/nginx/certs/tls.crt and tls.key
# (operator step, see docs/runbooks/go-live-checklist.md). Nothing here is ever committed.
set -eu
dir=/etc/nginx/certs
if [ -s "$dir/tls.crt" ] && [ -s "$dir/tls.key" ]; then
  echo "40-selfsigned-cert: using the provided certificate"
  exit 0
fi
mkdir -p "$dir"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -keyout "$dir/tls.key" -out "$dir/tls.crt" \
  -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" 2>/dev/null
chmod 600 "$dir/tls.key"
echo "40-selfsigned-cert: generated a 30-day self-signed certificate for localhost (local use only)"
