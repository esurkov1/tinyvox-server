//! TinyVox on a server: an audio file (any format ffmpeg reads: OGG/Opus, MP3, WAV, M4A, ...) in, its text out.
//!
//! `tinyvox-server serve`            HTTP on $PORT (8080): POST /transcribe (body: the file; ?lang=ru), GET /health
//! `tinyvox-server transcribe <file> [lang]`   one file, JSON to stdout
//!
//! Env: TINYVOX_MODELS (model names in order, comma- or space-separated; `all`: every other .tzf in the directory;
//! the first answers requests without a language), TINYVOX_MODEL_DIR (the .tzf files and silero_vad.onnx),
//! TINYVOX_THREADS, TINYVOX_TOKEN (if set, POST needs `Authorization: Bearer <token>`).

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::{Value, json};
use tinyasr::{Files, Models, Transcription, Word};

const BEAM: usize = 4;
const MAX_BODY: usize = 200 << 20;

fn env(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

/// A loaded recognizer and the language codes it names.
struct Model {
    name: String,
    asr: Models,
    langs: Vec<String>,
}

/// The models of TINYVOX_MODELS from TINYVOX_MODEL_DIR, in that order. A missing file stops the server: it never
/// downloads models (the Docker image has them inside).
fn load() -> Vec<Model> {
    let t = Instant::now();
    let dir = env("TINYVOX_MODEL_DIR", "/models");
    let dir = Path::new(&dir);
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let vad = read(&dir.join("silero_vad.onnx"));
    let mut names: Vec<String> = Vec::new();
    for n in env("TINYVOX_MODELS", "en-ru-uk").split([',', ' ']).filter(|n| !n.is_empty()) {
        if n == "all" {
            let mut found: Vec<String> = std::fs::read_dir(dir)
                .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
                .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".tzf").map(str::to_string))
                .collect();
            found.sort();
            names.extend(found);
        } else {
            names.push(n.to_string());
        }
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    assert!(!names.is_empty(), "TINYVOX_MODELS names no model");
    let threads = env("TINYVOX_THREADS", "0").parse().ok().filter(|&n| n > 0).unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    });
    let models: Vec<Model> = names
        .into_iter()
        .map(|name| {
            let path = dir.join(format!("{name}.tzf"));
            let mut asr = Models::load(Files { asr: &read(&path), vad: &vad })
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            asr.set_threads(threads);
            let langs = asr.langs().into_iter().map(str::to_string).collect();
            Model { name, asr, langs }
        })
        .collect();
    for m in &models {
        eprintln!("tinyvox-server: {} ({})", m.name, m.langs.join(","));
    }
    eprintln!("tinyvox-server: {} model(s) on {threads} threads, loaded in {:?}", models.len(), t.elapsed());
    models
}

