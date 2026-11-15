#!/bin/sh
# Configure optional MinIO S3 proxy routes after 20-envsubst-on-templates.sh.
set -eu

role="${PROXY_ROLE:-app}"
resolver_addr="${PROXY_RESOLVER:-127.0.0.11}"

write_tls_params() {
  cat <<'EOF'
    ssl_certificate     /etc/nginx/certs/tls.crt;
    ssl_certificate_key /etc/nginx/certs/tls.key;
    ssl_protocols       TLSv1.2 TLSv1.3;
    ssl_ciphers         ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES256-GCM-SHA384:ECDHE-RSA-AES256-GCM-SHA384;
    ssl_prefer_server_ciphers off;
    ssl_session_timeout 1d;
    add_header Strict-Transport-Security "max-age=15552000; includeSubDomains" always;
EOF
}

if [ "$role" = "minio-proxy" ]; then
  cat > /etc/nginx/conf.d/default.conf <<EOF
server_tokens off;

log_format safe '\$remote_addr [\$time_local] "\$request_method \$uri \$server_protocol" '
                '\$status \$body_bytes_sent rt=\$request_time rid=\$request_id';
access_log /dev/stdout safe;
error_log /dev/stderr warn;

resolver ${resolver_addr} valid=10s ipv6=off;

server {
    listen 9443 ssl;
    http2 on;
    server_name _;

$(write_tls_params)
    ssl_session_cache   shared:SSL_MINIO:10m;
    ssl_session_tickets off;

    location = /_proxy_health {
        access_log off;
        allow 127.0.0.1;
        deny all;
        return 200 "ok\n";
    }

    location / {
        include /etc/nginx/snippets/minio-location.conf;
    }
}
EOF
  rm -f /etc/nginx/conf.d/minio-vhost.conf /etc/nginx/conf.d/minio-path.inc
  exit 0
fi

# Primary app proxy role: reset dynamic includes on every boot.
: > /etc/nginx/conf.d/minio-path.inc
rm -f /etc/nginx/conf.d/minio-vhost.conf

bucket="${PROXY_MINIO_PATH_BUCKET:-}"
case "$bucket" in
  "") ;;
  *[!A-Za-z0-9._-]* | .* )
    echo "45-minio-routes.sh: invalid PROXY_MINIO_PATH_BUCKET: $bucket" >&2
    exit 2
    ;;
  *)
    cat > /etc/nginx/conf.d/minio-path.inc <<EOF
    location ^~ /${bucket}/ {
        include /etc/nginx/snippets/minio-location.conf;
    }
EOF
    ;;
esac

vhost="${PROXY_MINIO_SERVER_NAME:-}"
if [ -n "$vhost" ]; then
  case "$vhost" in
    *[!A-Za-z0-9.*_-]* )
      echo "45-minio-routes.sh: invalid PROXY_MINIO_SERVER_NAME: $vhost" >&2
      exit 2
      ;;
  esac
  cat > /etc/nginx/conf.d/minio-vhost.conf <<EOF
server {
    listen 443 ssl;
    http2 on;
    server_name ${vhost};

    resolver ${resolver_addr} valid=10s ipv6=off;
$(write_tls_params)

    location / {
        include /etc/nginx/snippets/minio-location.conf;
    }
}
EOF
fi
