FROM rust:slim-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake && rm -rf /var/lib/apt/lists/*
COPY --from=organizer /Cargo.toml /organizer/Cargo.toml
COPY --from=organizer /core/ /organizer/core/
COPY --from=organizer /src/main.rs /organizer/src/main.rs
COPY Cargo.toml Cargo.lock build.rs ./
COPY --from=discovery /Cargo.toml /build.rs /subscriptions/
COPY --from=discovery /core/ /subscriptions/core/
COPY --from=discovery /src/ /subscriptions/src/
COPY src/ src/
RUN cargo build --locked --release --bin mymedia-subscriptions

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl ffmpeg tesseract-ocr tesseract-ocr-chi-sim && rm -rf /var/lib/apt/lists/*
COPY LICENSE NOTICE THIRD_PARTY.md /usr/share/doc/mymedia-subscriptions/
COPY --from=build /src/target/release/mymedia-subscriptions /usr/local/bin/
LABEL org.opencontainers.image.source="https://github.com/guangl/mymedia-subscriptions" \
      org.opencontainers.image.licenses="Apache-2.0"
ENV MYMEDIA_BIND=0.0.0.0:8879 STATE=/data/state.json
RUN install -d -o 1000 -g 1000 -m 0700 /data
COPY --chmod=755 healthcheck.sh /usr/local/bin/subscriptions-healthcheck
HEALTHCHECK --interval=45s --timeout=10s --start-period=20s CMD ["subscriptions-healthcheck"]
EXPOSE 8879
USER 1000:1000
ENTRYPOINT ["/usr/local/bin/mymedia-subscriptions"]
