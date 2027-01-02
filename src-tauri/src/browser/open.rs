//! The hidden browsers that are open now: which thread each belongs to, what it holds in memory
//! and whether it is used, for the sidebar and for Settings, where the user can close them.
//!
//! A browser nobody uses is closed, as a hidden one is easily forgotten: one page holds 200 to
//! 400 MB, and a page that moves keeps a processor busy with nobody looking. Closing loses
//! little, because the agent's next step opens it again at the same page, still signed in.
//! `keeper.cjs` does both, inside the browser's server. The two talk through small files in
//! `browser/ctl/<thread>/`: `<pid>.json` is what the server says of its browser, and `<pid>.ask`
//! is Ruddy asking for it to be closed.
//!
//! - One that takes a step, or that waits for the user's yes to one, is left alone.
//! - One whose thread has finished its turn is closed at once: the agent's process can stay long
//!   after that, for work in the background or for the phone.
//! - Any other is closed once it has not been used for the time set in Settings, four hours
//!   unless set. A download is waited for.
//! - With the time set to Never, Ruddy closes none by itself: not after a turn, and not one whose
//!   thread was deleted. It stays until the user closes it, or the agent's process ends.

use super::{address, cut, is_ours, setting, Browser};
use crate::model::{now_ms, ApprovalState, BackgroundState, Item, Status, Thread};
use crate::sys::{self, RealPath};
use crate::{links, strays, AppState};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The folder, in the browser's, where the servers and Ruddy leave each other word.
pub(super) const CTL: &str = "ctl";
/// What the time set in Settings is kept under, in the browser's settings (`super::SETTINGS`).
const CLOSE_AFTER: &str = "closeAfter";
/// Set as the time, it has no browser closed by itself.
const NEVER: u64 = 0;
/// The times Settings offers, in seconds.
const TIMES: [u64; 5] = [3600, 7200, 14_400, 43_200, NEVER];
const USUAL: u64 = 14_400;

/// How often the browsers are looked at, and how often while one is closing.
const LOOK: Duration = Duration::from_secs(2);
const QUICK: Duration = Duration::from_millis(250);
/// How often a browser is weighed, and how often one nobody uses is asked to close: it may have
/// a download or a filled-in form to see to first.
const WEIGH: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_secs(30);
/// A close that is not done after this long will not be: Chrome is ended by then.
const CLOSING: Duration = Duration::from_secs(20);

/// Used less than this long ago, a browser counts as in use: agents think between steps.
const RECENT: u64 = 60_000;
/// How long after a turn its browser stays, should the next turn follow at once.
const OVER: u64 = 10_000;
/// How long a form the agent typed into keeps a browser open.
const FORM: u64 = 3_600_000;

/// How many pages are opened at once, whatever is asked.
const MOST: usize = 50;
/// A longer address is listed, but not opened: it is a page written out, or somebody's trick.
const LONGEST: usize = 16 * 1024;

/// What a run's server says of its browser (`keeper.cjs`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Told {
    pid: u32,
    open: bool,
    /// A step is under way.
    busy: bool,
    closing: bool,
    /// The page the agent is on.
    url: Option<String>,
    /// The other pages it has open.
    tabs: Vec<String>,
    /// When the last step ended, in ms.
    used: u64,
    /// Why it stayed open when it was last asked to close for not being used: "text" or "download".
    held: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Doing {
    Unused,
    /// The agent asks the user for leave to do something in it.
    Waiting,
    /// Between two steps.
    Used,
    /// In the middle of a step.
    Step,
}

/// A browser that is open, as the window lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// `<thread>/<pid of its server>`.
    pub id: String,
    pub thread_id: String,
    /// The thread's title, or what Ruddy called it when it asked for it.
    pub name: String,
    pub agent: String,
    /// The page it is on, as it is shown.
    pub address: Option<String>,
    /// The same whole, to open or copy. Only where it opens in the user's own browser.
    pub url: Option<String>,
    /// The other pages it has open, those that open in the user's own browser.
    pub tabs: Vec<Tab>,
    /// What closing it gives back, where the system says.
    pub mb: Option<u64>,
    pub doing: Doing,
    pub closing: bool,
    pub used: u64,
    pub held: Option<String>,
}

