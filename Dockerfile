# Exact patch version, Alpine and image digest pinned: a rebuild never jumps to a new Rust or Alpine on its own and a re-tagged
# image is not pulled. Bump on purpose together with rust-toolchain.toml, the CI toolchain and `alpine:3.25` in
# docker-compose.shipped.yml.
FROM rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS base

# --locked and a pinned version: the image builds the same tools every time, not whatever crates.io has today.
# sqlx-cli runs the migrations (`just migrate-up`; shipped to the server as ./bin/sqlx), cargo-deny audits the dependencies.
RUN rustup component add rustfmt clippy \
    && cargo install sqlx-cli --locked --version 0.9.1 --no-default-features --features postgres \
    && cargo install cargo-deny --locked --version 0.22.3 \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/git

# cargo-deny fetches the RustSec advisory database with the git command line
RUN apk add --no-cache git

# Local development only: the `app` service of docker-compose.yml builds this stage. The source is mounted and cargo runs inside
# (`docker compose exec app cargo ...`), as a non-root user with the UID/GID of the host user, so the files cargo writes into the
# mounted source (.sqlx/, Cargo.lock) belong to the owner. Cargo builds dependencies' build scripts and proc-macros here, which is
# why none of that runs on the host.
# mold links debug binaries about twice as fast as the default linker. RUSTFLAGS overrides every `rustflags` of a cargo config:
# a flag added there must be added here too.
FROM base AS development
ARG UID=1000
ARG GID=1000
RUN apk add --no-cache mold \
    && addgroup -g "$GID" dev \
    && adduser -D -u "$UID" -G dev dev \
    && mkdir /cargo /target \
    && chown dev:dev /cargo /target
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold" \
    CARGO_HOME=/cargo \
    CARGO_TARGET_DIR=/target
USER dev
WORKDIR /workspace
