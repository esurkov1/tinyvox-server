//! TinyVox on a server: an audio or video file (OGG/Opus, WebM, M4A, MP4, MP3, WAV, FLAC, ...) in, its text out.
//!
//! `tinyvox-server serve`            HTTP on $PORT (8080): POST /transcribe (body: the file; ?lang=ru, ?words=1 for word times), GET /health
//! `tinyvox-server transcribe <file> [lang] [--words]`   one file, JSON to stdout
//!
//! Env: TINYVOX_MODELS (model names in order, comma- or space-separated; `all`: every other .tzf in the directory),
//! TINYVOX_LANG (the language of requests without ?lang=, as the macOS app takes the system's; unset: the first
//! model picks among its languages), TINYVOX_MODEL_DIR (the .tzf files and silero_vad.onnx), TINYVOX_THREADS,
//! TINYVOX_TOKEN (if set, POST needs `Authorization: Bearer <token>`).

mod audio;

use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};
use tinyasr::{Files, Models, Transcription, Word};

// mimalloc: musl's own malloc makes recognition 2-4x slower (and glibc's ~1.8x); with it the static musl binary is as
// fast as any (3 min of speech: 3.7 s with mimalloc, 6.8 s glibc malloc, 12-18 s musl malloc; Docker on an M2 Max).
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
    let vad = Mapped::open(&dir.join("silero_vad.onnx"));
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
            let mut asr = Models::load(Files { asr: Mapped::open(&path).bytes(), vad: vad.bytes() })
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

/// A model file mapped read-only: `Models::load` copies what it keeps, with no second copy of the file in a buffer.
struct Mapped {
    p: *mut libc::c_void,
    len: usize,
}

impl Mapped {
    fn open(path: &Path) -> Mapped {
        use std::os::fd::AsRawFd;
        let f = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let len = f.metadata().map(|m| m.len() as usize).unwrap_or(0);
        assert!(len > 0, "{}: empty file", path.display());
        let p = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0) };
        assert!(p != libc::MAP_FAILED, "{}: {}", path.display(), std::io::Error::last_os_error());
        Mapped { p, len }
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.p.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.p, self.len) };
    }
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

fn transcribe(model: &Model, codes: &[&str], audio: &[f32], with_words: bool) -> Value {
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
    let mut v = json!({
        "text": text,
        "lang": tr.lang(),
        "model": model.name,
        "duration_s": duration,
        "recognize_s": took,
        "rtf": took / duration.max(1e-3) as f64,
    });
    if with_words {
        v["words"] = words.iter().map(|w| json!({"text": w.text, "start": w.start, "end": w.end})).collect();
    }
    v
}

/// Route, decode, recognize (holding `busy`: one recognition at a time, it already uses every core).
fn run(models: &[Model], busy: &Mutex<()>, input: &[u8], lang: Option<&str>, with_words: bool) -> Result<Value, String> {
    let (model, codes) = route(models, lang.filter(|l| !l.is_empty()).or(default_lang().as_deref()))?;
    let t = Instant::now();
    let audio = audio::decode(input)?;
    let decoded = t.elapsed().as_secs_f64();
    let _busy = busy.lock().unwrap();
    let mut v = transcribe(model, &codes, &audio, with_words);
    v["decode_s"] = json!(decoded);
    drop(audio);
    // Give the pass's buffers back to the system now: mimalloc would keep them (after a 3-minute file on a 2-core
    // VPS: ~95 MB instead of ~210). Purging during the pass instead (MIMALLOC_PURGE_DELAY=0) costs ~8% of the speed.
    unsafe { mi_collect(true) };
    Ok(v)
}

unsafe extern "C" {
    fn mi_collect(force: bool);
}

/// TINYVOX_LANG: the language of requests that name none.
fn default_lang() -> &'static Option<String> {
    static LANG: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    LANG.get_or_init(|| std::env::var("TINYVOX_LANG").ok().filter(|l| !l.is_empty()))
}

fn serve(models: Vec<Model>) {
    let port = env("PORT", "8080");
    let token = std::env::var("TINYVOX_TOKEN").ok().filter(|t| !t.is_empty());
    let health = json!({
        "ok": true,
        "langs": all_langs(&models),
        "models": models.iter().map(|m| (m.name.clone(), json!(m.langs))).collect::<serde_json::Map<_, _>>(),
        "default_lang": default_lang(),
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
            let param = |k: &str| {
                query.split('&').find_map(|kv| {
                    let (key, v) = kv.split_once('=').unwrap_or((kv, ""));
                    (key == k).then_some(v)
                })
            };
            let lang = param("lang");
            let with_words = param("words").is_some_and(|v| matches!(v, "" | "1" | "true"));
            let mut body = Vec::new();
            if let Err(e) = req.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut body) {
                return (400, json!({"error": e.to_string()}));
            }
            if body.is_empty() || body.len() > MAX_BODY {
                return (400, json!({"error": "send the audio file as the request body (up to 200 MB)"}));
            }
            match run(models, busy, &body, lang, with_words) {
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
    let check = |models: &[Model]| {
        if let Some(l) = default_lang() {
            route(models, Some(l)).unwrap_or_else(|e| panic!("TINYVOX_LANG: {e}"));
        }
    };
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["serve"] => {
            let models = load();
            check(&models);
            serve(models)
        }
        ["transcribe", file, rest @ ..] => {
            let with_words = rest.contains(&"--words");
            let rest: Vec<&str> = rest.iter().copied().filter(|a| *a != "--words").collect();
            let models = load();
            check(&models);
            let input = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
            match run(&models, &Mutex::new(()), &input, rest.first().copied(), with_words) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("usage: tinyvox-server [serve] | transcribe <file> [lang] [--words]");
            std::process::exit(2);
        }
    }
}
