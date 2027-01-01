# syntax=docker/dockerfile:1
#
# The expressir container image (expressir-rs#314): a multi-stage build
# that compiles the `expressir` CLI and the C ABI cdylib on
# rust:1-bookworm, then ships them on debian:bookworm-slim with the C
# header, running as the non-root `expressir` user (uid 10001).
#
# Published images (ghcr.io/expressir/expressir-rs:<version>, <major>.<minor>,
# latest) are built and smoke tested by .github/workflows/distribution.yml.
#
#   docker build --build-arg EXPRESSIR_VERSION=2.5.37 -t expressir:2.5.37 .
#   scripts/container_smoke_test.sh expressir:2.5.37 2.5.37
#   docker run --rm expressir:2.5.37 version
#   docker run --rm -v "$PWD:/work" expressir:2.5.37 parse /work/schema.exp
#   cat schema.exp | docker run --rm -i expressir:2.5.37 format -
#
# The C ABI consumers inside the image find the header at
# /usr/local/include/expressir.h and the cdylib at
# /usr/local/lib/libexpressir.so. See docs/distribution.md.

FROM rust:1-bookworm AS builder

WORKDIR /src

# Only the crate inputs: the manifest, the tracked lockfile (the
# parsanol pin rides it), build.rs, sources, and the grammar assets
# src/lib.rs embeds with include_str! (assets/*.parg, assets/p21/...).
COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src

# The CLI plus the cdylib (`libexpressir.so`) for C ABIs. `--locked`
# keeps the dependency set pinned to Cargo.lock.
RUN cargo build --release --locked --bin expressir --lib

FROM debian:bookworm-slim AS runtime

# OCI metadata: the source label links the GHCR package to this repository
# and makes it inherit the repository's access; the release workflow passes
# the release version through EXPRESSIR_VERSION.
ARG EXPRESSIR_VERSION=dev
LABEL org.opencontainers.image.title="expressir" \
      org.opencontainers.image.description="Rust engine for EXPRESS (ISO 10303-11) schemas and Part 21 populations" \
      org.opencontainers.image.source="https://github.com/expressir/expressir-rs" \
      org.opencontainers.image.url="https://github.com/expressir/expressir-rs" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${EXPRESSIR_VERSION}"

# ca-certificates keeps TLS tooling usable inside the image; the
# expressir group/user give the CLI a fixed non-root identity.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 expressir \
    && useradd --system --uid 10001 --gid expressir \
         --create-home --home-dir /home/expressir \
         --shell /usr/sbin/nologin expressir

COPY --from=builder /src/target/release/expressir /usr/local/bin/expressir
COPY --from=builder /src/target/release/libexpressir.so /usr/local/lib/libexpressir.so
COPY include/expressir.h /usr/local/include/expressir.h

# Refresh the loader cache so `-lexpressir` resolves the cdylib.
RUN ldconfig

USER expressir
WORKDIR /work

ENTRYPOINT ["expressir"]
CMD ["help"]
