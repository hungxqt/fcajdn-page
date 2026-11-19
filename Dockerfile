# syntax=docker/dockerfile:1.7
# Production image (design 14.1): one binary, `config/`, built SPA `frontend/dist/`, non-root.
# Templates are embedded with include_dir! (src/mailers/*), so src/ is not copied. Started from
# `cargo loco generate deployment docker --environment production`, then adapted.
#
#   docker build -t event-platform:$(git rev-parse --short HEAD) --build-arg BUILD_SHA=$(git rev-parse --short HEAD) .
#
# The final image has no HEALTHCHECK: the proxy and Compose check /_readiness.

FROM node:22-bookworm-slim@sha256:e9f565d32859f0cbfb52125eafe8be39390f24dac302dc3cdf566e8ba3ab21ee AS frontend
WORKDIR /usr/src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --ignore-scripts
COPY frontend/ ./
RUN npm run build

FROM rust:1.95.0-slim-bookworm@sha256:d7482085ff5b415f84dba5647ae71606650bdef00db7aeb69f4b3d170c3e4082 AS builder
# rust-toolchain.toml pins 1.95.0 with clippy/rustfmt; this image has no need to fetch them.
ENV RUSTUP_TOOLCHAIN=1.95.0 \
    CARGO_TERM_COLOR=never
WORKDIR /usr/src
COPY . .
ARG BUILD_SHA=dev
ENV BUILD_SHA=${BUILD_SHA}
# Cache mounts keep the registry and the incremental target dir between builds. The binary is
# copied out of the cache mount because the mount is not part of the layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/usr/src/target \
    cargo build --release --locked --bin event_platform-cli \
    && cp target/release/event_platform-cli /usr/src/event_platform-cli

FROM debian:12-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc
RUN apt-get update \
    && apt-get upgrade -y --no-install-recommends \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /etc/ssl/proxy-certs \
    && useradd --system --uid 10001 --user-group --home-dir /usr/app --shell /usr/sbin/nologin app
WORKDIR /usr/app
# Only production.yaml and built SPA assets: development.yaml and test.yaml hold committed, publicly known secrets.
COPY --from=builder /usr/src/config/production.yaml config/production.yaml
COPY --from=frontend /usr/src/frontend/dist frontend/dist
COPY --from=builder /usr/src/event_platform-cli event_platform-cli
USER 10001:10001
ENV LOCO_ENV=production
ENTRYPOINT ["/usr/app/event_platform-cli"]
CMD ["start"]
