# syntax=docker/dockerfile:1.7
# Production image (design 14.1): one binary, `config/`, non-root. Templates are embedded with
# include_dir! (src/mailers/*), so src/ is not copied. Started from
# `cargo loco generate deployment docker --environment production`, then adapted.
#
#   docker build -t event-platform:$(git rev-parse --short HEAD) --build-arg BUILD_SHA=$(git rev-parse --short HEAD) .
#
# The final image has no HEALTHCHECK: the proxy and Compose check /_readiness.

FROM rust:1.95.0-slim-bookworm AS builder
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
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --user-group --home-dir /usr/app --shell /usr/sbin/nologin app
WORKDIR /usr/app
COPY --from=builder /usr/src/config config
COPY --from=builder /usr/src/event_platform-cli event_platform-cli
USER 10001:10001
ENV LOCO_ENV=production
ENTRYPOINT ["/usr/app/event_platform-cli"]
CMD ["start"]
