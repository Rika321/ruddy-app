//! Pages shown inside the window, in the Page tab: a Claude artifact on
//! claude.ai, an HTML or SVG file of a project, or a server on this computer.
//!
//! claude.ai refuses to be framed, so a page is a native view of its own laid
//! over the tab, the way Claude Code's desktop app shows artifacts. There are
//! two: one for claude.ai, which keeps the sign-in in its own store, and one
//! for local pages, which never sees that store. Each stays on its own kind of
//! address and sends every other link to the system browser. Neither matches a
//! capability, so a page can call none of Ruddy's commands.
//!
//! Checked against Tauri 2.12.7 and claude.ai on 2026-11-26.

use crate::sys::RealPath;
use crate::model::Page;
use crate::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::webview::{NewWindowFeatures, NewWindowResponse, PageLoadEvent, PermissionResponse, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, Url, Webview, WebviewUrl};
use tauri_plugin_opener::OpenerExt;

/// A project's file is shown as `ruddypage://<folder name>/<file>`, where the
/// name stands for the file's folder while Ruddy runs.
pub const SCHEME: &str = "ruddypage";
/// Tauri's schemes and Ruddy's own.
const OWN_SCHEMES: [&str; 7] =
    ["tauri", "ipc", "asset", SCHEME, crate::pictures::SCHEME, crate::media::SCHEME, crate::preview::SCHEME];
/// The claude.ai view's own store: 10B651CC-7CBE-4B00-9871-EACACCA22895.
const ARTIFACT_STORE: [u8; 16] =
    [0x10, 0xB6, 0x51, 0xCC, 0x7C, 0xBE, 0x4B, 0x00, 0x98, 0x71, 0xEA, 0xCA, 0xCC, 0xA2, 0x28, 0x95];
/// The local view's store: 6F0E2A4D-93B1-4C7E-8A55-2D1F7C3B9E60.
const LOCAL_STORE: [u8; 16] =
    [0x6F, 0x0E, 0x2A, 0x4D, 0x93, 0xB1, 0x4C, 0x7E, 0x8A, 0x55, 0x2D, 0x1F, 0x7C, 0x3B, 0x9E, 0x60];
/// A page is reloaded at most this often, however fast the agent publishes.
const RELOAD_GAP: Duration = Duration::from_secs(3);
/// Where claude.ai's sign-in takes the page. Only `/login` and `/magic-link`
/// were seen; the rest are guesses, and a miss shows up as a link sent to the browser.
const SIGN_IN_PATHS: [&str; 7] = ["/login", "/logout", "/magic-link", "/oauth", "/sso", "/auth", "/verify"];
/// Sign-in providers open a window of their own that reports back to the page.
const SIGN_IN_HOSTS: [&str; 2] = ["accounts.google.com", "appleid.apple.com"];

static POPUPS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Artifact,
    Local,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Artifact => "page-artifact",
            Kind::Local => "page-local",
        }
    }

    fn other(self) -> Kind {
        match self {
            Kind::Artifact => Kind::Local,
            Kind::Local => Kind::Artifact,
        }
    }
}

#[derive(Default)]
pub struct Pane {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The view in front, if any.
    shown: Option<Kind>,
    /// The last address each view was allowed to be at, to return to when a page wanders off.
    home: HashMap<Kind, Url>,
    /// Reopening a finished page from the cache doesn't fire another page-load event.
    loaded: HashSet<Kind>,
    reloaded: Option<Instant>,
    /// Folders being served, by the name that stands for each in an address.
    roots: HashMap<String, PathBuf>,
    popups: Vec<String>,
}

/// What the window asks to see.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Artifact { url: String },
    File { path: String },
    Address { url: String },
}

/// The Page tab's rectangle, in the window's own points.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    kind: Kind,
    address: String,
    loaded: bool,
}

#[derive(Clone, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
enum PaneEvent {
    Loading { kind: Kind, address: String },
    Loaded { kind: Kind, address: String },
    Title { kind: Kind, title: String },
    /// A link that left for the system browser.
    Sent { address: String },
}

fn tell<R: Runtime>(app: &AppHandle<R>, event: PaneEvent) {
    // Only Ruddy's own interface listens; the pages must not.
    let _ = app.emit_to("main", "ruddy:pane", event);
}

#[derive(Debug, PartialEq, Eq)]
enum Navigation {
    Allow,
    FollowLink,
    Block,
}

fn navigation(view: &str, url: &Url, dev: Option<&Url>) -> Navigation {
    // Page views, their frames and sign-in windows have their own policies.
    if view != "main" {
        return Navigation::Allow;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Navigation::Block;
    }
    let bundled = match (url.scheme(), url.host_str(), url.port()) {
        ("tauri", Some("localhost"), None) => true,
        ("http" | "https", Some("tauri.localhost"), None) => cfg!(any(windows, target_os = "android")),
        _ => false,
    };
    let dev = dev.filter(|base| url.origin() == base.origin());
    if bundled || dev.is_some() {
        // A relative file link also has Ruddy's origin. Only the app document may load here.
        return if matches!(url.path(), "" | "/" | "/index.html") || dev.is_some_and(|base| url.path() == base.path()) {
            Navigation::Allow
        } else {
            Navigation::Block
        };
    }
    match scheme_of(url) {
        "http" | "https" | "mailto" => Navigation::FollowLink,
        _ => Navigation::Block,
    }
}

