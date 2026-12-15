#!/bin/sh
# Generate a self-signed certificate at container start when none is provided.
# Production: mount a real certificate and key at /etc/nginx/certs/tls.crt and tls.key
# (operator step, see docs/runbooks/go-live-checklist.md). Nothing here is ever committed.
set -eu
dir=/etc/nginx/certs
pub_dir=/etc/nginx/public-certs
san="${PROXY_TLS_SAN:-DNS:localhost,IP:127.0.0.1}"
state="v2:${san}"
# Lifetime of a newly generated CA + leaf, and how early an existing pair is replaced. Renewal only
# happens where the cert volume is writable (the proxy-certs one-shot); the read-only proxy just warns.
# A new pair means a new CA: restart every service that trusts proxy.crt (api, worker, scheduler).
days="${PROXY_TLS_DAYS:-30}"
renew_days="${PROXY_TLS_RENEW_BEFORE_DAYS:-7}"
for n in "$days" "$renew_days"; do
  # Plain decimal only: a leading zero (08) is octal in shell arithmetic.
  case "$n" in
    "" | *[!0-9]* | 0?* ) echo "40-selfsigned-cert: PROXY_TLS_DAYS and PROXY_TLS_RENEW_BEFORE_DAYS must be decimal integers without leading zeros" >&2; exit 2 ;;
  esac
done
if [ "$days" -lt 1 ] || [ "$days" -gt 3650 ] || [ "$renew_days" -lt 1 ] || [ "$renew_days" -ge "$days" ]; then
  echo "40-selfsigned-cert: need 1 <= PROXY_TLS_RENEW_BEFORE_DAYS < PROXY_TLS_DAYS <= 3650" >&2
  exit 2
fi
renew_secs=$((renew_days * 86400))

expiring_soon() {
  # tls.crt starts with the leaf; check it and the CA.
  ! openssl x509 -in "$dir/tls.crt" -noout -checkend "$renew_secs" >/dev/null 2>&1 \
    || ! openssl x509 -in "$dir/ca.crt" -noout -checkend "$renew_secs" >/dev/null 2>&1
}

export_public_cert() {
  [ "${PROXY_EXPORT_PUBLIC_CERT:-false}" = "true" ] || return 0
  if [ -d "$pub_dir" ]; then
    if [ -f "$dir/.selfsigned-san" ]; then
      # Prefer CA cert (CA:TRUE) so rustls-webpki accepts it as a trust anchor for leaf tls.crt.
      src="$dir/tls.crt"
      [ -s "$dir/ca.crt" ] && src="$dir/ca.crt"
      cp "$src" "$pub_dir/proxy.crt"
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
  if [ -s "$dir/ca.crt" ] && [ "$(cat "$dir/.selfsigned-san" 2>/dev/null || true)" = "$state" ]; then
    if ! expiring_soon; then
      echo "40-selfsigned-cert: reusing existing self-signed certificate ($san)"
      export_public_cert
      exit 0
    fi
    if [ ! -w "$dir" ]; then
      echo "40-selfsigned-cert: WARNING self-signed certificate expires within ${renew_days} days;" \
        "run the proxy-certs service to renew it, then restart proxy, minio-proxy, api, worker, scheduler" >&2
      export_public_cert
      exit 0
    fi
    echo "40-selfsigned-cert: self-signed certificate expires within ${renew_days} days, renewing"
  fi
fi

mkdir -p "$dir"
first_san="${san%%,*}"
cn="${first_san#DNS:}"
cn="${cn#IP:}"
[ -n "$cn" ] || cn="localhost"
cn="$(printf '%s' "$cn" | cut -c1-64)"

workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

cat > "$workdir/ca.cnf" <<'EOF'
[req]
distinguished_name = dn
x509_extensions = v3_ca
prompt = no
[dn]
CN = Event Platform Self-Signed CA
[v3_ca]
basicConstraints = critical,CA:TRUE,pathlen:0
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
EOF

cat > "$workdir/leaf.ext" <<EOF
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature,keyEncipherment
extendedKeyUsage = serverAuth
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid,issuer
subjectAltName = ${san}
EOF

# Generate a CA (CA:TRUE) + leaf (CA:FALSE, serverAuth) pair because rustls-webpki rejects CaUsedAsEndEntity.
openssl req -x509 -newkey rsa:2048 -nodes -days "$days" \
  -config "$workdir/ca.cnf" -keyout "$workdir/ca.key" -out "$dir/ca.crt" 2>/dev/null
openssl req -new -newkey rsa:2048 -nodes \
  -keyout "$dir/tls.key" -subj "/CN=$cn" -out "$workdir/leaf.csr" 2>/dev/null
openssl x509 -req -in "$workdir/leaf.csr" \
  -CA "$dir/ca.crt" -CAkey "$workdir/ca.key" -CAcreateserial -CAserial "$workdir/ca.srl" \
  -out "$workdir/leaf.crt" -days "$days" -extfile "$workdir/leaf.ext" 2>/dev/null

cat "$workdir/leaf.crt" "$dir/ca.crt" > "$dir/tls.crt"
chmod 600 "$dir/tls.key"
chmod 644 "$dir/tls.crt" "$dir/ca.crt"
printf '%s' "$state" > "$dir/.selfsigned-san"
export_public_cert
echo "40-selfsigned-cert: generated a ${days}-day self-signed CA + leaf certificate ($san)"
