<p align="center">
  <img src="docs/icon.png" width="128" alt="TinyVox Server icon">
</p>

<h1 align="center">TinyVox Server</h1>

<p align="center">
  <b>Offline speech recognition over HTTP.</b><br>
  Send an audio or video file, get its text back, with a timestamp for every word.<br>
  Speech is recognized right on your server by <a href="https://github.com/dkaraush/tinyasr">TinyASR</a>: no cloud API, no API key, no per-minute bill.<br>
  20 languages, one Docker image, one 1 MB Rust binary inside.
</p>

<p align="center">
  <img src="docs/request.png" width="760" alt="A curl request with an audio file and the JSON answer with its text">
</p>

> **Want it on your Mac instead?** [**TinyVox for macOS**](https://github.com/esurkov1/TinyVox) is the same engine as an app in the notch: hold a key, speak, and the text lands in whatever field you're typing in. Fully offline.

## Why TinyVox Server

- **Your audio stays with you.** Recognition runs inside the container. Nothing is sent to a third party, so voice messages, calls and interviews never leave your infrastructure.
- **Works without the internet.** The models are baked into the image at build time. At runtime the server makes no network requests at all: it runs fine in a closed network.
- **Stateless.** No database, no volume, no downloads at startup. Restart it, scale it to several copies, move it to another host: every container is the same.
- **Any format.** ffmpeg reads the file: OGG/Opus voice messages, MP3, WAV, M4A, FLAC, even MP4 and other video (only the sound is used).
- **Fast and small.** About 35× faster than real time on an Apple M2 Max; one model loads in under a second and needs about 75 MB of memory.
- **Words with timestamps.** Every word comes with its start and end time, ready for subtitles or search.
- **Pick your languages.** Put one model in the image or all eleven. Each request says which language it wants, and the server routes it to the right model.

## Quick start

```sh
git clone https://github.com/esurkov1/tinyvox-server.git
cd tinyvox-server
docker build -t tinyvox-server .                     # English, Russian, Ukrainian
docker run -p 8080:8080 tinyvox-server

curl --data-binary @voice.ogg "localhost:8080/transcribe?lang=ru"
```

The first build takes a few minutes: it compiles the server and downloads the chosen models (about 33 MB each) from a pinned TinyASR commit, checking each against its SHA-256 in [`models.sha256`](models.sha256).

## Languages and models

The server recognizes in the languages of the models you put in the image. There are 11 models; each knows one to four languages.

| Model | Languages (codes for `?lang=`) | Download |
|---|---|---|
| `en-ru-uk` | English `en`, Russian `ru`, Ukrainian `uk` | 33 MB |
| `en-es-it-pt` | English `en`, Spanish `es`, Italian `it`, Portuguese `pt` | 32 MB |
| `fr-de` | French `fr`, German `de` | 32 MB |
| `zh` | Chinese: Simplified `zh-Hans`, Traditional `zh-Hant` | 37 MB |
| `ar` | Arabic `ar` + 11 dialects: `ar-EG`, `ar-Levantine`, `ar-Gulf`, `ar-IQ`, `ar-MA`, `ar-DZ`, `ar-TN`, `ar-LY`, `ar-SD`, `ar-YE`, `ar-MR` | 31 MB |
| `hi-mr-ur` | Hindi `hi`, Marathi `mr`, Urdu `ur` | 32 MB |
| `tr-az` | Turkish `tr`, Azerbaijani `az` | 31 MB |
| `en-fa` | English `en`, Persian `fa` | 30 MB |
| `en-km` | English `en`, Khmer `km` | 30 MB |
| `id-ms` | Indonesian `id`, Malay `ms` | 31 MB |
| `uz` | Uzbek: Latin `uz-Latn`, Cyrillic `uz-Cyrl`, mixed `uz-Latin-Russian`; English `en` | 34 MB |

Word error rates for each language are in the [TinyASR README](https://github.com/dkaraush/tinyasr#models).

### Choosing the models

Pass `MODELS` when you build the image: model names, comma-separated, in order of preference.

```sh
docker build -t tinyvox-server .                                          # en-ru-uk (the default)
docker build --build-arg MODELS=fr-de -t tinyvox-server .                 # French and German only
docker build --build-arg MODELS=en-ru-uk,fr-de,zh -t tinyvox-server .     # three models, 9 languages
docker build --build-arg MODELS=en-ru-uk,all -t tinyvox-server .          # all 11 models, 20 languages
```

`all` adds every model not listed before it. An unknown name stops the build with the list of known ones. To add or remove a language later, rebuild the image with another `MODELS`.

`GET /health` shows what the image holds:

```json
{"ok": true, "default": "en-ru-uk", "langs": ["en", "ru", "uk", "fr", "de"],
 "models": {"en-ru-uk": ["en", "ru", "uk"], "fr-de": ["fr", "de"]}}
```

### How the language is chosen

| Request | What the server does |
|---|---|
| `?lang=ru` | Recognizes in Russian with the model that has it. The fastest and most accurate option. |
| `?lang=ru-RU`, `?lang=RU` | The same: case and region don't matter. |
| `?lang=zh`, `?lang=uz` | All variants of that language in its model; the model picks the right one for each sentence (Simplified or Traditional Chinese, Latin or Cyrillic Uzbek). |
| `?lang=en` | English is in several models; the first one in `MODELS` that has it is used. |
| no `lang` | **Automatic choice** within the first model in `MODELS`: for every sentence it tries each of the model's languages and keeps the one it is most sure of, so sentences in different languages each come out in their own. Each extra language costs another pass: about 2.7× slower with `en-ru-uk`. |
| `?lang=ja` (not installed) | `422` with the list of installed languages. Never a guess in the wrong language. |

So with several models, put the one you need most often first: requests without `lang` go to it.

Automatic choice has two limits, so pass `lang` whenever your callers know it (a user's settings, a chat's locale):

- **Close languages get mixed up.** In a test, a 90-second Russian recording sent without `lang` came back with about half of its sentences in Ukrainian («Сьогодні ми провіряємо…»). With `?lang=ru` every sentence was right.
- **It works within one model, not across models.** A French recording sent without `lang` to an image whose first model is `en-ru-uk` comes out as garbled English or Russian.

## API

### `POST /transcribe`

The file is the raw request body (not a form). Optional `?lang=`, see [above](#how-the-language-is-chosen). Up to 200 MB.

```sh
curl --data-binary @interview.mp3 "localhost:8080/transcribe?lang=en"
curl --data-binary @voice.ogg -H "Authorization: Bearer $TOKEN" "https://asr.example.com/transcribe?lang=ru"
```

```jsonc
{
  "text": "Сегодня мы проверяем сервер распознавания речи.",
  "lang": "ru",
  "model": "en-ru-uk",
  "duration_s": 2.92,
  "decode_s": 0.034,
  "recognize_s": 0.121,
  "rtf": 0.041,
  "words": [
    {"text": "Сегодня", "start": 0.12, "end": 0.2},
    {"text": "мы", "start": 0.48, "end": 0.64},
    // ... every word
  ]
}
```

| Field | Meaning |
|---|---|
| `text` | The whole text, with punctuation and capitals |
| `lang` | Language it was recognized in (with several to choose from: the one of the last sentence) |
| `model` | Model that did it |
| `duration_s` | Length of the audio, seconds |
| `decode_s`, `recognize_s` | Time spent reading the file (ffmpeg) and recognizing it |
| `rtf` | `recognize_s / duration_s`: 0.03 means 30× faster than real time |
| `words` | Every word with its start and end, seconds from the beginning of the file |

| Status | When |
|---|---|
| `400` | Empty body or larger than 200 MB |
| `401` | `TINYVOX_TOKEN` is set and the request has no `Authorization: Bearer <token>` with it |
| `422` | ffmpeg can't read the file, it has no sound, or no installed model has the language |

### `GET /health`

The installed models and languages (above). Needs no token and answers right away, even while a long file is being recognized, so it's safe for health checks.

## Configuration

| Variable | Default | |
|---|---|---|
| `PORT` | `8080` | |
| `TINYVOX_TOKEN` | — | If set, `POST /transcribe` needs `Authorization: Bearer <token>`. **Set it on any server reachable from the internet.** |
| `TINYVOX_THREADS` | all cores | Threads for one recognition |
| `TINYVOX_MODELS` | from `MODELS` at build time | Models to load, in order (`all` works too) |
| `TINYVOX_MODEL_DIR` | `/models` | Where the `.tzf` models and `silero_vad.onnx` are |

## Deploy

Any host that builds or runs a Dockerfile works: Dokploy, Coolify, Fly.io, Railway, a VPS with `docker run`. Point it at this repository, set the build argument `MODELS` if you need more than English, Russian and Ukrainian, set `TINYVOX_TOKEN`, and route HTTPS to port 8080. Use `GET /health` as the health check.

```yaml
# docker-compose.yml
services:
  asr:
    build:
      context: https://github.com/esurkov1/tinyvox-server.git
      args:
        MODELS: en-ru-uk,fr-de
    environment:
      TINYVOX_TOKEN: change-me
    ports: ["8080:8080"]
    restart: unless-stopped
```

## Performance and resources

Measured on an Apple M2 Max (12 cores):

| | One model (`en-ru-uk`) | All 11 models |
|---|---|---|
| Image size | 777 MB | 1.5 GB |
| Memory (RSS after requests) | 75 MB | 560 MB |
| Startup (loading models) | 0.7 s | 1.5 s |

| Audio | Recognition time |
|---|---|
| 3-second phrase | 0.1–0.3 s |
| 1.5 minutes, `?lang=ru` | 2.3 s (38× faster than real time) |
| Same, no `lang` (`en-ru-uk`: 3 languages) | 6.3 s |
| 3.5 minutes, `?lang=tr` | 5.9 s (35× faster than real time) |

Most of the image is ffmpeg and its libraries; each model adds about 38 MB unpacked. The server recognizes one file at a time, on all cores; other requests wait in line. To serve more in parallel, run several containers behind a load balancer: they share nothing.

## Without Docker

You need Rust 1.88+ and ffmpeg on the `PATH`.

```sh
cargo build --release
mkdir models && cd models
base=https://raw.githubusercontent.com/dkaraush/tinyasr/bcf0eb100590d737f07952736d9391fa18d88c49/models
curl -fLO $base/silero_vad.onnx.gz -fLO $base/en-ru-uk.tzf.gz
shasum -a 256 -c --ignore-missing ../models.sha256 && gunzip *.gz && cd ..

TINYVOX_MODEL_DIR=models ./target/release/tinyvox-server serve
TINYVOX_MODEL_DIR=models ./target/release/tinyvox-server transcribe voice.ogg ru   # one file, JSON to stdout
```

The server never downloads models itself. If a model listed in `TINYVOX_MODELS` (or `silero_vad.onnx`) is missing, it stops right away and names the missing file.

## How it works

```
POST body ─▶ temp file ─▶ ffmpeg: mono 16 kHz ─▶ Silero VAD: speech pieces ─▶ TinyASR, full context, beam 4 ─▶ JSON
```

The file goes through a temporary file rather than a pipe, so MP4 from phones, which keeps its index at the end, can be read. Silero VAD and an end-of-turn head cut the speech into sentences; TinyASR decodes each with full context and beam search (width 4). The temporary file is deleted right after decoding.

| File | What it does |
|---|---|
| `src/main.rs` | HTTP server, model loading and routing by language, ffmpeg decoding |
| `Dockerfile` | Build, model download with checksums, runtime image with ffmpeg |
| `models.sha256` | SHA-256 of every model at the pinned TinyASR commit |
| `scripts/art.swift` | Draws the images of this README (`swift scripts/art.swift`, macOS) |
| `vendor/tinyasr` | TinyASR source at commit [`bcf0eb1`](https://github.com/dkaraush/tinyasr/tree/bcf0eb100590d737f07952736d9391fa18d88c49), unchanged, without models |

## Limitations

- **One file at a time.** A long recording holds the line; scale out with more containers.
- **No streaming.** The whole file is uploaded first, the answer comes when it's all recognized.
- **Automatic choice within one model only**; see [How the language is chosen](#how-the-language-is-chosen).
- **The body is the file.** `multipart/form-data` uploads aren't parsed; send the bytes as they are (`curl --data-binary @file`).

## License

TinyVox Server is free software under the [GNU General Public License v3.0 or later](LICENSE), because it is built on TinyASR, which uses the same license.

It stands on the work of others:

- [**TinyASR**](https://github.com/dkaraush/tinyasr) by dkaraush: the recognition engine and models, GPL-3.0-or-later. The Uzbek model was trained with [kotib.ai](https://kotib.ai/).
- [**YODAS v3**](https://huggingface.co/datasets/espnet/yodas3) by ESPnet, CC BY 3.0: the data the models were trained on. Per-source attribution is in the dataset card.
- [**Silero VAD**](https://github.com/snakers4/silero-vad), MIT: voice activity detection.
- [**FFmpeg**](https://ffmpeg.org), LGPL-2.1-or-later / GPL-2.0-or-later: reads the audio. It is installed from Debian packages in the image, not bundled in this repository.
- Rust crates, under MIT or Apache-2.0: [tiny_http](https://github.com/tiny-http/tiny-http) (HTTP server) and [serde_json](https://github.com/serde-rs/json).

Also by the same author: [**TinyVox for macOS**](https://github.com/esurkov1/TinyVox), offline dictation that lives in the notch.