/// WebKit can follow an href without sending a click to React. Keep the main
/// view on Ruddy and give that link to the same handler as a click in a reply.
pub fn links<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("ruddy-links")
        .on_navigation(|view, url| {
            let dev = if tauri::is_dev() { view.config().build.dev_url.as_ref() } else { None };
            match navigation(view.label(), url, dev) {
                Navigation::Allow => true,
                Navigation::FollowLink => {
                    let _ = view.emit_to("main", "ruddy:link", url.as_str());
                    false
                }
                Navigation::Block => false,
            }
        })
        .build()
}

/// What an address is to the pane.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    Artifact,
    SignIn,
    /// A server on this computer.
    Local,
    /// A project file, through `ruddypage`.
    File,
    Elsewhere,
}

/// The scheme an address goes to. WebView2 reaches a custom scheme only as
/// `http://<scheme>.<host>/` (wry's workaround), so on Windows that form
/// counts as the scheme it stands for.
fn scheme_of(url: &Url) -> &str {
    scheme_in(url, cfg!(windows))
}

fn scheme_in(url: &Url, wrapped: bool) -> &str {
    if wrapped && matches!(url.scheme(), "http" | "https") {
        let first = url.host_str().and_then(|host| host.split_once('.')).map(|(first, _)| first);
        if let Some(own) = OWN_SCHEMES.iter().find(|own| Some(**own) == first) {
            return own;
        }
    }
    url.scheme()
}

fn place(url: &Url) -> Place {
    let host = url.host_str().unwrap_or_default();
    match scheme_of(url) {
        SCHEME => Place::File,
        "http" | "https" if is_local_host(host) => Place::Local,
        "https" if matches!(host, "claude.ai" | "claude.com") => {
            if is_artifact_path(url.path()) {
                Place::Artifact
            } else if is_sign_in_path(url.path()) {
                Place::SignIn
            } else {
                Place::Elsewhere
            }
        }
        _ => Place::Elsewhere,
    }
}

fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

/// `/artifact/<id>`, `/code/artifact/<id>` or `/code/frame/<id>`, as Claude Code matches them.
fn is_artifact_path(path: &str) -> bool {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        ["artifact", id] | ["code", "artifact", id] | ["code", "frame", id] => is_artifact_id(id),
        _ => false,
    }
}