/// One more page in the same browser.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tab {
    pub url: String,
    pub address: String,
}

/// What came of opening one page for the user.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PageOpened {
    pub url: String,
    /// "browser"; for a file "app", or "finder" where opening it would run it.
    pub how: Option<&'static str>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    /// Those not used for longest first, those in use last.
    pub browsers: Vec<Row>,
    /// After how many seconds one that is not used is closed. 0 is never.
    pub close_after: u64,
}

impl Default for List {
    /// Before the browser's folder is known. Not 0, which would say Never.
    fn default() -> Self {
        List { browsers: Vec::new(), close_after: USUAL }
    }
}

/// What is known of the open browsers between two looks.
#[derive(Default)]
pub struct Open {
    book: Mutex<Book>,
    /// Woken to look now, not at the next turn.
    wake: Condvar,
}

#[derive(Default)]
struct Book {
    list: List,
    weighed: HashMap<String, (Instant, Option<u64>)>,
    /// When each was last asked to close, and whether it was the user who asked.
    asked: HashMap<String, (Instant, bool)>,
}

/// What the rules need to know of the thread a browser belongs to.
struct Owner {
    name: String,
    agent: String,
    /// Its turn is under way, or a helper it left in the background works on.
    live: bool,
    /// It asks the user about a step in the browser.
    waits: bool,
    active: u64,
}

impl Owner {
    fn of(thread: &Thread) -> Self {
        let helper = |item: &Item| matches!(item, Item::Background { command: None, state: BackgroundState::Running, .. });
        let asks = |item: &Item| matches!(item, Item::Approval { tool, state: ApprovalState::Pending, .. } if is_ours(tool));
        Owner {
            name: thread.asked.as_ref().map(|asked| asked.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| thread.title.clone()),
            agent: thread.agent.clone(),
            live: matches!(thread.status, Status::Working | Status::Waiting) || thread.items.iter().any(helper),
            waits: thread.status == Status::Waiting && thread.items.iter().any(asks),
            active: thread.last_active_at,
        }
    }
}

/// Why Ruddy closes a browser, in the words `keeper.cjs` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    User,
    /// Its thread's turn is over.
    Over,
    Idle,
    /// Not used for so long that a filled-in form no longer keeps it.
    Hour,
}

impl Why {
    fn word(self) -> &'static str {
        match self {
            Why::User => "user",
            Why::Over => "over",
            Why::Idle => "idle",
            Why::Hour => "hour",
        }
    }
}

/// Whether a browser closes now, and why. `after` is the time set in Settings, in seconds. With
/// Never none does, whatever became of its thread.
fn due(told: &Told, owner: Option<&Owner>, after: u64, now: u64) -> Option<Why> {
    if after == NEVER || told.busy || told.closing || owner.is_some_and(|owner| owner.waits) {
        return None;
    }
    let unused = now.saturating_sub(told.used);
    let since_turn = now.saturating_sub(told.used.max(owner.map_or(0, |owner| owner.active)));
    if !owner.is_some_and(|owner| owner.live) && since_turn >= OVER {
        return Some(Why::Over);
    }
    let after = after * 1000;
    match unused {
        _ if unused >= after.max(FORM) => Some(Why::Hour),
        _ if unused >= after => Some(Why::Idle),
        _ => None,
    }
}

fn doing(told: &Told, owner: Option<&Owner>, now: u64) -> Doing {
    let (live, waits) = owner.map_or((false, false), |owner| (owner.live, owner.waits));
    if told.busy {
        Doing::Step
    } else if waits {
        Doing::Waiting
    } else if live && now.saturating_sub(told.used) < RECENT {
        Doing::Used
    } else {
        Doing::Unused
    }
}

/// The address, if it is one the user's own browser can open: of the web, or of a file. Whole or
/// not at all, as an address that is cut opens another page.
fn openable(url: &str) -> Option<String> {
    // The system is handed the text, not what is read from it here: the two must not differ.
    let plain = url.len() <= LONGEST && !url.contains(|c: char| c.is_whitespace() || c.is_control());
    let read = tauri::Url::parse(url).ok().filter(|_| plain)?;
    matches!(read.scheme(), "http" | "https" | "file").then(|| url.to_string())
}

