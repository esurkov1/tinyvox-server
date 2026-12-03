# tinyvox-server

Offline speech recognition over HTTP: send an audio or video file, get its text back. Runs [TinyASR](https://github.com/dkaraush/tinyasr) (vendored in `vendor/tinyasr`, unchanged, commit `bcf0eb1`) with the `en-ru-uk` model baked into the image; ffmpeg reads any format (OGG/Opus, MP3, WAV, M4A, MP4, ...).

## API

- `GET /health` → `{"ok": true, "langs": [...]}`
- `POST /transcribe?lang=ru` with the file as the request body → `{"text", "lang", "duration_s", "decode_s", "recognize_s", "rtf", "words": [{"text", "start", "end"}]}`. 422 if the file can't be read or has no audio. Without `lang` the model picks among its languages (2–3× slower).

## Environment

| Variable | Default | |
|---|---|---|
| `PORT` | `8080` | |
| `TINYVOX_TOKEN` | — | if set, `POST` needs `Authorization: Bearer <token>` |
| `TINYVOX_THREADS` | all cores | |
| `TINYVOX_MODEL` / `TINYVOX_VAD` | `/models/en-ru-uk.tzf` / `/models/silero_vad.onnx` | |

## Run

```sh
docker build -t tinyvox-server .
docker run -p 8080:8080 tinyvox-server
curl --data-binary @voice.ogg "localhost:8080/transcribe?lang=ru"
```

One file without the server: `tinyvox-server transcribe voice.ogg ru`.

Deployed by Dokploy on way2ride: every push to `main` rebuilds the image from this repository.

License: GPL-3.0-or-later (as TinyASR).