/// A UUID or a 22-character id, optionally after a readable name and a dash.
fn is_artifact_id(id: &str) -> bool {
    let named = |name: &str| {
        name.is_empty()
            || (name.ends_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    };
    let base58 = |c: char| c.is_ascii_alphanumeric() && !matches!(c, '0' | 'I' | 'O' | 'l');
    if !id.is_ascii() {
        return false;
    }
    let ends_with_id = |len: usize, is_id: &dyn Fn(&str) -> bool| {
        id.len() >= len && {
            let (name, tail) = id.split_at(id.len() - len);
            is_id(tail) && named(name)
        }
    };
    ends_with_id(36, &|tail| tail.matches('-').count() == 4 && uuid::Uuid::try_parse(tail).is_ok())
        || ends_with_id(22, &|tail| tail.chars().all(base58))
}

fn is_sign_in_path(path: &str) -> bool {
    SIGN_IN_PATHS
        .iter()
        .any(|start| path == *start || path.strip_prefix(start).is_some_and(|rest| rest.starts_with('/')))
}

/// The address, if it is a Claude artifact's.
pub fn artifact_url(text: &str) -> Option<Url> {
    Url::parse(text.trim()).ok().filter(|url| place(url) == Place::Artifact)
}

/// An address on this computer, with or without `http://` in front.
fn local_url(text: &str) -> Option<Url> {
    let text = text.trim();
    let whole = if text.contains("://") { text.to_string() } else { format!("http://{text}") };
    Url::parse(&whole).ok().filter(|url| place(url) == Place::Local)
}

/// An address without its query or fragment. Sign-in addresses carry codes there.
fn bare(url: &Url) -> String {
    format!("{}://{}{}", url.scheme(), url.host_str().unwrap_or_default(), url.path())
}

/// What the window may show of where a view is.
fn address(url: &Url) -> String {
    match place(url) {
        // A local server's query is part of the page, and stays on this computer.
        Place::Local => url.to_string(),
        Place::File => String::new(),
        _ => bare(url),
    }
}

// ---- What the agent published ----

/// The artifact a step published, updated or opened, read from the step's
/// result: `(the step's id, the page)`. Claude Code says it twice, as fields
/// beside the result and in the result's own words; the fields come first.
pub fn published(event: &Value) -> Option<(&str, Page)> {
    let block = event["message"]["content"].as_array()?.iter().find(|block| block["type"] == "tool_result")?;
    if block["is_error"].as_bool().unwrap_or(false) {
        return None;
    }
    let step = block["tool_use_id"].as_str()?;
    let said = said(&result_text(&block["content"]));
    let fields = &event["tool_use_result"];
    // Reading or listing artifacts also answers with addresses; only a result
    // that made a version, or opened the page for the user, is a page to show.
    let made = fields.get("seq").is_some() || fields["opened"] == true || said.is_some();
    let url = fields["url"]
        .as_str()
        .and_then(artifact_url)
        .filter(|_| made)
        .or_else(|| said.as_ref().map(|(url, _)| url.clone()))?;
    Some((
        step,
        Page::Artifact {
            url: url.to_string(),
            title: fields["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).map(str::to_string),
            version: fields["seq"].as_u64().or(said.and_then(|(_, version)| version)),
        },
    ))
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The address and version in "Published <file> at <address> (Version 3, …" and its siblings.
fn said(text: &str) -> Option<(Url, Option<u64>)> {
    const OPENINGS: [&str; 4] =
        ["Published ", "Updated the Artifact at ", "Created a new Artifact at ", "Opened the Artifact at "];
    let text = text.trim_start();
    if !OPENINGS.iter().any(|opening| text.starts_with(opening)) {
        return None;
    }
    let url = text
        .split_whitespace()
        .find_map(|word| artifact_url(word.trim_end_matches(|c: char| matches!(c, '.' | ',' | ')' | ';'))))?;
    let version = text.split_once("(Version ").and_then(|(_, rest)| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    Some((url, version))
}

// ---- What the agent published through the artifacts connector ----
//
// Claude can also publish with the tools of an MCP server for artifacts
// (`mcp__claude-artifacts__publish_files` and its siblings). Their answers are
// JSON, with the address and the version count, but a republish of files leaves
// the title out: the title comes from an earlier answer about the same artifact.

/// Titles the connector has given, by the artifact's slug and by its address without query or fragment.
static TITLES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// The tool's own name, when it is one of an artifacts connector's: `publish_files`.
fn connector_tool(tool: &str) -> Option<&str> {
    let (server, name) = tool.strip_prefix("mcp__")?.rsplit_once("__")?;
    server.to_ascii_lowercase().contains("artifacts").then_some(name)
}

/// Whether the step is one of an artifacts connector's.
pub fn is_connector(tool: &str) -> bool {
    connector_tool(tool).is_some()
}

/// Whether the connector's step makes a version of an artifact.
pub fn connector_publishes(tool: &str) -> bool {
    matches!(
        connector_tool(tool),
        Some("publish_version" | "publish_files" | "edit_version" | "create_from_type" | "copy_file")
    )
}

/// A few words for a step of the connector, for the step's row.
pub fn connector_words(tool: &str) -> Option<&'static str> {
    let name = connector_tool(tool)?;
    Some(match name {
        _ if connector_publishes(tool) => "Published an artifact",
        "list_artifacts" => "Looked through artifacts",
        _ if name.starts_with("read") || name.starts_with("get") || name.starts_with("list") => "Looked at an artifact",
        _ => return None,
    })
}

/// The JSON object in a step's result, read past any notice before it.
fn connector_json(event: &Value) -> Option<(&str, Value)> {
    let block = event["message"]["content"].as_array()?.iter().find(|block| block["type"] == "tool_result")?;
    if block["is_error"].as_bool().unwrap_or(false) {
        return None;
    }
    let step = block["tool_use_id"].as_str()?;
    let text = result_text(&block["content"]);
    let start = text.find('{')?;
    let json = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>().next()?.ok()?;
    json.is_object().then_some((step, json))
}

/// Keeps the title a step of the connector named, from what it was sent or what it answered.
pub fn remember_title(said: &Value) {
    let Some(title) = said["title"].as_str().map(str::trim).filter(|title| !title.is_empty()) else {
        return;
    };
    let mut titles = TITLES.lock().unwrap();
    let titles = titles.get_or_insert_with(HashMap::new);
    if titles.len() > 500 {
        titles.clear();
    }
    for key in [said["slug"].as_str(), said["url"].as_str().and_then(artifact_url).map(|url| bare(&url)).as_deref()]
        .into_iter()
        .flatten()
    {
        titles.insert(key.to_string(), title.to_string());
    }
}

fn title_for(slug: Option<&str>, url: &Url) -> Option<String> {
    let titles = TITLES.lock().unwrap();
    let titles = titles.as_ref()?;
    slug.and_then(|slug| titles.get(slug)).or_else(|| titles.get(&bare(url))).cloned()
}

/// What a step's result says, when it is a JSON object: `(the step's id, the answer)`.
/// Only a step of the connector's is read further.
pub fn connector_said(event: &Value) -> Option<(&str, Value)> {
    connector_json(event)
}

/// The artifact a step of the connector made a version of, and whether it was there before.
pub fn connector_page(said: &Value) -> Option<(Page, bool)> {
    let url = said["url"].as_str().and_then(artifact_url)?;
    // Reading answers with an address too; only an answer with a version made one.
    said.get("seq").or(said.get("version"))?;
    let title = said["title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
        .or_else(|| title_for(said["slug"].as_str(), &url));
    let again = said.get("appliedOver").is_some();
    Some((Page::Artifact { url: url.to_string(), title, version: said["seq"].as_u64() }, again))
}

/// Whether a file the agent wrote is a page to offer in the Page tab.
pub fn is_page_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".html", ".htm", ".svg"].iter().any(|ending| lower.ends_with(ending))
}

// ---- Project files ----

impl Pane {
    /// The name that stands for a folder in a `ruddypage` address.
    fn name_for(&self, folder: &Path) -> String {
        let mut inner = self.inner.lock().unwrap();
        if let Some((name, _)) = inner.roots.iter().find(|(_, root)| root.as_path() == folder) {
            return name.clone();
        }
        let name = uuid::Uuid::new_v4().simple().to_string();
        inner.roots.insert(name.clone(), folder.to_path_buf());
        name
    }
}

/// The address a project's file is shown at. The file has to be an HTML or SVG
/// file inside a folder Ruddy knows as a project.
fn file_url(state: &AppState, path: &str) -> Result<Url, String> {
    let file = Path::new(path).real_path().map_err(|_| "That file is no longer there.".to_string())?;
    if !file.is_file() || !is_page_file(&file.to_string_lossy()) {
        return Err("Only HTML and SVG files open in the Page tab.".into());
    }
    let in_a_project = {
        let store = state.store.lock().unwrap();
        store
            .data
            .projects
            .iter()
            .filter_map(|project| Path::new(&project.path).real_path().ok())
            .any(|root| file.starts_with(root))
    };
    if !in_a_project {
        return Err("That file is outside your projects, so it does not open here.".into());
    }
    let (Some(folder), Some(name)) = (file.parent(), file.file_name().and_then(|name| name.to_str())) else {
        return Err("That file cannot be shown.".into());
    };
    let mut url = Url::parse(&folder_url(&state.pane.name_for(folder))).map_err(|err| err.to_string())?;
    url.path_segments_mut().map_err(|_| "That file cannot be shown.".to_string())?.pop_if_empty().push(name);
    Ok(url)
}

/// Where a folder's files are served. Only the first address of a view is
/// turned into WebView2's `http://<scheme>.<name>/` form, so on Windows Ruddy
/// writes that form itself. Requests still arrive as `ruddypage://<name>/`.
fn folder_url(name: &str) -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.{name}/")
    } else {
        format!("{SCHEME}://{name}/")
    }
}

