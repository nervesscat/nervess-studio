//! The sample browser: the built-in library, imported samples and the user's own folders, as
//! `studio_library::index` keeps them (scanned and watched on a background thread).
//!
//! - `GET /api/browser/status` → `{files, scanning, library_done, library_total, revision}`.
//! - `GET /api/browser/places` → `[{name, path, builtin}]`; `POST /api/browser/places {path,
//!   name?}` adds a folder; `POST /api/browser/places/remove {name}` removes one.
//! - `GET /api/browser/search?text=&tags=a,b&place=&folder=&category=&kind=audio|midi&loops=&
//!   bpm_min=&bpm_max=&key=&favourites=&sort=&offset=&limit=` → `{total, entries: [{path, place,
//!   rel, name, kind, size, modified, seconds, sample_rate, channels, bpm?, key?, loop, tags,
//!   category, favourite}]}`.
//! - `GET /api/browser/tags` → `[{tag, count}]`, most used first (the user's tags included);
//!   `POST /api/browser/user-tags {path, tags}` sets a file's own tags → `{path, user_tags}`.
//! - `POST /api/browser/favourite {path, on}`; `GET /api/browser/recent`; `POST
//!   /api/browser/recent {path}` (a file was used).
//! - `GET /api/browser/thumb?path=&buckets=` → `{seconds, min, max}`: a small waveform.
//! - `GET /api/browser/audio?path=` → the file as WAV (FLAC decoded; a MIDI file rendered
//!   through the default instruments, up to a minute), for previews.
//! - `POST /api/browser/rescan`.
//!
//! Only indexed files are served.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use studio_library::index::{self, Entry, FileKind, Index};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/browser/status", get(get_status))
        .route("/api/browser/places", get(get_places).post(add_place))
        .route("/api/browser/places/remove", post(remove_place))
        .route("/api/browser/search", get(search))
        .route("/api/browser/tags", get(get_tags))
        .route("/api/browser/user-tags", post(set_user_tags))
        .route("/api/browser/similar", get(similar))
        .route("/api/browser/favourite", post(favourite))
        .route("/api/browser/recent", get(get_recent).post(touch_recent))
        .route("/api/browser/thumb", get(thumb))
        .route("/api/browser/audio", get(audio))
        .route("/api/browser/rescan", post(rescan))
}

/// Starts the index (and, on first run, the library's generation) in the background.
pub fn start(st: &AppState) {
    let _ = the_index(st);
}

fn the_index(st: &AppState) -> Arc<Index> {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    index::shared(&data_dir)
}

async fn get_status(State(st): State<AppState>) -> Response {
    Json(json!(the_index(&st).status())).into_response()
}

async fn get_places(State(st): State<AppState>) -> Response {
    Json(json!(the_index(&st).places())).into_response()
}

#[derive(Deserialize)]
struct AddPlace {
    path: String,
    name: Option<String>,
}

