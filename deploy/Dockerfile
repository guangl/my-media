FROM debian:bookworm-slim AS speech
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates cmake g++ make curl patch
RUN curl -fsSL --retry 3 https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/refs/tags/v1.8.3 -o /tmp/whisper.tar.gz
# Enable only for a known x86-64-v3 playback server. Release images stay portable.
ARG MYMEDIA_WHISPER_AVX2=OFF
COPY deploy/whisper-reuse.patch /tmp/whisper-reuse.patch
COPY deploy/whisper/ /tmp/whisper/
RUN echo '870ba21409cdf66697dc4db15ebdb13bc67037d76c7cc63756c81471d8f1731a  /tmp/whisper.tar.gz' | sha256sum -c - \
    && { test "$MYMEDIA_WHISPER_AVX2" = OFF || test "$MYMEDIA_WHISPER_AVX2-$(dpkg --print-architecture)" = ON-amd64; } \
    && mkdir /src && tar xf /tmp/whisper.tar.gz -C /src --strip-components=1 \
    && patch -d /src -p1 --fuzz=0 < /tmp/whisper-reuse.patch
RUN if [ "$MYMEDIA_WHISPER_AVX2" = ON ]; then \
        patch -d /src -p1 --fuzz=0 < /tmp/whisper/avx2.patch \
        && cp /tmp/whisper/*.h /src/ggml/src/ggml-cpu/; \
    else \
        patch --dry-run -d /src -p1 --fuzz=0 < /tmp/whisper/avx2.patch; \
    fi
RUN cmake -S /src -B /build -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF \
       -DGGML_AVX="$MYMEDIA_WHISPER_AVX2" -DGGML_AVX2="$MYMEDIA_WHISPER_AVX2" \
       -DGGML_FMA="$MYMEDIA_WHISPER_AVX2" -DGGML_F16C="$MYMEDIA_WHISPER_AVX2" -DGGML_BMI2="$MYMEDIA_WHISPER_AVX2" \
       -DGGML_OPENMP=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF \
    && cmake --build /build -j3 --target whisper-cli
COPY tests/whisper.cpp /tmp/whisper.cpp
RUN if [ "$MYMEDIA_WHISPER_AVX2" = ON ]; then \
        g++ -std=c++17 -O2 -I/src/ggml/include /tmp/whisper.cpp -L/build/ggml/src \
            -lggml -lggml-cpu -lggml-base -pthread -ldl -o /tmp/check-whisper \
        && /tmp/check-whisper; \
    fi
# Use the pinned upstream test model. A seek must still encode its own window.
RUN set -eu; for offset in 0 1000; do \
        expected=1; if [ "$offset" = 1000 ]; then expected=2; fi; \
        /build/bin/whisper-cli -m /src/models/for-tests-ggml-tiny.bin -f /src/samples/jfk.wav \
            -t 2 -l auto -ot "$offset" >/tmp/check.log 2>&1; \
        grep -q 'auto-detected language' /tmp/check.log; \
        grep -Eq "encode time = .*/ +$expected runs" /tmp/check.log; \
    done

FROM debian:bookworm-slim AS optical
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl meson ninja-build build-essential python3 pkg-config libdvdnav-dev libdvdread-dev libbluray-dev libpng-dev
RUN curl -fsSL --retry 3 https://download.videolan.org/pub/videolan/libdvdcss/1.6.0/libdvdcss-1.6.0.tar.xz -o /tmp/css.tar.xz \
    && echo '7ea556c846b7bfc32d47b41cae56d1863a6b6d5f706bb162778d6f298490977c  /tmp/css.tar.xz' | sha256sum -c - \
    && mkdir /css && tar -xf /tmp/css.tar.xz -C /css --strip-components=1 \
    && meson setup /css-build /css --libdir=lib && meson install -C /css-build
COPY server/disc /src/disc
RUN sh /src/disc/build.sh /usr/local/bin/mymedia-disc

# FFmpeg 5.1 evaluates stream-copy bitstream filters against the wrong
# time base after remuxing Matroska packets into MPEG-TS.
FROM debian:trixie-slim AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates btrfs-progs libvips-tools ffmpeg libdvdnav4 libdvdread8t64 libbluray2 libbluray-bdj libaacs0 libbdplus0 libpng16-16t64 openjdk-21-jre-headless fonts-noto-cjk tesseract-ocr tesseract-ocr-chi-sim tesseract-ocr-chi-tra && rm -rf /var/lib/apt/lists/* \
    && install -d -m 0700 -o 65532 -g 65532 /var/lib/mymedia

FROM oven/bun:1.4.5 AS bun
FROM node:24-bookworm-slim AS ui
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun
WORKDIR /src/web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

# CI overrides this stage with the tested dist directory via --build-context.
FROM scratch AS web-assets
COPY --from=ui /src/web/dist/ /

FROM rust:slim-bookworm AS backend
WORKDIR /src/server
# Cache third-party release dependencies independently of source and revision.
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/app/Cargo.toml app/
COPY server/crates/ crates/
COPY server/subtitles/ subtitles/
COPY server/inspector/ inspector/
COPY server/acquisition/Cargo.toml server/acquisition/build.rs acquisition/
COPY server/acquisition/src/ acquisition/src/
COPY server/subscriptions/Cargo.toml server/subscriptions/build.rs subscriptions/
COPY server/subscriptions/core/ subscriptions/core/
COPY server/subscriptions/src/ subscriptions/src/
COPY server/translation/core/ translation/core/
COPY server/organizer/ organizer/
COPY server/metadata/Cargo.toml metadata/
COPY server/metadata/core/ metadata/core/
COPY server/metadata/providers/ metadata/providers/
COPY server/metadata/src/ metadata/src/
# The empty cache stubs have no imports. COPY below restores the real manifest
# and its normal dependency checks before compiling the server.
RUN mkdir -p app/src \
    && echo 'fn main() {}' > app/src/main.rs \
    && echo 'fn main() {}' > app/build.rs \
    && printf '\n[lints.cargo]\nunused_dependencies = "allow"\n' >> app/Cargo.toml \
    && cargo build --locked --release -p mymedia \
    && cargo clean --release -p mymedia \
    && rm app/src/main.rs app/build.rs app/Cargo.toml
COPY contracts/ /src/contracts/
COPY server/app/ app/
COPY server/migrations/ migrations/
ARG MYMEDIA_REVISION
RUN cargo build --locked --release -p mymedia

FROM runtime
COPY LICENSE NOTICE THIRD_PARTY.md /usr/share/doc/mymedia/
ARG MYMEDIA_REVISION
ARG MYMEDIA_VERSION
LABEL org.opencontainers.image.revision="$MYMEDIA_REVISION" org.opencontainers.image.version="$MYMEDIA_VERSION"
COPY --from=optical /usr/local/lib/libdvdcss.so* /usr/local/lib/
RUN ldconfig
COPY --from=optical /usr/local/bin/mymedia-disc /usr/local/bin/mymedia-disc
ENV MYMEDIA_DISC_HELPER=/usr/local/bin/mymedia-disc
COPY --from=speech /build/bin/whisper-cli /usr/local/bin/whisper-cli
COPY --from=speech /src/LICENSE /usr/share/doc/mymedia/whisper.cpp-LICENSE
COPY --from=backend /src/server/target/release/mymedia ./mymedia
COPY --from=web-assets / ./web/dist
ENV MYMEDIA_BIND=0.0.0.0:8787 MYMEDIA_DATA_DIR=/var/lib/mymedia
EXPOSE 8787
USER 65532:65532
ENTRYPOINT ["/app/mymedia"]