/// Answers a `ruddypage` request with a file from the folder its name stands for.
pub fn serve(pane: &Pane, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let uri = request.uri();
    let root = uri.host().and_then(|name| pane.inner.lock().unwrap().roots.get(name).cloned());
    let response = match root.and_then(|root| read_under(&root, uri.path())) {
        Some((bytes, media_type)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, media_type)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            // The agent keeps editing these files; a reload must read them again.
            .header(header::CACHE_CONTROL, "no-store")
            .body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    };
    response.unwrap_or_default()
}

/// A file under `root`, which must already be in its canonical form. Hidden
/// files, and anything that resolves outside the folder, are refused.
fn read_under(root: &Path, url_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let mut relative = percent_decode(url_path.trim_start_matches('/'))?;
    if relative.is_empty() || relative.ends_with('/') {
        relative.push_str("index.html");
    }
    if relative.split('/').any(|part| part.is_empty() || part.starts_with('.')) {
        return None;
    }
    let file = root.join(&relative).real_path().ok()?;
    if !file.starts_with(root) || !file.is_file() {
        return None;
    }
    let media_type = media_type(&file);
    Some((fs::read(file).ok()?, media_type))
}

pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(pair, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok().filter(|decoded| !decoded.contains('\0'))
}

fn media_type(file: &Path) -> &'static str {
    let ending = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ending.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" | "md" | "csv" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        _ => "application/octet-stream",
    }
}

// ---- The views ----

fn view<R: Runtime>(app: &AppHandle<R>, kind: Kind) -> Option<Webview<R>> {
    app.get_webview(kind.label())
}

fn bounds(rect: Rect) -> tauri::Rect {
    tauri::Rect {
        position: LogicalPosition::new(rect.x.round(), rect.y.round()).into(),
        size: LogicalSize::new(rect.width.round().max(1.0), rect.height.round().max(1.0)).into(),
    }
}

fn build<R: Runtime>(app: &AppHandle<R>, kind: Kind, url: Url, rect: Rect) -> Result<(), String> {
    let window = app.get_window("main").ok_or("Ruddy's window is gone.")?;
    let builder = WebviewBuilder::new(kind.label(), WebviewUrl::External(url))
        // Opening a page must not take the keyboard from the conversation.
        .focused(false)
        // Files dropped on a page are the page's business, never handed to Ruddy.
        .disable_drag_drop_handler()
        .data_store_identifier(match kind {
            Kind::Artifact => ARTIFACT_STORE,
            Kind::Local => LOCAL_STORE,
        })
        // This hook sees frames as well as the page itself, so it only bars the
        // schemes no page may reach. Where the page itself goes is checked on load.
        .on_navigation(|url| !matches!(scheme_of(url), "tauri" | "ipc" | "asset" | "file" | crate::pictures::SCHEME | crate::preview::SCHEME))
        .on_new_window({
            let app = app.clone();
            move |url, features| new_window(&app, kind, url, features)
        })
        .on_document_title_changed({
            let app = app.clone();
            move |_view, title| tell(&app, PaneEvent::Title { kind, title })
        })
        .on_page_load({
            let app = app.clone();
            move |view, payload| page_load(&app, kind, &view, payload.event(), payload.url())
        })
        // Without an answer here, a page would be given the camera and microphone.
        .on_permission_request(|_view, _kind| PermissionResponse::Deny);
    let bounds = bounds(rect);
    let view = window.add_child(builder, bounds.position, bounds.size).map_err(|err| err.to_string())?;
    #[cfg(windows)]
    crate::sys::pass_menu_keys(&view);
    #[cfg(not(windows))]
    let _ = view;
    Ok(())
}

