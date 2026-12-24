//! What the app knows, and the worker threads that fetch it.
//!
//! A page asks `store.get(query)` on every frame and draws what's there. The first time, the answer
//! from the last run (kept on disk) shows at once while the server is asked for the current one.
//! Nothing here ever waits on the window's thread.

use crate::api::{Answer, Api, Error, Query, Result};
use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc},
    time::{Duration, Instant, SystemTime},
};

// ----- Settings kept on this PC -----

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(default)]
pub struct Config {
    pub server: String,
    pub server_name: String,
    pub token: String,
    pub user_id: String,
    pub user_name: String,
    pub device_id: String,
    pub quality: crate::rules::Quality,
    pub volume: f64,
    pub zoom: f32,
    pub skip_intros: bool,
    pub list_view: bool,
    pub sorts: HashMap<String, (crate::api::Sort, bool)>,
    /// Pictures chosen for libraries in the sidebar: library → title.
    pub covers: HashMap<String, String>,
    /// Shows big picture, not the desktop view.
    #[cfg(feature = "bigpicture")]
    pub big: bool,
}

pub fn dir(kind: &str) -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = env("ROLLBACK_HOME") {
        return d.join(kind);
    }
    if cfg!(windows) {
        return env("LOCALAPPDATA")
            .unwrap_or_else(std::env::temp_dir)
            .join(if cfg!(feature = "bigpicture") { "RollbackBigPicture" } else { "RollbackPC" })
            .join(kind);
    }
    let home = env("HOME").unwrap_or_else(std::env::temp_dir);
    let base = match kind {
        "config" => env("XDG_CONFIG_HOME").unwrap_or(home.join(".config")),
        _ => env("XDG_CACHE_HOME").unwrap_or(home.join(".cache")),
    };
    base.join(if cfg!(feature = "bigpicture") { "rollback-bigpicture" } else { "rollback-pc" })
}

impl Config {
    pub fn load() -> Config {
        let text = std::fs::read(dir("config").join("config.json")).unwrap_or_default();
        let mut c: Config = serde_json::from_slice(&text).unwrap_or(Config { volume: 100.0, zoom: 1.0, ..Default::default() });
        #[cfg(feature = "bigpicture")]
        if text.is_empty() {
            c = Config::beside_the_pc_app(c);
        }
        if c.device_id.is_empty() {
            // Each install is its own device to Jellyfin.
            let mut n = [0u64; 2];
            for x in &mut n {
                *x = std::hash::BuildHasher::build_hasher(&std::hash::RandomState::new()).finish();
            }
            c.device_id = format!("rollback-{:016x}{:016x}", n[0], n[1]);
            c.save();
        }
        c.zoom = if c.zoom > 0.0 { c.zoom.clamp(0.6, 1.8) } else { 1.0 };
        c
    }

    /// The first start of the build with big picture: it opens in it, and already knows the server
    /// the PC app next to it uses. Only that: signing in is its own, so removing either leaves the
    /// other as it was.
    #[cfg(feature = "bigpicture")]
    fn beside_the_pc_app(c: Config) -> Config {
        let file = dir("config").with_file_name("rollback-pc").join("config.json");
        let pc: Config = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Config { big: true, server: pc.server, user_name: pc.user_name, covers: pc.covers, ..c }
    }

    pub fn save(&self) {
        let d = dir("config");
        let _ = std::fs::create_dir_all(&d);
        let tmp = d.join("config.json.new");
        // It holds the sign-in key: only this user may read it. Written whole, then swapped in, so a
        // power cut never leaves half a file.
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        if let Ok(f) = o.open(&tmp)
            && serde_json::to_writer_pretty(f, self).is_ok()
        {
            let _ = std::fs::rename(tmp, d.join("config.json"));
        }
    }
}

// ----- Worker threads -----

type Job = Box<dyn FnOnce() + Send>;

pub struct Pool {
    queue: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
    newest_first: bool,
}

