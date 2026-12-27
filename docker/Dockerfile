# The server for tables that nobody who plays runs (docs/SERVER.md). Build from the root of the checkout:
#   docker compose -f docker/compose.yaml build
# Its version must be the one of the players' app: build from the commit that the app was released from.

# the compiler of the released app (.github/workflows/release.yml), on the same Debian as the image that runs it
FROM rust:1.100.1-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git && rm -rf /var/lib/apt/lists/*
WORKDIR /src

# Forge's cards: the res folder of the commit that the checkout names, and nothing else of Forge. The scripts have to
# arrive as they are, line endings and all. The names of so many files are asked for in one request, which GitHub
# refuses when git sends it in pieces: hence the big buffer.
COPY crates/rf-app/FORGE_COMMIT /tmp/forge-commit
RUN git init -q /forge \
    && git -C /forge config core.autocrlf false \
    && git -C /forge config http.postBuffer 104857600 \
    && git -C /forge remote add origin https://github.com/Card-Forge/forge \
    && git -C /forge sparse-checkout set --no-cone /forge-gui/res/ \
    && git -C /forge fetch -q --depth 1 --filter=blob:none origin "$(tr -d '[:space:]' < /tmp/forge-commit)" \
    && git -C /forge checkout -q FETCH_HEAD

COPY . .
RUN cargo build --locked --profile ship -p rf-app --no-default-features --bin rustyforge-server
# as `tools/ship.sh pack` does, with what is compiled already
RUN cargo build --locked --profile ship -p rf-cli \
    && target/ship/rf --res /forge/forge-gui/res pack ship/res

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin rustyforge \
    && install -d -m 0700 -o rustyforge -g rustyforge /data
COPY --from=build /src/target/ship/rustyforge-server /usr/local/bin/rustyforge-server
COPY --from=build /src/ship/res /usr/share/rustyforge/res
ENV FORGE_RES=/usr/share/rustyforge/res \
    RUSTYFORGE_DATA=/data \
    RUSTYFORGE_PORT=4433 \
    HOME=/data
USER rustyforge
VOLUME /data
EXPOSE 4433/udp
# reading the cards takes a while
HEALTHCHECK --interval=30s --timeout=10s --start-period=180s CMD ["rustyforge-server", "--health"]
ENTRYPOINT ["rustyforge-server"]