/// Called as the page itself starts and finishes loading an address.
fn page_load<R: Runtime>(app: &AppHandle<R>, kind: Kind, view: &Webview<R>, event: PageLoadEvent, url: &Url) {
    if url.scheme() == "about" {
        return;
    }
    let at = place(url);
    let fits = match kind {
        Kind::Artifact => matches!(at, Place::Artifact | Place::SignIn),
        Kind::Local => matches!(at, Place::Local | Place::File),
    };
    let state = app.state::<AppState>();
    if !fits {
        // The page went somewhere this view does not show: put it back, and
        // open that address in the browser instead.
        if matches!(event, PageLoadEvent::Started) {
            let home = state.pane.inner.lock().unwrap().home.get(&kind).cloned();
            let (app, view, url) = (app.clone(), view.clone(), url.clone());
            // Not from inside WebKit's own callback.
            thread::spawn(move || {
                let _ = view.navigate(home.unwrap_or_else(|| Url::parse("about:blank").expect("a fixed address")));
                send_out(&app, &url);
            });
        }
        return;
    }
    match event {
        PageLoadEvent::Started => {
            {
                let mut inner = state.pane.inner.lock().unwrap();
                inner.home.insert(kind, url.clone());
                inner.loaded.remove(&kind);
            }
            tell(app, PaneEvent::Loading { kind, address: address(url) });
        }
        PageLoadEvent::Finished => {
            state.pane.inner.lock().unwrap().loaded.insert(kind);
            tell(app, PaneEvent::Loaded { kind, address: address(url) });
            // Signed in: the provider's window has nothing more to say.
            if at == Place::Artifact {
                close_popups(app);
            }
        }
    }
}

/// A page asked for a new window. Only a sign-in provider gets one; any other
/// link opens in the system browser.
fn new_window<R: Runtime>(
    app: &AppHandle<R>,
    kind: Kind,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<R> {
    let signs_in = kind == Kind::Artifact
        && url.scheme() == "https"
        && url.host_str().is_some_and(|host| SIGN_IN_HOSTS.contains(&host));
    if !signs_in {
        let app = app.clone();
        thread::spawn(move || send_out(&app, &url));
        return NewWindowResponse::Deny;
    }
    let label = format!("page-popup-{}", POPUPS.fetch_add(1, Ordering::Relaxed));
    let built = tauri::WebviewWindowBuilder::new(
        app,
        &label,
        WebviewUrl::External(Url::parse("about:blank").expect("a fixed address")),
    )
    // The provider's window has to share the page's storage to report back to it.
    .window_features(features)
    .title("Sign in")
    .on_navigation(|url| matches!(url.scheme(), "https" | "about" | "blob" | "data"))
    .build();
    match built {
        Ok(window) => {
            app.state::<AppState>().pane.inner.lock().unwrap().popups.push(label);
            NewWindowResponse::Create { window }
        }
        Err(_) => NewWindowResponse::Deny,
    }
}

fn close_popups<R: Runtime>(app: &AppHandle<R>) {
    let labels = std::mem::take(&mut app.state::<AppState>().pane.inner.lock().unwrap().popups);
    if labels.is_empty() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        for label in labels {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.close();
            }
        }
    });
}

/// Opens a link in the system browser and tells the window it left.
fn send_out<R: Runtime>(app: &AppHandle<R>, url: &Url) {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return;
    }
    if app.opener().open_url(url.as_str(), None::<&str>).is_ok() {
        tell(app, PaneEvent::Sent { address: bare(url) });
    }
}

// ---- What the window can ask for ----

/// Shows a page in the given rectangle. `reload` reads it again when it is
/// already there, for a page the agent has just published again.
#[tauri::command(async)]
pub fn pane_open<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<AppState>,
    target: Target,
    rect: Rect,
    reload: bool,
) -> Result<Shown, String> {
    let (kind, url) = match target {
        Target::Artifact { url } => (
            Kind::Artifact,
            artifact_url(&url).ok_or("That link is not a Claude artifact, so it cannot open here.")?,
        ),
        Target::File { path } => (Kind::Local, file_url(&state, &path)?),
        Target::Address { url } => (
            Kind::Local,
            local_url(&url).ok_or("Only addresses on this computer open here, such as localhost:5173.")?,
        ),
    };
    if let Some(other) = view(&app, kind.other()) {
        let _ = other.hide();
    }
    let fail = |err: tauri::Error| err.to_string();
    let mut loaded = false;
    match view(&app, kind) {
        Some(view) => {
            view.set_bounds(bounds(rect)).map_err(fail)?;
            let now = view.url().ok();
            let there = now.as_ref().is_some_and(|now| same_page(now, &url));
            if !there {
                view.navigate(url.clone()).map_err(fail)?;
            } else if now.as_ref().is_some_and(|now| elsewhere_on(now, &url)) {
                // A link to another part of the page: a canvas's `#artboard-…`. The
                // canvas reads that only as it loads, so an artifact loads again there.
                match kind {
                    Kind::Artifact => {
                        let to = serde_json::to_string(url.as_str()).map_err(|err| err.to_string())?;
                        view.eval(format!("location.replace({to});location.reload();")).map_err(fail)?;
                    }
                    Kind::Local => view.navigate(url.clone()).map_err(fail)?,
                }
            } else if reload {
                reload_soon(&state.pane, view.clone());
            } else {
                loaded = state.pane.inner.lock().unwrap().loaded.contains(&kind);
            }
            view.show().map_err(fail)?;
        }
        None => build(&app, kind, url.clone(), rect)?,
    }
    state.pane.inner.lock().unwrap().shown = Some(kind);
    Ok(Shown { kind, address: address(&url), loaded })
}