/// How an address is shown: shortly, and without the name and password one may have in it.
fn shown(url: &str) -> String {
    let bare = tauri::Url::parse(url).ok().filter(|read| !read.username().is_empty() || read.password().is_some());
    let bare = bare.and_then(|mut read| {
        read.set_username("").ok()?;
        read.set_password(None).ok()?;
        Some(read.to_string())
    });
    cut(&address(bare.as_deref().unwrap_or(url)), 200)
}

/// The path of a `file:` address, links followed or not. None for a file on another computer:
/// on Windows only looking for it there would sign the user in to that computer.
fn path_of(url: &str) -> Option<PathBuf> {
    let read = tauri::Url::parse(url).ok().filter(|read| read.scheme() == "file" && !read.has_host())?;
    read.to_file_path().ok()
}

/// What every server in `ctl` says of its browser, with the thread it belongs to.
fn told(ctl: &Path) -> Vec<(String, Told)> {
    let folders = fs::read_dir(ctl).into_iter().flatten().flatten();
    let mut found = Vec::new();
    for folder in folders {
        let thread = folder.file_name().to_string_lossy().into_owned();
        for file in fs::read_dir(folder.path()).into_iter().flatten().flatten().map(|entry| entry.path()) {
            if file.extension().is_some_and(|ending| ending == "json") {
                let said = fs::read(&file).ok().and_then(|text| serde_json::from_slice::<Told>(&text).ok());
                found.extend(said.filter(|said| said.pid > 1).map(|said| (thread.clone(), said)));
            }
        }
        // Goes once the thread's last server has: a folder with something in it stays.
        let _ = fs::remove_dir(folder.path());
    }
    found
}

/// Asks a server to close its browser.
fn ask(ctl: &Path, id: &str, why: Why) -> std::io::Result<()> {
    let file = ctl.join(format!("{id}.ask"));
    // Moved into place, so the server never reads half of it.
    let part = ctl.join(format!("{id}.ask.part"));
    fs::write(&part, why.word())?;
    fs::rename(&part, &file)
}

/// The time kept in the browser's folder, or the usual one.
fn kept(dir: &Path) -> u64 {
    setting(dir, CLOSE_AFTER).as_u64().filter(|seconds| TIMES.contains(seconds)).unwrap_or(USUAL)
}

impl Browser {
    /// The browser's folder, once it is known.
    fn dir(&self) -> Option<PathBuf> {
        Some(self.inner.lock().unwrap().dir.clone()).filter(|dir| !dir.as_os_str().is_empty())
    }

    /// The browsers that were open at the last look, with the time as it is kept now: it may have
    /// been set since.
    pub fn list(&self) -> List {
        let mut list = self.open.book.lock().unwrap().list.clone();
        if let Some(dir) = self.dir() {
            list.close_after = kept(&dir);
        }
        list
    }

    /// Closes one for the user: now, or after the step it is taking.
    pub fn close(&self, id: &str) -> Result<(), String> {
        let dir = self.dir().ok_or("The browser’s folder is not known yet.")?;
        let mut book = self.open.book.lock().unwrap();
        // Only one that is listed, so no other file is ever written. Gone already is closed.
        let Some(row) = book.list.browsers.iter_mut().find(|row| row.id == id) else { return Ok(()) };
        row.closing = true;
        ask(&dir.join(CTL), id, Why::User).map_err(|err| format!("Could not close the browser: {err}"))?;
        book.asked.insert(id.to_string(), (Instant::now(), true));
        drop(book);
        self.open.wake.notify_all();
        Ok(())
    }

    /// Keeps after how long a browser that is not used is closed. 0 is never.
    pub fn close_after(&self, seconds: u64) -> Result<(), String> {
        if !TIMES.contains(&seconds) {
            return Err("Ruddy does not know that time.".into());
        }
        self.keep(CLOSE_AFTER, json!(seconds))?;
        self.open.wake.notify_all();
        Ok(())
    }

