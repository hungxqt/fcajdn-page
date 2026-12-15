# Reverse proxy (design 11.10, 11.14): TLS termination, HTTP -> HTTPS, per-IP rate limits.
# Files are COPYed into the image: bind mounts from the repo path do not work on Docker Desktop.
FROM nginx:1.30.8-alpine@sha256:8eb04fe3b385090e9aa02961f77398ad09b6bf33ab07f6669a5bb7acce22c0d3
RUN apk upgrade --no-cache && apk add --no-cache openssl
# Only variables starting with PROXY_ are substituted into the template ($host etc. stay intact).
ENV NGINX_ENVSUBST_FILTER=^PROXY_ \
    PROXY_HTTPS_PORT=443 \
    PROXY_AUTH_INIT_RATE=300r/m \
    PROXY_AUTH_INIT_BURST=100 \
    PROXY_AUTH_RATE=120r/m \
    PROXY_AUTH_BURST=60 \
    PROXY_AUTH_REGISTER_RATE=30r/m \
    PROXY_AUTH_REGISTER_BURST=10 \
    PROXY_AUTH_RESET_RATE=20r/m \
    PROXY_AUTH_RESET_BURST=5 \
    PROXY_API_RATE=300r/m \
    PROXY_API_BURST=50 \
    PROXY_WEBHOOK_RATE=120r/m \
    PROXY_WEBHOOK_BURST=30 \
    PROXY_STATIC_RATE=100r/s \
    PROXY_STATIC_BURST=200 \
    PROXY_UPSTREAM=api:5150 \
    PROXY_RESOLVER=127.0.0.11 \
    PROXY_HEALTH_ALLOW_CIDR=127.0.0.1/32 \
    PROXY_ROLE=app \
    PROXY_MINIO_SERVER_NAME= \
    PROXY_MINIO_PATH_BUCKET= \
    PROXY_TLS_SAN=DNS:localhost,IP:127.0.0.1 \
    PROXY_TLS_DAYS=30 \
    PROXY_TLS_RENEW_BEFORE_DAYS=7 \
    PROXY_REAL_IP_FROM= \
    PROXY_REAL_IP_HEADER=CF-Connecting-IP
COPY nginx.conf.template /etc/nginx/templates/default.conf.template
COPY api-headers.conf /etc/nginx/snippets/api-headers.conf
COPY minio-location.conf /etc/nginx/snippets/minio-location.conf
COPY 40-selfsigned-cert.sh /docker-entrypoint.d/40-selfsigned-cert.sh
COPY 45-minio-routes.sh /docker-entrypoint.d/45-minio-routes.sh
COPY 46-real-ip.sh /docker-entrypoint.d/46-real-ip.sh
# The stock `main` access log carries the query string, User-Agent and X-Forwarded-For (design 11.13);
# the template defines its own `safe` log format instead.
RUN chmod +x /docker-entrypoint.d/40-selfsigned-cert.sh /docker-entrypoint.d/45-minio-routes.sh \
       /docker-entrypoint.d/46-real-ip.sh \
    && mkdir -p /etc/nginx/certs /etc/nginx/public-certs \
    && rm -f /etc/nginx/conf.d/default.conf \
    && sed -i '/access_log/d' /etc/nginx/nginx.conf