/// The same page, whatever part of it the address points at.
fn same_page(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port() == b.port() && a.path() == b.path()
}

/// The link points at another part of the page that is showing (`now`). A link with no
/// fragment points at the page as it is.
fn elsewhere_on(now: &Url, link: &Url) -> bool {
    same_page(now, link) && link.fragment().is_some_and(|part| now.fragment() != Some(part))
}

/// Reloads now, or once the gap since the last reload has passed.
fn reload_soon<R: Runtime>(pane: &Pane, view: Webview<R>) {
    let wait = {
        let mut inner = pane.inner.lock().unwrap();
        let wait = inner.reloaded.map_or(Duration::ZERO, |last| RELOAD_GAP.saturating_sub(last.elapsed()));
        inner.reloaded = Some(Instant::now() + wait);
        wait
    };
    thread::spawn(move || {
        thread::sleep(wait);
        let _ = view.reload();
    });
}

fn shown_view<R: Runtime>(app: &AppHandle<R>, state: &AppState) -> Option<Webview<R>> {
    let kind = state.pane.inner.lock().unwrap().shown?;
    view(app, kind)
}

/// Moves the page to the Page tab's rectangle as the layout changes.
#[tauri::command]
pub fn pane_bounds<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>, rect: Rect) -> Result<(), String> {
    match shown_view(&app, &state) {
        Some(view) => view.set_bounds(bounds(rect)).map_err(|err| err.to_string()),
        None => Ok(()),
    }
}

/// Takes the page off the screen while something of Ruddy's must draw over it, and puts it back.
#[tauri::command]
pub fn pane_show<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>, visible: bool) -> Result<(), String> {
    match shown_view(&app, &state) {
        Some(view) if visible => view.show().map_err(|err| err.to_string()),
        Some(view) => view.hide().map_err(|err| err.to_string()),
        None => Ok(()),
    }
}

#[tauri::command]
pub fn pane_reload<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>) -> Result<(), String> {
    match shown_view(&app, &state) {
        Some(view) => view.reload().map_err(|err| err.to_string()),
        None => Ok(()),
    }
}