/// Any audio or video -> mono 16 kHz f32 through ffmpeg. The input goes through a temporary file, not a pipe: MP4 from
/// phones keeps its index (`moov`) at the end, which ffmpeg cannot reach on a non-seekable input.
fn decode(input: &[u8]) -> Result<Vec<f32>, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("tinyvox-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&path, input).map_err(|e| format!("{}: {e}", path.display()))?;
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .output();
    let _ = std::fs::remove_file(&path);
    let out = out.map_err(|e| format!("ffmpeg: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!("ffmpeg could not decode the audio: {}", err.trim()));
    }
    if out.stdout.is_empty() {
        return Err(format!("no audio in the file{}", if err.trim().is_empty() { String::new() } else { format!(": {}", err.trim()) }));
    }
    Ok(out.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

/// The model and its languages to recognize in. No language: the first model, which picks among all of its own.
/// A code the model names exactly ("uz_cyrillic", "zh-hant", any case): that one. A base language ("uz", "zh", "ar",
/// "ru-RU"): every variant of it in the first model that has one, and the recognizer picks among them.
fn route<'a>(models: &'a [Model], want: Option<&str>) -> Result<(&'a Model, Vec<&'a str>), String> {
    let Some(want) = want.filter(|w| !w.is_empty()) else {
        return Ok((&models[0], models[0].langs.iter().map(String::as_str).collect()));
    };
    let norm = |c: &str| c.to_ascii_lowercase().replace('-', "_");
    let base = |c: &str| norm(c).split('_').next().unwrap_or_default().to_string();
    let (want_n, want_b) = (norm(want), base(want));
    let exact = |l: &str| norm(l) == want_n;
    let variant = |l: &str| base(l) == want_b;
    for pick in [&exact as &dyn Fn(&str) -> bool, &variant] {
        for m in models {
            let langs: Vec<&str> = m.langs.iter().map(String::as_str).filter(|l| pick(l)).collect();
            if !langs.is_empty() {
                return Ok((m, langs));
            }
        }
    }
    Err(format!("no installed model has the language {want:?}; installed: {}", all_langs(models).join(", ")))
}

fn all_langs(models: &[Model]) -> Vec<&str> {
    let mut all: Vec<&str> = Vec::new();
    for l in models.iter().flat_map(|m| &m.langs) {
        if !all.contains(&l.as_str()) {
            all.push(l);
        }
    }
    all
}

fn transcribe(model: &Model, codes: &[&str], audio: &[f32]) -> Value {
    let t = Instant::now();
    let mut tr = Transcription::new(&model.asr, audio, codes, BEAM);
    let duration = tr.duration();
    let mut words: Vec<Word> = Vec::new();
    for piece in tr.by_ref() {
        words.extend(piece);
    }
    let took = t.elapsed().as_secs_f64();
    let mut text = String::new();
    for w in &words {
        if !text.is_empty() && !w.join {
            text.push(' ');
        }
        text.push_str(&w.text);
    }
    json!({
        "text": text,
        "lang": tr.lang(),
        "model": model.name,
        "duration_s": duration,
        "recognize_s": took,
        "rtf": took / duration.max(1e-3) as f64,
        "words": words.iter().map(|w| json!({"text": w.text, "start": w.start, "end": w.end})).collect::<Vec<_>>(),
    })
}

/// Route, decode, recognize (holding `busy`: one recognition at a time, it already uses every core).
fn run(models: &[Model], busy: &Mutex<()>, input: &[u8], lang: Option<&str>) -> Result<Value, String> {
    let (model, codes) = route(models, lang)?;
    let t = Instant::now();
    let audio = decode(input)?;
    let decoded = t.elapsed().as_secs_f64();
    let _busy = busy.lock().unwrap();
    let mut v = transcribe(model, &codes, &audio);
    v["decode_s"] = json!(decoded);
    Ok(v)
}

fn serve(models: Vec<Model>) {
    let port = env("PORT", "8080");
    let token = std::env::var("TINYVOX_TOKEN").ok().filter(|t| !t.is_empty());
    let health = json!({
        "ok": true,
        "langs": all_langs(&models),
        "models": models.iter().map(|m| (m.name.clone(), json!(m.langs))).collect::<serde_json::Map<_, _>>(),
        "default": models[0].name,
    });
    let server = tiny_http::Server::http(format!("0.0.0.0:{port}")).unwrap_or_else(|e| panic!("port {port}: {e}"));
    eprintln!("tinyvox-server: listening on :{port}{}", if token.is_some() { " (token required)" } else { "" });
    let busy = Mutex::new(());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for mut req in server.incoming_requests() {
                    let (code, body) = handle(&models, &busy, &health, token.as_deref(), &mut req);
                    let resp = tiny_http::Response::from_string(body.to_string()).with_status_code(code).with_header(
                        "Content-Type: application/json; charset=utf-8".parse::<tiny_http::Header>().unwrap(),
                    );
                    let _ = req.respond(resp);
                }
            });
        }
    });
}

fn handle(
    models: &[Model],
    busy: &Mutex<()>,
    health: &Value,
    token: Option<&str>,
    req: &mut tiny_http::Request,
) -> (u16, Value) {
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    match (req.method(), path) {
        (tiny_http::Method::Get, "/health") => (200, health.clone()),
        (tiny_http::Method::Post, "/transcribe") => {
            if let Some(t) = token {
                let ok = req.headers().iter().any(|h| {
                    h.field.equiv("Authorization") && h.value.as_str().strip_prefix("Bearer ") == Some(t)
                });
                if !ok {
                    return (401, json!({"error": "unauthorized"}));
                }
            }
            let lang = query.split('&').find_map(|kv| kv.strip_prefix("lang="));
            let mut body = Vec::new();
            if let Err(e) = req.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut body) {
                return (400, json!({"error": e.to_string()}));
            }
            if body.is_empty() || body.len() > MAX_BODY {
                return (400, json!({"error": "send the audio file as the request body (up to 200 MB)"}));
            }
            match run(models, busy, &body, lang) {
                Ok(v) => {
                    eprintln!("tinyvox-server: {:.1} s of audio in {:.2} s ({})", v["duration_s"], v["recognize_s"], v["lang"]);
                    (200, v)
                }
                Err(e) => (422, json!({"error": e})),
            }
        }
        _ => (404, json!({"error": "GET /health or POST /transcribe"})),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["serve"] => serve(load()),
        ["transcribe", file, rest @ ..] => {
            let models = load();
            let input = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
            match run(&models, &Mutex::new(()), &input, rest.first().copied()) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("usage: tinyvox-server [serve] | transcribe <file> [lang]");
            std::process::exit(2);
        }
    }
}