    /// Looks at every browser: closes those that are due, and lists the rest. `owner` finds the
    /// thread a browser belongs to.
    fn look(&self, owner: impl Fn(&[String]) -> HashMap<String, Owner>, now: u64) -> List {
        let Some(dir) = self.dir() else { return List::default() };
        let ctl = dir.join(CTL);
        let after = kept(&dir);
        let (there, gone): (Vec<_>, Vec<_>) = told(&ctl).into_iter().partition(|(_, told)| strays::alive(told.pid));
        // A server that was killed could not take its browser along, nor its file.
        if !gone.is_empty() {
            let servers: Vec<u32> = gone.iter().filter(|(_, told)| told.open).map(|(_, told)| told.pid).collect();
            if !servers.is_empty() {
                strays::end_left_browsers(&servers);
            }
            for (thread, told) in gone {
                for ending in ["json", "json.part", "ask", "ask.part"] {
                    let _ = fs::remove_file(ctl.join(&thread).join(format!("{}.{ending}", told.pid)));
                }
            }
        }
        let open: Vec<_> = there.into_iter().filter(|(_, told)| told.open).collect();
        let threads: Vec<String> = open.iter().map(|(thread, _)| thread.clone()).collect();
        let owners = if open.is_empty() { HashMap::new() } else { owner(&threads) };
        // The files among the pages, looked up before the book is taken: a disk can be slow.
        let files = |told: &Told| -> Vec<PathBuf> { told.url.iter().chain(&told.tabs).filter_map(|url| path_of(url)?.real_path().ok()).collect() };
        let open: Vec<_> = open.into_iter().map(|(thread, told)| (thread, files(&told), told)).collect();

        let mut book = self.open.book.lock().unwrap();
        let mut rows = Vec::new();
        for (thread, files, told) in open {
            let id = format!("{thread}/{}", told.pid);
            let weighed = book.weighed.get(&id).filter(|(at, _)| at.elapsed() < WEIGH).copied();
            let weighed = weighed.unwrap_or_else(|| (Instant::now(), strays::weigh_below(told.pid)));
            book.weighed.insert(id.clone(), weighed);
            // Nothing runs below the server: its browser has just gone, or the id is another program's now.
            let Some(bytes) = weighed.1 else { continue };
            let owner = owners.get(&thread);
            let asked = book.asked.get(&id).copied();
            let by_user = asked.is_some_and(|(at, user)| user && at.elapsed() < CLOSING);
            if let Some(why) = due(&told, owner, after, now).filter(|_| !by_user && asked.is_none_or(|(at, _)| at.elapsed() >= AGAIN)) {
                if ask(&ctl, &id, why).is_ok() {
                    book.asked.insert(id.clone(), (Instant::now(), false));
                }
            }
            // Only a file that was listed is opened (`open_page`).
            files.iter().for_each(|file| links::remember(file));
            rows.push(Row {
                name: owner.map_or_else(|| "A thread that is gone".into(), |owner| owner.name.clone()),
                agent: owner.map(|owner| owner.agent.clone()).unwrap_or_default(),
                address: told.url.as_deref().map(shown),
                url: told.url.as_deref().and_then(openable),
                tabs: told.tabs.iter().filter_map(|url| Some(Tab { url: openable(url)?, address: shown(url) })).collect(),
                mb: (bytes > 0).then_some(bytes / (1024 * 1024)),
                doing: doing(&told, owner, now),
                closing: told.closing || by_user,
                used: told.used,
                held: told.held.filter(|_| !told.busy),
                thread_id: thread,
                id,
            });
        }
        rows.sort_by(|a, b| (a.doing, a.used, &a.id).cmp(&(b.doing, b.used, &b.id)));
        let listed = |id: &String| rows.iter().any(|row| row.id == *id);
        book.weighed.retain(|id, _| listed(id));
        book.asked.retain(|id, _| listed(id));
        book.list = List { browsers: rows, close_after: after };
        book.list.clone()
    }
}