/// Puts both pages away. They stay loaded, so coming back to one is instant.
#[tauri::command]
pub fn pane_close<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>) {
    state.pane.inner.lock().unwrap().shown = None;
    for kind in [Kind::Artifact, Kind::Local] {
        if let Some(view) = view(&app, kind) {
            let _ = view.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(text: &str) -> Place {
        place(&Url::parse(text).unwrap())
    }

    #[test]
    fn native_link_actions_leave_the_main_view_on_ruddy() {
        use Navigation::*;
        for (link, expected) in [
            ("tauri://localhost", Allow),
            ("tauri://localhost/index.html#thread", Allow),
            ("https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5?ask=return", FollowLink),
            ("http://localhost:1420/", FollowLink),
            ("https://example.org/", FollowLink),
            ("mailto:hello@example.org", FollowLink),
            ("tauri://localhost/preview.mp4", Block),
            ("tauri://other/index.html", Block),
            ("file:///tmp/preview.html", Block),
            ("ruddypage://folder/preview.html", Block),
            // A preview is drawn in the window with <img>, <video> and <embed>, which navigate
            // nothing. Neither a file nor a blob may take the window's place, or fill a frame in it.
            ("ruddyfile://localhost/%2Fwork%2Ftwo.pdf", Block),
            ("blob:tauri://localhost/d7481f66-f831-4546-989b-bd20b2eb872a", Block),
            ("data:text/html,preview", Block),
            ("https://user:password@example.org/", Block),
        ] {
            assert_eq!(navigation("main", &Url::parse(link).unwrap(), None), expected, "{link}");
        }
    }

    #[test]
    fn windows_addresses_of_custom_schemes_count_as_those_schemes() {
        let of = |link: &str, wrapped| scheme_in(&Url::parse(link).unwrap(), wrapped).to_string();
        assert_eq!(of("http://ruddypage.abc123/page.html", true), SCHEME);
        assert_eq!(of("http://ruddypic.localhost/t~a.png", true), crate::pictures::SCHEME);
        assert_eq!(of("http://ruddyfile.localhost/C%3A%5Ctwo.pdf", true), crate::preview::SCHEME);
        assert_eq!(of("https://tauri.localhost/", true), "tauri");
        assert_eq!(of("http://ruddypage.abc123/page.html", false), "http");
        assert_eq!(of("http://localhost:5173/", true), "http");
        assert_eq!(of("http://ruddypages.example/", true), "http");
        assert_eq!(of("ruddypage://abc123/page.html", true), SCHEME);
    }

    #[test]
    fn dev_server_reload_and_page_sign_in_still_work() {
        let dev = Url::parse("http://localhost:1420").unwrap();
        let check = |view, link| navigation(view, &Url::parse(link).unwrap(), Some(&dev));
        assert_eq!(check("main", "http://localhost:1420/?reload"), Navigation::Allow);
        assert_eq!(check("main", "http://localhost:1420/preview.mp4"), Navigation::Block);
        assert_eq!(check("main", "http://localhost:5173/"), Navigation::FollowLink);
        assert_eq!(check("main", "http://localhost.example.org:1420/"), Navigation::FollowLink);
        assert_eq!(check("page-artifact", "https://claude.ai/login"), Navigation::Allow);
        assert_eq!(check("page-artifact", "https://example.frame.claudeusercontent.com/"), Navigation::Allow);
        assert_eq!(check("page-popup-0", "https://accounts.google.com/"), Navigation::Allow);
        assert_eq!(check("page-local", "ruddypage://folder/page.html"), Navigation::Allow);
    }

    #[test]
    fn artifact_addresses_are_told_from_the_rest_of_claude_ai() {
        for good in [
            "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5",
            "https://claude.ai/code/artifact/a8b5a8a6-a037-406b-ade7-06350d9a36f2",
            "https://claude.com/code/frame/a8b5a8a6-a037-406b-ade7-06350d9a36f2",
            "https://claude.ai/artifact/team-notes-MqK9dmVDk3i351Xpkdh4e5?ask=return#artboard-Main",
        ] {
            assert_eq!(at(good), Place::Artifact, "{good}");
            assert!(artifact_url(good).is_some(), "{good}");
        }
        for bad in [
            "https://claude.ai/new",
            "https://claude.ai/artifact/short",
            "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5/edit",
            "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e0",
            "http://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5",
            "https://claude.ai.example.com/artifact/MqK9dmVDk3i351Xpkdh4e5",
            "https://example.com/artifact/MqK9dmVDk3i351Xpkdh4e5",
        ] {
            assert!(artifact_url(bad).is_none(), "{bad}");
        }
        assert_eq!(at("https://claude.ai/login?returnTo=%2Fartifact%2Fx"), Place::SignIn);
        assert_eq!(at("https://claude.ai/magic-link"), Place::SignIn);
        assert_eq!(at("https://claude.ai/logins"), Place::Elsewhere);
    }

    #[test]
    fn only_this_computer_counts_as_local() {
        assert_eq!(at("http://localhost:5173/remote?x=1"), Place::Local);
        assert_eq!(at("http://127.0.0.1:8000/"), Place::Local);
        assert_eq!(at("http://[::1]:3000/"), Place::Local);
        assert_eq!(at("https://app.localhost/"), Place::Local);
        assert_eq!(at("http://localhost.example.com/"), Place::Elsewhere);
        assert_eq!(at("http://192.168.1.4:3000/"), Place::Elsewhere);
        assert_eq!(local_url("localhost:5173/remote").unwrap().as_str(), "http://localhost:5173/remote");
        assert!(local_url("example.com").is_none());
        assert!(local_url("file:///etc/passwd").is_none());
    }

    #[test]
    fn addresses_shown_to_the_window_carry_no_codes() {
        let link = Url::parse("https://claude.ai/magic-link?code=secret#token").unwrap();
        assert_eq!(address(&link), "https://claude.ai/magic-link");
        let local = Url::parse("http://localhost:5173/a?tab=2").unwrap();
        assert_eq!(address(&local), "http://localhost:5173/a?tab=2");
    }

    fn result(content: Value, fields: Value) -> Value {
        json!({
            "type": "user",
            "message": { "content": [{ "type": "tool_result", "tool_use_id": "toolu_1", "content": content }] },
            "tool_use_result": fields,
        })
    }

    #[test]
    fn a_published_artifact_is_read_from_the_fields_beside_the_result() {
        let event = result(
            json!("Published /work/app/page.html at https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5 (Version 2, version id 17-ab)"),
            json!({ "url": "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5", "title": " Remote P2P ", "seq": 2 }),
        );
        let (step, page) = published(&event).unwrap();
        assert_eq!(step, "toolu_1");
        assert_eq!(
            page,
            Page::Artifact {
                url: "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5".into(),
                title: Some("Remote P2P".into()),
                version: Some(2),
            }
        );
    }

    #[test]
    fn a_published_artifact_is_read_from_the_words_when_there_are_no_fields() {
        let text = "Updated the Artifact at https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5 (Version 14, version id 17-cd) with /work/app/page.html.";
        let event = result(json!([{ "type": "text", "text": text }]), Value::Null);
        let (_, page) = published(&event).unwrap();
        assert_eq!(
            page,
            Page::Artifact {
                url: "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5".into(),
                title: None,
                version: Some(14),
            }
        );
    }

    #[test]
    fn reading_or_failing_is_not_publishing() {
        // Reading an artifact answers with its address too.
        let read = result(
            json!("Files saved under /tmp/x from version 3 of https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5"),
            json!({ "url": "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5" }),
        );
        assert!(published(&read).is_none());
        // A result that points somewhere else is never shown, whatever it says.
        let elsewhere = result(
            json!("Published /work/app/page.html at https://example.com/artifact/MqK9dmVDk3i351Xpkdh4e5 (Version 1)"),
            json!({ "url": "https://example.com/artifact/MqK9dmVDk3i351Xpkdh4e5", "seq": 1 }),
        );
        assert!(published(&elsewhere).is_none());
        let mut failed = result(
            json!("Published x at https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5 (Version 1)"),
            Value::Null,
        );
        failed["message"]["content"][0]["is_error"] = json!(true);
        assert!(published(&failed).is_none());
    }

    #[test]
    fn a_folder_serves_its_own_files_and_nothing_else() {
        let base = std::env::temp_dir().join(format!("ruddy-pane-{}", uuid::Uuid::new_v4()));
        let root = base.join("site");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("index.html"), "<h1>hi</h1>").unwrap();
        fs::write(root.join("sub/my page.css"), "h1{}").unwrap();
        fs::write(root.join(".env"), "KEY=1").unwrap();
        fs::write(base.join("outside.txt"), "no").unwrap();
        let root = root.real_path().unwrap();

        assert_eq!(read_under(&root, "/index.html").unwrap().1, "text/html; charset=utf-8");
        assert_eq!(read_under(&root, "/").unwrap().0, b"<h1>hi</h1>");
        assert_eq!(read_under(&root, "/sub/my%20page.css").unwrap().1, "text/css; charset=utf-8");
        for refused in ["/.env", "/sub/../.env", "/../outside.txt", "/%2e%2e/outside.txt", "/sub//x", "/missing.html", "/sub"] {
            assert!(read_under(&root, refused).is_none(), "{refused}");
        }
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn pages_the_agent_writes_are_recognised() {
        assert!(is_page_file("/work/app/docs/Preview.HTML"));
        assert!(is_page_file("diagram.svg"));
        assert!(!is_page_file("/work/app/src/main.rs"));
        assert!(!is_page_file("/work/app/html"));
    }

    /// A step's result as the connector gives it: text parts, the JSON after a notice line.
    fn connector_result(step: &str, text: &str) -> Value {
        json!({
            "type": "user",
            "message": { "content": [{ "type": "tool_result", "tool_use_id": step, "content": [{ "type": "text", "text": text }] }] },
            "tool_use_result": [{ "type": "text", "text": text }],
        })
    }

    #[test]
    fn the_artifacts_connector_is_told_apart_by_its_tools() {
        assert!(connector_publishes("mcp__claude-artifacts__publish_files"));
        assert!(connector_publishes("mcp__claude-artifacts__publish_version"));
        assert!(connector_publishes("mcp__claude-artifacts__edit_version"));
        assert!(!connector_publishes("mcp__claude-artifacts__get_artifact"));
        assert!(!connector_publishes("mcp__other__publish_files"));
        assert!(!connector_publishes("Artifact"));
        assert!(is_connector("mcp__claude-artifacts__list_files"));
        assert_eq!(connector_words("mcp__claude-artifacts__publish_files"), Some("Published an artifact"));
        assert_eq!(connector_words("mcp__claude-artifacts__read_file"), Some("Looked at an artifact"));
        assert_eq!(connector_words("mcp__claude-artifacts__list_artifacts"), Some("Looked through artifacts"));
        assert_eq!(connector_words("mcp__claude-artifacts__delete_artifact"), None);
    }

    #[test]
    fn a_republish_through_the_connector_takes_the_title_an_earlier_answer_gave() {
        // As in the user's thread: get_artifact names the canvas, publish_files does not.
        let looked = connector_result(
            "toolu_a",
            r#"<artifact-content-authored-by-others/>
{"slug":"a8b5a8a6-a037-406b-ade7-06350d9a36f2","title":"Ruddy UI Mocks","read":"owner"} and then words"#,
        );
        let (step, said) = connector_said(&looked).unwrap();
        assert_eq!(step, "toolu_a");
        assert_eq!(connector_page(&said), None, "reading makes no version");
        remember_title(&said);

        let republished = connector_result(
            "toolu_b",
            r#"{"appliedOver":"1796981474-b9d6","seq":216,"slug":"a8b5a8a6-a037-406b-ade7-06350d9a36f2","url":"https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5","version":"1796985971-2eb3"}"#,
        );
        let (step, said) = connector_said(&republished).unwrap();
        assert_eq!(step, "toolu_b");
        let (page, again) = connector_page(&said).unwrap();
        assert!(again);
        assert_eq!(
            page,
            Page::Artifact {
                url: "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5".into(),
                title: Some("Ruddy UI Mocks".into()),
                version: Some(216),
            }
        );
        // Not the built-in tool's kind of result, so the older reading finds nothing.
        assert!(published(&republished).is_none());
    }

    #[test]
    fn a_first_publish_through_the_connector_has_no_title_until_one_is_given() {
        let made = connector_result("toolu_c", r#"{"seq":1,"slug":"0b9c1e1e-0000-4000-8000-000000000001","url":"https://claude.ai/artifact/abcdefghijkmnopqrstuvw","version":"1-aa"}"#);
        let (_, said) = connector_said(&made).unwrap();
        let (page, again) = connector_page(&said).unwrap();
        assert!(!again);
        assert!(matches!(page, Page::Artifact { title: None, version: Some(1), .. }));
        // A failed step or one with no JSON says nothing.
        let mut failed = made.clone();
        failed["message"]["content"][0]["is_error"] = json!(true);
        assert!(connector_said(&failed).is_none());
        assert!(connector_said(&connector_result("toolu_d", "No artifact by that name.")).is_none());
    }

    #[test]
    fn a_link_to_another_board_moves_the_page_and_one_to_the_same_does_not() {
        let at = |text: &str| Url::parse(text).unwrap();
        let canvas = "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5";
        let board = at(&format!("{canvas}#artboard-TeamNoteWhole"));
        assert!(elsewhere_on(&at(canvas), &board));
        assert!(elsewhere_on(&at(&format!("{canvas}#artboard-PickReplyA")), &board));
        assert!(!elsewhere_on(&board, &board));
        // The page itself, or another artifact, is not a move within the page.
        assert!(!elsewhere_on(&board, &at(canvas)));
        assert!(!elsewhere_on(&board, &at("https://claude.ai/artifact/abcdefghijkmnopqrstuvw#artboard-TeamNoteWhole")));
    }
}
