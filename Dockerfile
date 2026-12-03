# Build context: the repository root.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY vendor/tinyasr vendor/tinyasr
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM debian:bookworm-slim AS models
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
# Pinned TinyASR commit, checksums of the .gz files
ARG TINYASR=bcf0eb100590d737f07952736d9391fa18d88c49
RUN set -e; mkdir /models; cd /models; base=https://raw.githubusercontent.com/dkaraush/tinyasr/$TINYASR/models; \
    curl -fsSL "$base/en-ru-uk.tzf.gz" -o en-ru-uk.tzf.gz; \
    curl -fsSL "$base/silero_vad.onnx.gz" -o silero_vad.onnx.gz; \
    printf '%s\n' \
      "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53  en-ru-uk.tzf.gz" \
      "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13  silero_vad.onnx.gz" | sha256sum -c -; \
    gunzip *.gz

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
COPY --from=models /models /models
COPY --from=build /src/target/release/tinyvox-server /usr/local/bin/tinyvox-server
ENV PORT=8080
EXPOSE 8080
CMD ["tinyvox-server", "serve"]
