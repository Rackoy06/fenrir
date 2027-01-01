# Server image: Fenrir Media Server plus the browser player. Build from the repo root:
#   docker build -f deploy/Dockerfile -t fenrir-server .
# Built and tested by .github/workflows/ci.yml.
FROM rust:1.101-trixie AS build
RUN rustup target add wasm32-unknown-unknown && cargo install wasm-bindgen-cli --version 0.2.132 --locked
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# The key for posters and descriptions is a build secret, not part of the source.
RUN --mount=type=secret,id=tmdb_key --mount=type=secret,id=tvdb_key \
    FENRIR_TMDB_KEY="$(cat /run/secrets/tmdb_key 2>/dev/null)" \
    FENRIR_TVDB_KEY="$(cat /run/secrets/tvdb_key 2>/dev/null)" cargo build --release --locked -p fenrir-server
RUN cargo build --release --locked -p fenrir-ui --features web --target wasm32-unknown-unknown
RUN wasm-bindgen --target web --no-typescript --out-dir /web --out-name fenrir target/wasm32-unknown-unknown/release/fenrir.wasm
RUN cp -r crates/ui/web/. /web/ && mkdir /config

FROM debian:trixie-slim
LABEL org.opencontainers.image.source=https://github.com/Rackoy06/fenrir
# FFmpeg converts what the viewer's device cannot play. The drivers let it use
# Intel or AMD graphics when /dev/dri is passed to the container.
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg ca-certificates mesa-va-drivers \
    $([ "$(dpkg --print-architecture)" = amd64 ] && echo intel-media-va-driver) && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/fenrir-server /usr/local/bin/
COPY --from=build /web /usr/share/fenrir/web
COPY --chmod=755 deploy/entrypoint.sh /usr/local/bin/fenrir-entrypoint
COPY --from=build --chown=568:568 /config /config
ENV FENRIR_DATA=/config FENRIR_BIND=0.0.0.0:8940 FENRIR_WEB_DIR=/usr/share/fenrir/web
# Starts as root only to fix /config ownership; the server runs as PUID:PGID.
EXPOSE 8940
HEALTHCHECK --interval=30s --timeout=10s CMD ["fenrir-server", "health"]
ENTRYPOINT ["fenrir-entrypoint"]
