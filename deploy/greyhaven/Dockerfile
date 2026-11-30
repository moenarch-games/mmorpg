# syntax=docker/dockerfile:1
# The dedicated Greyhaven server release (#1355): `mmorpg-zone-host` with the `postgres`
# feature, built from the committed Cargo.lock and rust-toolchain.toml. Build from the
# repository root with `deploy/greyhaven/greyhavenctl build` (it passes the commit).
FROM rust:1-bookworm AS build
ARG MMORPG_BUILD_COMMIT=unknown
# Optional: limit parallel rustc jobs on a small build machine.
ARG CARGO_BUILD_JOBS
ENV CARGO_TARGET_DIR=/build/target CARGO_INCREMENTAL=0
WORKDIR /src
COPY . .
# rust-toolchain.toml selects the toolchain; rustup installs it on first use.
RUN --mount=type=cache,id=mmorpg-greyhaven-cargo,target=/usr/local/cargo/registry \
    --mount=type=cache,id=mmorpg-greyhaven-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=mmorpg-greyhaven-target,target=/build/target \
    MMORPG_BUILD_COMMIT="$MMORPG_BUILD_COMMIT" \
    cargo build --release --locked -p mmorpg-game-server --features postgres --bin mmorpg-zone-host \
    && install -D -m 0755 /build/target/release/mmorpg-zone-host /out/mmorpg-zone-host \
    && /out/mmorpg-zone-host --version > /out/release.json \
    && sha256sum Cargo.lock | cut -d' ' -f1 > /out/cargo-lock.sha256

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/mmorpg-zone-host /usr/local/bin/mmorpg-zone-host
COPY --from=build /out/release.json /out/cargo-lock.sha256 /usr/share/mmorpg/
# greyhavenctl runs the container as the operator's user so the state directory stays theirs.
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/mmorpg-zone-host"]