async fn add_place(State(st): State<AppState>, Json(b): Json<AddPlace>) -> Response {
    let index = the_index(&st);
    let path = expand_home(b.path.trim());
    let res = tokio::task::spawn_blocking(move || {
        let place = index.add_place(&path, b.name.as_deref())?;
        // Index it now rather than at the watcher's next look.
        let i = index.clone();
        std::thread::spawn(move || i.scan());
        Ok::<_, String>(place)
    })
    .await;
    match res {
        Ok(Ok(place)) => Json(json!(place)).into_response(),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// `~/Music` → the home folder's Music.
fn expand_home(p: &str) -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match (p.strip_prefix("~"), home) {
        (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            PathBuf::from(h).join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(p),
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn remove_place(State(st): State<AppState>, Json(b): Json<Named>) -> Response {
    let index = the_index(&st);
    match tokio::task::spawn_blocking(move || index.remove_place(&b.name)).await {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The search query as the URL carries it (tags comma-separated).
#[derive(Deserialize, Default)]
#[serde(default)]
struct SearchParams {
    text: String,
    tags: String,
    place: Option<String>,
    folder: Option<String>,
    category: Option<String>,
    kind: Option<String>,
    loops: Option<bool>,
    bpm_min: Option<f64>,
    bpm_max: Option<f64>,
    key: Option<String>,
    favourites: bool,
    sort: Option<String>,
    offset: usize,
    limit: Option<usize>,
}

fn query_of(p: SearchParams) -> Result<index::Query, String> {
    let kind = match p.kind.as_deref().filter(|k| !k.is_empty()) {
        None => None,
        Some("audio") => Some(FileKind::Audio),
        Some("midi") => Some(FileKind::Midi),
        Some(k) => return Err(format!("kind is audio or midi, got {k:?}")),
    };
    let some = |o: Option<String>| o.filter(|s| !s.trim().is_empty());
    Ok(index::Query {
        text: p.text,
        tags: p
            .tags
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect(),
        place: some(p.place),
        folder: some(p.folder),
        category: some(p.category),
        kind,
        loops: p.loops,
        bpm_min: p.bpm_min,
        bpm_max: p.bpm_max,
        key: some(p.key),
        favourites: p.favourites,
        sort: some(p.sort),
        offset: p.offset,
        limit: p.limit,
    })
}

/// An entry as JSON with whether it is a favourite.
fn with_fav(e: &Entry, favs: &std::collections::BTreeSet<PathBuf>) -> Value {
    let mut v = json!(e);
    v["favourite"] = json!(favs.contains(&e.path));
    v
}

async fn search(State(st): State<AppState>, Query(p): Query<SearchParams>) -> Response {
    let q = match query_of(p) {
        Ok(q) => q,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let index = the_index(&st);
    let res = tokio::task::spawn_blocking(move || {
        let r = index.search(&q);
        let favs = index.favourites();
        json!({
            "total": r.total,
            "entries": r.entries.iter().map(|e| with_fav(e, &favs)).collect::<Vec<_>>(),
        })
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_tags(State(st): State<AppState>) -> Response {
    let tags: Vec<Value> = the_index(&st)
        .tags()
        .into_iter()
        .map(|(tag, count)| json!({ "tag": tag, "count": count }))
        .collect();
    Json(json!(tags)).into_response()
}

#[derive(Deserialize)]
struct SimilarQuery {
    path: PathBuf,
    limit: Option<usize>,
}

/// `GET /api/browser/similar?path=&limit=` → `{entries}`: the files that sound most alike, each
/// with its `distance`.
async fn similar(State(st): State<AppState>, Query(q): Query<SimilarQuery>) -> Response {
    let index = the_index(&st);
    let favs = index.favourites();
    match index.similar(&q.path, q.limit.unwrap_or(50).min(500)) {
        Some(list) => {
            let entries: Vec<Value> = list
                .iter()
                .map(|(d, e)| {
                    let mut v = with_fav(e, &favs);
                    v["distance"] = json!(d);
                    v
                })
                .collect();
            Json(json!({ "total": entries.len(), "entries": entries })).into_response()
        }
        None => error(
            StatusCode::NOT_FOUND,
            format!("{} is not in the browser", q.path.display()),
        ),
    }
}

#[derive(Deserialize)]
struct UserTags {
    path: PathBuf,
    tags: Vec<String>,
}

async fn set_user_tags(State(st): State<AppState>, Json(b): Json<UserTags>) -> Response {
    let index = the_index(&st);
    match tokio::task::spawn_blocking(move || {
        index.set_user_tags(&b.path, &b.tags).map(|t| (b.path, t))
    })
    .await
    {
        Ok(Ok((path, tags))) => Json(json!({ "path": path, "user_tags": tags })).into_response(),
        Ok(Err(e)) => error(StatusCode::NOT_FOUND, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct Fav {
    path: PathBuf,
    on: bool,
}

async fn favourite(State(st): State<AppState>, Json(b): Json<Fav>) -> Response {
    let index = the_index(&st);
    if index.get(&b.path).is_none() {
        return error(
            StatusCode::NOT_FOUND,
            format!("{} is not in the browser", b.path.display()),
        );
    }
    match index.set_favourite(&b.path, b.on) {
        Ok(()) => Json(json!({ "path": b.path, "favourite": b.on })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_recent(State(st): State<AppState>) -> Response {
    let index = the_index(&st);
    let favs = index.favourites();
    let list: Vec<Value> = index.recent().iter().map(|e| with_fav(e, &favs)).collect();
    Json(json!(list)).into_response()
}

#[derive(Deserialize)]
struct PathBody {
    path: PathBuf,
}

async fn touch_recent(State(st): State<AppState>, Json(b): Json<PathBody>) -> Response {
    let index = the_index(&st);
    if index.get(&b.path).is_none() {
        return error(
            StatusCode::NOT_FOUND,
            format!("{} is not in the browser", b.path.display()),
        );
    }
    match index.touch_recent(&b.path) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct ThumbQuery {
    path: PathBuf,
    buckets: Option<usize>,
}

/// The most buckets a thumbnail has.
const MAX_THUMB: usize = 512;

/// Min/max of `buckets` equal slices of a file: a waveform small enough for a list row.
pub fn thumbnail(path: &Path, seconds: f64, buckets: usize) -> Result<Value, String> {
    let buckets = buckets.clamp(1, MAX_THUMB);
    let per_second = ((buckets as f64 / seconds.max(0.01)).ceil() as u32 * 4).max(1);
    let p = studio_files::samples::peaks(path, per_second).map_err(|e| e.to_string())?;
    let n = p.min.len().max(1);
    let (mut min, mut max) = (vec![0f32; buckets], vec![0f32; buckets]);
    for i in 0..p.min.len() {
        let b = i * buckets / n;
        min[b] = min[b].min(p.min[i]);
        max[b] = max[b].max(p.max[i]);
    }
    Ok(json!({ "seconds": p.seconds, "min": min, "max": max }))
}

type ThumbKey = (PathBuf, u64, usize);

async fn thumb(State(st): State<AppState>, Query(q): Query<ThumbQuery>) -> Response {
    static CACHE: OnceLock<Mutex<HashMap<ThumbKey, Value>>> = OnceLock::new();
    let index = the_index(&st);
    let Some(e) = index.get(&q.path).filter(|e| e.kind == FileKind::Audio) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("{} is not an indexed audio file", q.path.display()),
        );
    };
    let buckets = q.buckets.unwrap_or(64).clamp(1, MAX_THUMB);
    let key = (e.path.clone(), e.modified, buckets);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().unwrap().get(&key) {
        return Json(v.clone()).into_response();
    }
    let res = tokio::task::spawn_blocking(move || thumbnail(&e.path, e.seconds, buckets)).await;
    match res {
        Ok(Ok(v)) => {
            let mut c = cache.lock().unwrap();
            if c.len() > 4096 {
                c.clear();
            }
            c.insert(key, v.clone());
            Json(v).into_response()
        }
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Longest file served for preview, in bytes of WAV.
const MAX_PREVIEW_BYTES: usize = 256 * 1024 * 1024;

/// A file as WAV bytes: WAV as it is, anything else decoded to 16-bit.
pub fn preview_wav(path: &Path) -> Result<Vec<u8>, String> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        return std::fs::read(path).map_err(|e| e.to_string());
    }
    let a = studio_engine::wav::read(path).map_err(|e| e.to_string())?;
    if a.len() * 4 + 44 > MAX_PREVIEW_BYTES {
        return Err("too long to preview".into());
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: a.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::with_capacity(a.len() * 4 + 44));
    let mut w = hound::WavWriter::new(&mut out, spec).map_err(|e| e.to_string())?;
    for (l, r) in a.left.iter().zip(&a.right) {
        for s in [l, r] {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(|e| e.to_string())?;
        }
    }
    w.finalize().map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The longest MIDI preview rendered, in seconds.
const MAX_MIDI_PREVIEW: f64 = 60.0;

/// A MIDI file rendered through the default instruments (GM drums on the drum machine) as WAV.
pub fn preview_midi(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut project = studio_core::Project::default();
    let opts = studio_files::midi::ImportOptions {
        set_tempo: Some(true),
        ..Default::default()
    };
    let imp = studio_files::midi::import(&project, &bytes, &opts).map_err(|e| e.to_string())?;
    for c in &imp.commands {
        studio_core::apply(&mut project, c).map_err(|e| e.to_string())?;
    }
    let seconds = (imp.length_beats * 60.0 / project.tempo_bpm + 1.0).min(MAX_MIDI_PREVIEW);
    let audio = studio_engine::render(&project, 44_100, 0.0, Some(seconds));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: audio.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::with_capacity(audio.len() * 4 + 44));
    let mut w = hound::WavWriter::new(&mut out, spec).map_err(|e| e.to_string())?;
    for (l, r) in audio.left.iter().zip(&audio.right) {
        for s in [l, r] {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(|e| e.to_string())?;
        }
    }
    w.finalize().map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

async fn audio(State(st): State<AppState>, Query(q): Query<PathBody>) -> Response {
    let index = the_index(&st);
    let Some(e) = index.get(&q.path) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("{} is not an indexed file", q.path.display()),
        );
    };
    let render = move || match e.kind {
        FileKind::Audio => preview_wav(&e.path),
        FileKind::Midi => preview_midi(&e.path),
    };
    match tokio::task::spawn_blocking(render).await {
        Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, "audio/wav")], bytes).into_response(),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn rescan(State(st): State<AppState>) -> Response {
    let index = the_index(&st);
    std::thread::spawn(move || index.scan());
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Studio;
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use studio_core::{Project, Session};
    use tower::ServiceExt;

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri);
        let req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn places_search_favourites_and_audio_over_http() {
        let dir = std::env::temp_dir().join(format!("studio-browser-http-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let music = dir.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let audio = studio_engine::Stereo {
            sample_rate: 48_000,
            left: vec![0.25; 4_800],
            right: vec![0.25; 4_800],
        };
        studio_engine::flac::write(&music.join("Snare Hit.flac"), &audio, 16).unwrap();
        let session = Session::new(Project::default());
        let state = AppState::new(
            Studio::new(session, dir.join("data")),
            Audio::open(AudioMode::Silent),
            None,
        );
        let app = crate::routes::app(state.clone());

        let (s, places) = call(&app, "GET", "/api/browser/places", None).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(places[0]["name"], "Library");
        let (s, p) = call(
            &app,
            "POST",
            "/api/browser/places",
            Some(json!({ "path": music, "name": "Music" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{p}");
        let (s, _) = call(
            &app,
            "POST",
            "/api/browser/places",
            Some(json!({ "path": dir.join("nope") })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        the_index(&state).scan();

        let (s, r) = call(
            &app,
            "GET",
            "/api/browser/search?text=snare&place=Music",
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["total"], 1);
        let e = &r["entries"][0];
        assert_eq!(
            (e["name"].clone(), e["favourite"].clone()),
            (json!("Snare Hit"), json!(false))
        );
        let path = e["path"].as_str().unwrap().to_string();
        assert!(e["tags"].as_array().unwrap().contains(&json!("snare")));

        let (s, _) = call(
            &app,
            "POST",
            "/api/browser/favourite",
            Some(json!({ "path": path, "on": true })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let (_, r) = call(&app, "GET", "/api/browser/search?favourites=true", None).await;
        assert_eq!(r["total"], 1);
        let (s, _) = call(
            &app,
            "POST",
            "/api/browser/recent",
            Some(json!({ "path": path })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let (s, t) = call(
            &app,
            "POST",
            "/api/browser/user-tags",
            Some(json!({ "path": path, "tags": ["Fat", "fat", "verse"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{t}");
        assert_eq!(t["user_tags"], json!(["fat", "verse"]));
        let (_, r) = call(&app, "GET", "/api/browser/search?tags=verse", None).await;
        assert_eq!(r["entries"][0]["user_tags"], json!(["fat", "verse"]));
        let (s, sim) = call(
            &app,
            "GET",
            &format!("/api/browser/similar?path={}", path.replace(' ', "%20")),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{sim}");
        assert!(sim["entries"].is_array());
        let (_, recent) = call(&app, "GET", "/api/browser/recent", None).await;
        assert_eq!(recent[0]["name"], "Snare Hit");

        let enc = path.replace('%', "%25").replace(' ', "%20");
        let (s, t) = call(
            &app,
            "GET",
            &format!("/api/browser/thumb?path={enc}&buckets=8"),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{t}");
        assert_eq!(t["max"].as_array().unwrap().len(), 8);
        let req = Request::get(format!("/api/browser/audio?path={enc}"))
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "audio/wav");
        let (s, _) = call(&app, "GET", "/api/browser/audio?path=/etc/passwd", None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "only indexed files are served");
        let (s, _) = call(&app, "GET", "/api/browser/search?kind=video", None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        let (_, status) = call(&app, "GET", "/api/browser/status", None).await;
        assert!(status["files"].as_u64().unwrap() >= 1);
        the_index(&state).stop();
    }

    #[test]
    fn previews_flac_as_wav_and_thumbnails_it() {
        let dir = std::env::temp_dir().join(format!("studio-browser-route-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.flac");
        let audio = studio_engine::Stereo {
            sample_rate: 48_000,
            left: (0..48_000)
                .map(|i| (i as f32 * 0.05).sin() * (i as f32 / 48_000.0))
                .collect(),
            right: vec![0.0; 48_000],
        };
        studio_engine::flac::write(&path, &audio, 16).unwrap();
        let wav = preview_wav(&path).unwrap();
        let r = hound::WavReader::new(std::io::Cursor::new(&wav)).unwrap();
        assert_eq!((r.spec().channels, r.duration()), (2, 48_000));
        let t = thumbnail(&path, 1.0, 10).unwrap();
        let max: Vec<f64> = serde_json::from_value(t["max"].clone()).unwrap();
        assert_eq!(max.len(), 10);
        assert!(max[0] < 0.2 && max[9] > 0.8, "a ramp up: {max:?}");
        assert_eq!(expand_home("/x"), PathBuf::from("/x"));

        // A MIDI file renders through the default instruments.
        let mut project = studio_core::Project::default();
        use studio_core::{apply, Command, NoteSpec, TrackKind};
        let add = Command::AddTrack {
            name: "Keys".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        };
        let track = apply(&mut project, &add).unwrap().created[0];
        let clip = apply(
            &mut project,
            &Command::AddMidiClip {
                track,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
        let notes = vec![NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 2.0,
            velocity: 0.9,
        }];
        apply(&mut project, &Command::AddNotes { clip, notes }).unwrap();
        let mid = dir.join("tune.mid");
        std::fs::write(&mid, studio_files::midi::export(&project, None)).unwrap();
        let wav = preview_midi(&mid).unwrap();
        let mut r = hound::WavReader::new(std::io::Cursor::new(&wav)).unwrap();
        let loud = r
            .samples::<i16>()
            .filter_map(Result::ok)
            .any(|s| s.unsigned_abs() > 1000);
        assert!(loud, "the MIDI preview sounds");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