impl Pool {
    pub fn new(name: &str, threads: usize, newest_first: bool) -> Pool {
        let queue: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Default::default();
        for i in 0..threads {
            let q = queue.clone();
            let _ = std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || {
                loop {
                    let mut l = q.0.lock().unwrap();
                    let job = loop {
                        if let Some(j) = if newest_first { l.pop_back() } else { l.pop_front() } {
                            break j;
                        }
                        l = q.1.wait(l).unwrap();
                    };
                    drop(l);
                    // One bad picture or answer never takes a worker down with it.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            });
        }
        Pool { queue, newest_first }
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        self.queue.0.lock().unwrap().push_back(Box::new(job));
        self.queue.1.notify_one();
    }

    /// Forgets waiting work beyond `keep` (pictures scrolled past long ago). Newest-first only.
    pub fn trim(&self, keep: usize) -> usize {
        debug_assert!(self.newest_first);
        let mut l = self.queue.0.lock().unwrap();
        let drop = l.len().saturating_sub(keep);
        l.drain(..drop).count()
    }
}

// ----- Answers -----

#[derive(Default)]
pub struct Entry {
    pub data: Option<Arc<Answer>>,
    pub error: Option<Error>,
    pub loading: bool,
    at: Option<Instant>,
}

pub type Then = Box<dyn FnOnce(&mut crate::app::App) + Send>;

pub enum Msg {
    Answer(u64, Query, Result<Answer>, bool),
    Then(u64, Then),
}

pub struct Store {
    pub api: Arc<Api>,
    entries: HashMap<Query, Entry>,
    pool: Pool,
    tx: mpsc::Sender<Msg>,
    pub rx: mpsc::Receiver<Msg>,
    ctx: egui::Context,
    session: u64, // answers for someone who signed out meanwhile are dropped
}

/// How long an answer counts as current. Older ones still show, while they're being refreshed.
fn fresh_for(q: &Query) -> Duration {
    Duration::from_secs(match q {
        Query::Sessions => 15,
        Query::Tasks => 3,
        Query::Cover(_) | Query::Genres(_) | Query::ServerInfo => 3600,
        _ => 120,
    })
}

fn kept_on_disk(q: &Query) -> bool {
    !matches!(q, Query::Sessions | Query::Tasks | Query::Search(_) | Query::People(_) | Query::Library(_, 1..) | Query::ServerInfo)
}

pub fn cache_file(server: &str, user: &str, what: &str) -> PathBuf {
    let mut h = DefaultHasher::new();
    (server, user, what).hash(&mut h);
    dir("cache").join("data").join(format!("{:016x}", h.finish()))
}

impl Store {
    pub fn new(ctx: &egui::Context, api: Api) -> Store {
        let (tx, rx) = mpsc::channel();
        Store { api: Arc::new(api), entries: HashMap::new(), pool: Pool::new("data", 8, false), tx, rx, ctx: ctx.clone(), session: 0 }
    }

    pub fn ctx(&self) -> egui::Context {
        self.ctx.clone()
    }

    pub fn change_user(&mut self, api: Api) {
        self.api = Arc::new(api);
        self.entries.clear();
        self.session += 1;
    }

    /// The answer as far as it's known, asking for it when it isn't or when it has aged.
    pub fn get(&mut self, q: &Query) -> Option<Arc<Answer>> {
        let e = self.entries.entry(q.clone()).or_default();
        if !e.loading && e.at.is_none_or(|t| t.elapsed() > fresh_for(q)) {
            e.loading = true;
            let (data, api, tx, ctx, q, session) = (e.data.is_some(), self.api.clone(), self.tx.clone(), self.ctx.clone(), q.clone(), self.session);
            self.pool.run(move || {
                let file = cache_file(&api.server, &api.user_id, &api.paths(&q)[0]);
                let disk = kept_on_disk(&q);
                if disk
                    && !data
                    && let Ok(b) = std::fs::read(&file)
                    && let Ok(v) = serde_json::from_slice(&b)
                {
                    let _ = tx.send(Msg::Answer(session, q.clone(), Ok(Api::read(v)), false));
                    ctx.request_repaint();
                }
                let a = api.ask(&q);
                if disk && let Ok(a) = &a {
                    let _ = std::fs::create_dir_all(file.parent().unwrap());
                    let _ = std::fs::write(&file, serde_json::to_vec(&a.raw).unwrap_or_default());
                }
                let _ = tx.send(Msg::Answer(session, q, a, true));
                ctx.request_repaint();
            });
        }
        e.data.clone()
    }

    pub fn first(&mut self, q: &Query) -> Option<crate::model::Item> {
        self.get(q)?.items.first().cloned()
    }

    pub fn error(&self, q: &Query) -> Option<&Error> {
        self.entries.get(q).filter(|e| e.data.is_none()).and_then(|e| e.error.as_ref())
    }

    /// Takes an answer in. Returns the action to run when it was one.
    pub fn take(&mut self, m: Msg) -> Option<Then> {
        match m {
            Msg::Then(s, f) => (s == self.session).then_some(f),
            Msg::Answer(s, q, r, last) => {
                if s == self.session {
                    let e = self.entries.entry(q).or_default();
                    if last {
                        e.loading = false;
                        e.at = Some(Instant::now());
                    }
                    match r {
                        Ok(a) => (e.data, e.error) = (Some(Arc::new(a)), None),
                        // What's on screen stays; the error only shows where there's nothing else.
                        Err(x) => e.error = Some(x),
                    }
                }
                None
            }
        }
    }

    /// Something changed: everything is asked again when next shown (and shows meanwhile).
    pub fn refresh(&mut self) {
        for (q, e) in &mut self.entries {
            if !matches!(q, Query::Cover(_) | Query::Genres(_)) {
                e.at = None;
            }
        }
        self.ctx.request_repaint();
    }

    /// Changes what's shown about one item right away, before the server has confirmed it.
    pub fn patch(&mut self, id: &str, change: impl Fn(&mut crate::model::Item)) {
        for e in self.entries.values_mut() {
            if let Some(d) = &mut e.data
                && d.items.iter().any(|i| i.id == id)
            {
                Arc::make_mut(d).items.iter_mut().filter(|i| i.id == id).for_each(&change);
            }
        }
    }

    /// Runs `work` on a worker thread, then what it returns on the window's.
    pub fn run(&self, work: impl FnOnce(&Api) -> Then + Send + 'static) {
        let (api, tx, ctx, s) = (self.api.clone(), self.tx.clone(), self.ctx.clone(), self.session);
        self.pool.run(move || {
            let then = work(&api);
            let _ = tx.send(Msg::Then(s, then));
            ctx.request_repaint();
        });
    }
}

/// Keeps the caches in bounds: the files used longest ago go first.
pub fn tidy_cache(folder: &Path, max_bytes: u64) {
    let Ok(all) = std::fs::read_dir(folder) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = all
        .flatten()
        .filter_map(|f| {
            let m = f.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), f.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max_bytes {
        return;
    }
    files.sort();
    for (_, size, path) in files {
        if total <= max_bytes / 4 * 3 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_error_never_replaces_what_is_on_screen() {
        let mut s = Store::new(&egui::Context::default(), Api::new("http://x", "d"));
        s.take(Msg::Answer(0, Query::Views, Ok(Api::read(json!([{"Id": "1"}]))), false));
        s.take(Msg::Answer(0, Query::Views, Err(Error::Unreachable), true));
        assert_eq!(s.entries[&Query::Views].data.as_ref().unwrap().items.len(), 1);
        assert!(s.error(&Query::Views).is_none());
        // Someone else's late answer is dropped.
        s.take(Msg::Answer(7, Query::Resume, Ok(Answer::default()), true));
        assert!(!s.entries.contains_key(&Query::Resume));
    }

    #[test]
    fn a_change_shows_everywhere_at_once() {
        let mut s = Store::new(&egui::Context::default(), Api::new("http://x", "d"));
        for q in [Query::Resume, Query::Item("1".into())] {
            s.take(Msg::Answer(0, q, Ok(Api::read(json!([{"Id": "1"}, {"Id": "2"}]))), true));
        }
        s.patch("1", |i| i.played = true);
        assert!(s.entries.values().all(|e| e.data.as_ref().unwrap().items[0].played && !e.data.as_ref().unwrap().items[1].played));
    }

    #[test]
    fn the_cache_drops_the_oldest_files() {
        let d = std::env::temp_dir().join(format!("rollback-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..10u64 {
            let p = d.join(i.to_string());
            std::fs::write(&p, [0u8; 100]).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(i)).unwrap();
        }
        tidy_cache(&d, 800);
        assert!(!d.join("0").exists() && d.join("9").exists());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 6);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_worker_survives_a_crash_in_one_job() {
        let p = Pool::new("t", 1, false);
        let (tx, rx) = mpsc::channel();
        p.run(|| panic!("a broken picture (expected in this test)"));
        p.run(move || tx.send(1).unwrap());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(1));
    }
}
