# Build context: the repository root.
# MODELS: the speech models to put in the image, comma-separated, in order; `all` adds every other one.
# The first model answers requests without ?lang=. Names and checksums: models.sha256.
ARG MODELS=en-ru-uk

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY vendor/tinyasr vendor/tinyasr
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM debian:bookworm-slim AS models
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
# Pinned TinyASR commit; models.sha256 holds the checksums of its .gz files.
ARG TINYASR=bcf0eb100590d737f07952736d9391fa18d88c49
ARG MODELS
COPY models.sha256 /models.sha256
RUN set -e; mkdir /models; cd /models; base=https://raw.githubusercontent.com/dkaraush/tinyasr/$TINYASR/models; \
    known=$(sed -n 's/.*  \(.*\)\.tzf\.gz$/\1/p' /models.sha256); \
    want=""; for m in $(echo "$MODELS" | tr ',' ' '); do \
      if [ "$m" = all ]; then want="$want $known"; \
      elif echo "$known" | grep -qx "$m"; then want="$want $m"; \
      else echo "unknown model '$m'; known: all" $known >&2; exit 1; fi; \
    done; \
    files="silero_vad.onnx.gz"; for m in $want; do files="$files $m.tzf.gz"; done; \
    for f in $files; do curl -fsSL "$base/$f" -o "$f"; grep "  $f\$" /models.sha256 >> sums; done; \
    sha256sum -c sums; rm sums; gunzip *.gz

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
COPY --from=models /models /models
COPY --from=build /src/target/release/tinyvox-server /usr/local/bin/tinyvox-server
ARG MODELS
ENV TINYVOX_MODELS=$MODELS PORT=8080
EXPOSE 8080
CMD ["tinyvox-server", "serve"]
