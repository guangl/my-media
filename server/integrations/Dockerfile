FROM rust:slim-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends cmake build-essential
COPY Cargo.toml Cargo.lock build.rs ./
COPY src/ src/
RUN cargo build --locked --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/mymedia-integrations /usr/local/bin/
ENV MYMEDIA_BIND=0.0.0.0:8794
EXPOSE 8794
USER 1000:1000
ENTRYPOINT ["/usr/local/bin/mymedia-integrations"]
