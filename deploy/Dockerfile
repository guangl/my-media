FROM debian:bookworm-slim AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libvips-tools ffmpeg fonts-noto-cjk && rm -rf /var/lib/apt/lists/* \
    && install -d -m 0700 -o 65532 -g 65532 /var/lib/mymedia

FROM oven/bun:1.4.5 AS bun
FROM node:24-bookworm-slim AS ui
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun
WORKDIR /src/web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

FROM rust:slim-bookworm AS backend
WORKDIR /src/server
COPY contracts/ /src/contracts/
COPY server/ ./
RUN cargo build --locked --release -p mymedia

FROM runtime
COPY --from=backend /src/server/target/release/mymedia ./mymedia
COPY --from=ui /src/web/dist ./web/dist
ENV MYMEDIA_BIND=0.0.0.0:8787 MYMEDIA_DATA_DIR=/var/lib/mymedia
EXPOSE 8787
USER 65532:65532
ENTRYPOINT ["/app/mymedia"]
