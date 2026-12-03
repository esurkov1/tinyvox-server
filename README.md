<p align="center">
  <img src="docs/icon.png" width="128" alt="TinyVox Server icon">
</p>

<h1 align="center">TinyVox Server</h1>

<p align="center">
  <b>Offline speech recognition over HTTP.</b><br>
  Send an audio or video file, get its text back.<br>
  Speech is recognized right on your server by <a href="https://github.com/dkaraush/tinyasr">TinyASR</a>: no cloud API, no API key, no per-minute bill.<br>
  A 2 MB Rust binary and the speech model, nothing else.
</p>

<p align="center">
  <img src="docs/request.png" width="760" alt="A curl request with an audio file and the JSON answer with its text">
</p>

> **Want it on your Mac instead?** [**TinyVox for macOS**](https://github.com/esurkov1/TinyVox) is the same engine as an app in the notch: hold a key, speak, and the text lands in whatever field you're typing in. Fully offline.

## Why TinyVox Server

- **Your audio stays with you.** Recognition runs inside the container. Voice messages, calls and interviews never leave your infrastructure.
- **Works without the internet.** The models are baked into the image at build time; at runtime the server makes no network requests at all.
- **Tiny.** One static binary on an empty base image: no OS, no ffmpeg, no Python. Audio is decoded in-process, in Rust. The image with the default model is 44 MB.
- **Runs on a $3 server.** A 30-second voice message takes 3 s on 2 cores, in under 200 MB of memory.
- **Stateless.** No database, no volume, no downloads at startup. Restart it or run several copies: every container is the same.
- **Any common format.** OGG/Opus voice messages (Telegram, WhatsApp), WebM from browsers, M4A from iPhones, MP4 video (its sound), MP3, WAV, FLAC, OGG Vorbis.
- **20 languages.** Put one model in the image or all eleven; each request goes to the model that has its language.

## Quick start

```sh
git clone https://github.com/esurkov1/tinyvox-server.git
cd tinyvox-server
docker build -t tinyvox-server .                 # English, Russian, Ukrainian
docker run -p 8080:8080 -e TINYVOX_LANG=ru tinyvox-server

curl --data-binary @voice.ogg localhost:8080/transcribe
```

Any host that runs a Dockerfile works the same way: Dokploy, Coolify, a plain VPS. Set `TINYVOX_TOKEN` on anything reachable from the internet.

## Languages

| Model | Languages (codes for `lang`) | Download |
|---|---|---|
| `en-ru-uk` | English `en`, Russian `ru`, Ukrainian `uk` | 33 MB |
| `en-es-it-pt` | English, Spanish `es`, Italian `it`, Portuguese `pt` | 32 MB |
| `fr-de` | French `fr`, German `de` | 32 MB |
| `zh` | Chinese: Simplified `zh-Hans`, Traditional `zh-Hant` | 37 MB |
| `ar` | Arabic `ar` and 11 dialects (`ar-EG`, `ar-Levantine`, `ar-Gulf`, ...) | 31 MB |
| `hi-mr-ur` | Hindi `hi`, Marathi `mr`, Urdu `ur` | 32 MB |
| `tr-az` | Turkish `tr`, Azerbaijani `az` | 31 MB |
| `en-fa` | English, Persian `fa` | 30 MB |
| `en-km` | English, Khmer `km` | 30 MB |
| `id-ms` | Indonesian `id`, Malay `ms` | 31 MB |
| `uz` | Uzbek: Latin `uz-Latn`, Cyrillic `uz-Cyrl`, mixed `uz-Latin-Russian`; English | 34 MB |

Word error rates are in the [TinyASR README](https://github.com/dkaraush/tinyasr#models).

**Choose the models when you build the image**, comma-separated:

```sh
docker build --build-arg MODELS=fr-de -t tinyvox-server .                 # French and German
docker build --build-arg MODELS=en-ru-uk,fr-de,zh -t tinyvox-server .     # 9 languages
docker build --build-arg MODELS=en-ru-uk,all -t tinyvox-server .          # all 20 languages
```

**The language of a request** comes from, in order:

1. `?lang=ru` in the request. Case and region don't matter (`ru-RU` works); `zh` or `uz` lets the model pick the variant.
2. `TINYVOX_LANG`, the server's default, just like the macOS app uses your system language.
3. Neither: the first model in `MODELS` picks among its own languages for every sentence. That costs a pass per language (about 3× slower with `en-ru-uk`) and mixes up close languages: Russian often comes out as Ukrainian. Set one of the two above whenever you can.

A language no installed model has is a `422` with the list of installed ones, never a guess.

## API

### `POST /transcribe`

The file is the raw request body, up to 200 MB.

| Parameter | |
|---|---|
| `lang` | Language code, see [above](#languages) |
| `words` | `words=1`: also return every word with its start and end time (seconds), for subtitles or search |

```sh
curl --data-binary @voice.ogg "localhost:8080/transcribe?lang=ru"
curl --data-binary @talk.mp4 -H "Authorization: Bearer $TOKEN" "https://asr.example.com/transcribe?lang=en&words=1"
```

```jsonc
{
  "text": "Сегодня мы проверяем сервер распознавания речи, это длинная фраза для проверки.",
  "lang": "ru",
  "model": "en-ru-uk",
  "duration_s": 4.96,    // length of the audio
  "decode_s": 0.03,      // reading the file
  "recognize_s": 0.58,   // recognition (2-core VPS)
  "rtf": 0.117,          // recognize_s / duration_s
  "words": [{"text": "Сегодня", "start": 0.12, "end": 0.48}, ...]  // only with words=1
}
```

Errors: `400` empty or too large body, `401` wrong or missing token, `422` unreadable file, no sound, or a language that isn't installed.

### `GET /health`

The installed models and languages, and the default language. No token needed; it answers at once even while a long file is being recognized.

```json
{"ok": true, "default_lang": "ru", "langs": ["en", "ru", "uk"], "models": {"en-ru-uk": ["en", "ru", "uk"]}}
```

## Configuration

| Variable | Default | |
|---|---|---|
| `TINYVOX_LANG` | — | Language of requests without `lang` |
| `TINYVOX_TOKEN` | — | If set, `POST` needs `Authorization: Bearer <token>` |
| `TINYVOX_THREADS` | all cores | |
| `PORT` | `8080` | |
| `TINYVOX_MODELS` | `MODELS` of the build | Models to load, in order |

## Performance

Measured on a $3/month VPS: 2 vCPU (Intel Xeon Gold 6148), 4 GB of memory, with other production services running on it. Russian speech, OGG/Opus, `en-ru-uk`.

| Audio | Reading the file | Recognition | Faster than real time |
|---|---|---|---|
| 5-second phrase | 0.03 s | 0.6 s | 8× |
| 30-second voice message | 0.1 s | 2.8 s | 10× |
| 3-minute talk | 0.7 s | 14.4 s | 12× |

| | |
|---|---|
| Image | 44 MB (one model) |
| Startup | 0.8 s |
| Memory | 74 MB idle, 200 MB at most while recognizing, back to ~95 MB after |

The server recognizes one file at a time on all cores; other requests wait in line. Without `lang` or `TINYVOX_LANG`, recognition takes about 3× longer (a pass per language of the model). Each extra model adds about 38 MB to the image and 45 MB of memory.

## License

[GPL-3.0-or-later](LICENSE), like TinyASR, which this is built on. Thanks to:

- [**TinyASR**](https://github.com/dkaraush/tinyasr) by dkaraush: the engine and models (GPL-3.0-or-later), vendored unchanged in `vendor/tinyasr`. The Uzbek model was trained with [kotib.ai](https://kotib.ai/).
- [**YODAS v3**](https://huggingface.co/datasets/espnet/yodas3) by ESPnet (CC BY 3.0): the training data.
- [**Silero VAD**](https://github.com/snakers4/silero-vad) (MIT): voice activity detection.
- [**Symphonia**](https://github.com/pdeljanov/Symphonia) and [**symphonia-opus**](https://github.com/jiztastamablastamarang/symphonia-opus) (MPL-2.0): audio decoding. [tiny_http](https://github.com/tiny-http/tiny-http) and [serde_json](https://github.com/serde-rs/json) (MIT / Apache-2.0).
