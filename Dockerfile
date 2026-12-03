# Build context: the repository root. The image is the static binary and the models, nothing else.
# MODELS: the speech models to put in the image, comma-separated, in order; `all` adds every other one.
# Names and checksums: models.sha256.
ARG MODELS=en-ru-uk

FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY vendor/tinyasr vendor/tinyasr
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM alpine:3 AS models
RUN apk add --no-cache curl
# Pinned TinyASR commit; models.sha256 holds the checksums of its .gz files.
ARG TINYASR=5144cc9dc6251fc6f451d59f3431e1664ab07fc3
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
    for f in $files; do [ -f "$f" ] || { curl -fsSL "$base/$f" -o "$f"; grep "  $f\$" /models.sha256 >> sums; }; done; \
    sha256sum -c sums; rm sums; gunzip *.gz

FROM scratch
COPY --from=models /models /models
COPY --from=build /src/target/release/tinyvox-server /tinyvox-server
ARG MODELS
ENV TINYVOX_MODELS=$MODELS PORT=8080
USER 65534
EXPOSE 8080
ENTRYPOINT ["/tinyvox-server"]
CMD ["serve"]
