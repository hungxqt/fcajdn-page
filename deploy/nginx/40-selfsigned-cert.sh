#!/bin/sh
# Generate a self-signed certificate at container start when none is provided.
# Production: mount a real certificate and key at /etc/nginx/certs/tls.crt and tls.key
# (operator step, see docs/runbooks/go-live-checklist.md). Nothing here is ever committed.
set -eu
dir=/etc/nginx/certs
pub_dir=/etc/nginx/public-certs
san="${PROXY_TLS_SAN:-DNS:localhost,IP:127.0.0.1}"

export_public_cert() {
  [ "${PROXY_EXPORT_PUBLIC_CERT:-false}" = "true" ] || return 0
  if [ -d "$pub_dir" ]; then
    if [ -f "$dir/.selfsigned-san" ]; then
      cp "$dir/tls.crt" "$pub_dir/proxy.crt"
      chmod 644 "$pub_dir/proxy.crt"
    else
      # Real operator-provided CA certificate: remove any old self-signed export.
      rm -f "$pub_dir/proxy.crt"
    fi
  fi
}

if [ -s "$dir/tls.crt" ] && [ -s "$dir/tls.key" ]; then
  if [ ! -f "$dir/.selfsigned-san" ]; then
    echo "40-selfsigned-cert: using the provided certificate"
    export_public_cert
    exit 0
  fi
  if [ "$(cat "$dir/.selfsigned-san" 2>/dev/null || true)" = "$san" ]; then
    echo "40-selfsigned-cert: reusing existing self-signed certificate ($san)"
    export_public_cert
    exit 0
  fi
fi

mkdir -p "$dir"
first_san="${san%%,*}"
cn="${first_san#DNS:}"
cn="${cn#IP:}"
[ -n "$cn" ] || cn="localhost"
cn="$(printf '%s' "$cn" | cut -c1-64)"

openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -keyout "$dir/tls.key" -out "$dir/tls.crt" \
  -subj "/CN=$cn" \
  -addext "subjectAltName=$san" 2>/dev/null
chmod 600 "$dir/tls.key"
chmod 644 "$dir/tls.crt"
printf '%s' "$san" > "$dir/.selfsigned-san"
export_public_cert
echo "40-selfsigned-cert: generated a 30-day self-signed certificate ($san)"