/// One look, told to the window when something changed. Says whether a browser is closing.
fn tick<R: Runtime>(app: &AppHandle<R>, before: &mut Option<List>) -> bool {
    let state = app.state::<AppState>();
    let owners = |ids: &[String]| {
        let store = state.store.lock().unwrap();
        store.data.threads.iter().filter(|thread| ids.contains(&thread.id)).map(|thread| (thread.id.clone(), Owner::of(thread))).collect()
    };
    let list = state.browser.look(owners, now_ms());
    let closing = list.browsers.iter().any(|row| row.closing);
    if before.as_ref() != Some(&list) {
        let _ = app.emit("ruddy:browsers", &list);
        *before = Some(list);
    }
    closing
}

/// Looks after the open browsers for as long as Ruddy runs.
pub(super) fn watch<R: Runtime>(app: AppHandle<R>) {
    thread::spawn(move || {
        let mut before = None;
        loop {
            let rest = if tick(&app, &mut before) { QUICK } else { LOOK };
            let state = app.state::<AppState>();
            let open = &state.browser.open;
            let _ = open.wake.wait_timeout(open.book.lock().unwrap(), rest);
        }
    });
}

/// The hidden browsers that are open, and after how long one that is not used is closed.
#[tauri::command]
pub fn open_browsers(state: tauri::State<AppState>) -> List {
    state.browser.list()
}

/// Closes one of them for the user.
#[tauri::command]
pub fn close_browser(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.browser.close(&id)
}

/// Sets after how many seconds one that is not used is closed. 0 is never.
#[tauri::command]
pub fn close_browsers_after(state: tauri::State<AppState>, seconds: u64) -> Result<(), String> {
    state.browser.close_after(seconds)
}

/// How one page is opened.
#[derive(Debug, PartialEq)]
enum Way<'a> {
    /// In the user's own browser.
    Browser(&'a str),
    /// A file, in the app that opens it.
    App(&'a Path),
    /// A file that would run, or that no app opens: only shown in its folder.
    Finder(&'a Path),
}

/// Opens one page, if it is of the web or a file that was listed. Says how it was opened.
fn open_page(url: &str, open: &mut impl FnMut(Way) -> Result<(), String>) -> Result<&'static str, String> {
    let url = openable(url).ok_or("Only web pages and files open in your browser.")?;
    if !url.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:")) {
        return open(Way::Browser(&url)).map(|()| "browser");
    }
    let path = path_of(&url).ok_or("Only files on this computer are opened.")?;
    let path = path.real_path().map_err(|_| format!("{} is no longer there.", links::name_of(&path)))?;
    if !links::is_known(&path) {
        return Err(format!("{} is not open in an agent’s browser.", links::name_of(&path)));
    }
    if links::app_for(&path)?.0.opens {
        open(Way::App(&path)).map(|()| "app")
    } else {
        open(Way::Finder(&path)).map(|()| "finder")
    }
}

/// Opens the pages one after the other. One that fails does not stop the rest, and each has its answer.
fn open_each(urls: Vec<String>, mut open: impl FnMut(Way) -> Result<(), String>) -> Vec<PageOpened> {
    let one = |(at, url): (usize, String)| {
        let opened = if at < MOST { open_page(&url, &mut open) } else { Err(format!("Only {MOST} pages are opened at once.")) };
        let (how, error) = match opened {
            Ok(how) => (Some(how), None),
            Err(error) => (None, Some(error)),
        };
        PageOpened { url, how, error }
    };
    urls.into_iter().enumerate().map(one).collect()
}

/// Opens pages the agents have open in the user's own browser, and says for each what came of it.
/// They come as addresses, not as which browsers: the user opens the page they saw, even where the
/// agent has gone on to another since. In one call for all: Ruddy is behind the browser once the
/// first is open, and a window that is not seen runs its timers late.
#[tauri::command(async)]
pub fn open_pages<R: Runtime>(app: AppHandle<R>, urls: Vec<String>) -> Vec<PageOpened> {
    use tauri_plugin_opener::OpenerExt;
    open_each(urls, |way| match way {
        Way::Browser(url) => sys::open_url(url).map_err(|_| "Could not open it in your browser.".into()),
        Way::App(path) => app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|err| format!("Could not open {}: {err}", links::name_of(path))),
        Way::Finder(path) => app.opener().reveal_item_in_dir(path).map_err(|err| format!("Could not show {} in {}: {err}", links::name_of(path), sys::FILES)),
    })
}

#[cfg(test)]
mod tests;
