//! TinyVox on a server: an audio file (any format ffmpeg reads: OGG/Opus, MP3, WAV, M4A, ...) in, its text out.
//!
//! `tinyvox-server serve`            HTTP on $PORT (8080): POST /transcribe (body: the file; ?lang=ru), GET /health
//! `tinyvox-server transcribe <file> [lang]`   one file, JSON to stdout
//!
//! Env: TINYVOX_MODEL (.tzf), TINYVOX_VAD (silero_vad.onnx), TINYVOX_THREADS, TINYVOX_TOKEN (if set, POST needs
//! `Authorization: Bearer <token>`).

use std::io::Read;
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

fn load() -> Models {
    let t = Instant::now();
    let model = env("TINYVOX_MODEL", "/models/en-ru-uk.tzf");
    let vad = env("TINYVOX_VAD", "/models/silero_vad.onnx");
    let read = |p: &str| std::fs::read(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let (asr, vad) = (read(&model), read(&vad));
    let mut m = Models::load(Files { asr: &asr, vad: &vad }).unwrap_or_else(|e| panic!("{model}: {e}"));
    let threads = env("TINYVOX_THREADS", "0").parse().ok().filter(|&n| n > 0).unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    });
    m.set_threads(threads);
    eprintln!("tinyvox-server: {model} ({}) on {threads} threads, loaded in {:?}", m.langs().join(","), t.elapsed());
    m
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
    Ok(out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

/// Langs to recognize in: the requested one if the model has it, else all of the model's (it picks per piece).
fn langs(m: &Models, want: Option<&str>) -> Vec<String> {
    let base = |c: &str| c.split(['-', '_']).next().unwrap_or(c).to_ascii_lowercase();
    let all = m.langs();
    match want.and_then(|w| all.iter().find(|l| base(l) == base(w))) {
        Some(l) => vec![l.to_string()],
        None => all.iter().map(|l| l.to_string()).collect(),
    }
}

fn transcribe(m: &Models, input: &[u8], lang: Option<&str>) -> Result<Value, String> {
    let t = Instant::now();
    let audio = decode(input)?;
    let decoded = t.elapsed().as_secs_f64();
    let langs = langs(m, lang);
    let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
    let t = Instant::now();
    let mut tr = Transcription::new(m, &audio, &codes, BEAM);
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
    Ok(json!({
        "text": text,
        "lang": tr.lang(),
        "duration_s": duration,
        "decode_s": decoded,
        "recognize_s": took,
        "rtf": took / duration.max(1e-3) as f64,
        "words": words.iter().map(|w| json!({"text": w.text, "start": w.start, "end": w.end})).collect::<Vec<_>>(),
    }))
}

fn serve(m: Models) {
    let port = env("PORT", "8080");
    let token = std::env::var("TINYVOX_TOKEN").ok().filter(|t| !t.is_empty());
    let server = tiny_http::Server::http(format!("0.0.0.0:{port}")).unwrap_or_else(|e| panic!("port {port}: {e}"));
    eprintln!("tinyvox-server: listening on :{port}{}", if token.is_some() { " (token required)" } else { "" });
    let m = Mutex::new(m); // one recognition at a time: it already uses every core
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for mut req in server.incoming_requests() {
                    let (code, body) = handle(&m, token.as_deref(), &mut req);
                    let resp = tiny_http::Response::from_string(body.to_string()).with_status_code(code).with_header(
                        "Content-Type: application/json; charset=utf-8".parse::<tiny_http::Header>().unwrap(),
                    );
                    let _ = req.respond(resp);
                }
            });
        }
    });
}

fn handle(m: &Mutex<Models>, token: Option<&str>, req: &mut tiny_http::Request) -> (u16, Value) {
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    match (req.method(), path) {
        (tiny_http::Method::Get, "/health") => {
            (200, json!({"ok": true, "langs": m.lock().unwrap().langs()}))
        }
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
            let m = m.lock().unwrap();
            match transcribe(&m, &body, lang) {
                Ok(v) => {
                    eprintln!("tinyvox-server: {:.1} s of audio in {:.2} s", v["duration_s"], v["recognize_s"]);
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
            let m = load();
            let input = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
            match transcribe(&m, &input, rest.first().copied()) {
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
