//! Playing: the queue, what the server hears about it, and the controls over the picture.
//! Which version plays, and how the picture is made, is decided in rules.rs.

#[cfg(feature = "bigpicture")]
#[path = "big/player.rs"]
pub mod big;

use crate::{
    api::Playable,
    app::{App, Page},
    images::Pic,
    model::{Item, Kind, audio_name, clock, codec_name, language_name},
    mpv::{Display, GetProc, Happened, Mpv},
    pages::How,
    rules::{self, Quality},
    store::Config,
    ui::*,
};
use egui::{Align2, Color32, Key, Modifiers, Rect, Sense, Shape, Ui, pos2, vec2};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    /// Asking the server, opening the file.
    Opening,
    Playing,
}

pub struct Player {
    mpv: Option<Arc<Mutex<Mpv>>>,
    get_proc: Option<GetProc>,
    display: Display,
    queue: Vec<Item>,
    at: usize,
    stage: Stage,
    source: Playable,
    /// Goes to mpv as soon as it can draw.
    to_open: Option<String>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    /// Counts openings: an answer for an earlier one is dropped.
    opening: u64,
    start_at: f64,
    position: f64,
    /// When `position` was read: a window nobody sees isn't asked for a while.
    seen: Instant,
    /// Where the connection was last taken for cut.
    cut: Option<f64>,
    length: f64,
    paused: bool,
    waiting_for_data: bool,
    pub volume: f64,
    muted: bool,
    pub raised: bool,
    speed: f64,
    dv_works: bool,
    reported: Option<Instant>,
    shown: f64,            // when the controls were last wanted
    dragging: Option<f64>, // where the timeline is being dragged to
    next_dismissed: bool,
    awake: Option<Awake>,
    skipped: Option<f64>,
}

/// The system's display as mpv wants it.
fn display_of(cc: &eframe::CreationContext) -> Display {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    match cc.display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Wayland(w)) => Display::Wayland(w.display.as_ptr() as usize),
        Ok(RawDisplayHandle::Xlib(x)) => x.display.map(|d| Display::X11(d.as_ptr() as usize)).unwrap_or(Display::None),
        _ => Display::None,
    }
}

impl Player {
    pub fn new(cc: &eframe::CreationContext, config: &Config) -> Player {
        Player {
            get_proc: cc.get_proc_address.clone().map(|f| Arc::new(move |s: &std::ffi::CStr| f(s)) as GetProc),
            display: display_of(cc),
            mpv: None,
            queue: vec![],
            at: 0,
            stage: Stage::Idle,
            source: Playable::default(),
            to_open: None,
            audio: None,
            subtitle: None,
            opening: 0,
            start_at: 0.0,
            position: 0.0,
            seen: Instant::now(),
            cut: None,
            length: 0.0,
            paused: false,
            waiting_for_data: false,
            volume: config.volume,
            muted: false,
            raised: false,
            speed: 1.0,
            dv_works: true,
            reported: None,
            shown: 0.0,
            dragging: None,
            next_dismissed: false,
            awake: None,
            skipped: None,
        }
    }

    pub fn active(&self) -> bool {
        !matches!(self.stage, Stage::Idle)
    }
    fn now(&self) -> Option<&Item> {
        self.queue.get(self.at)
    }
    fn next(&self) -> Option<&Item> {
        self.queue.get(self.at + 1)
    }
    pub fn covers_window(&self) -> bool {
        self.active() && self.now().is_some_and(|i| i.kind != Kind::Audio)
    }
    pub fn is_playing(&self, id: &str) -> bool {
        self.active() && self.now().is_some_and(|i| i.id == id)
    }
    /// What's lined up while nothing plays.
    pub fn waiting(&self) -> usize {
        self.queue.len().saturating_sub(self.at)
    }
    fn mpv<T>(&self, f: impl FnOnce(&Mpv) -> T) -> Option<T> {
        self.mpv.as_ref().map(|m| f(&m.lock().unwrap()))
    }
}

impl App {
    // ----- Starting -----

    pub fn play(&mut self, i: &Item, shuffle: bool) {
        let i = i.clone();
        let place = i.position;
        self.store.run(move |api| {
            let r = api.queue_for(&i, shuffle);
            Box::new(move |app: &mut App| match r {
                Ok((mut q, at)) => {
                    // From where it was asked: "Play from the start" says 0.
                    if q[at].id == i.id {
                        q[at].position = place;
                    }
                    app.start(q, at)
                }
                Err(e) => app.say(e.to_string()),
            })
        });
    }

    pub fn play_album(&mut self, album: &Item, n: usize) {
        let album = album.clone();
        self.store.run(move |api| {
            let r = api.queue_for(&album, false);
            Box::new(move |app: &mut App| match r {
                Ok((q, _)) => {
                    let n = n.min(q.len() - 1);
                    app.start(q, n)
                }
                Err(e) => app.say(e.to_string()),
            })
        });
    }

    pub fn play_list(&mut self, items: Vec<Item>, how: How) {
        self.store.run(move |api| {
            let mut list = api.flatten(items);
            if how == How::Shuffle {
                crate::api::shuffle_items(&mut list);
            }
            Box::new(move |app: &mut App| match how {
                _ if list.is_empty() => app.say("There's nothing to play here."),
                How::Queue => app.enqueue(list, false),
                _ => app.start(list, 0),
            })
        });
    }

    pub fn queue(&mut self, i: &Item, next: bool) {
        let i = i.clone();
        self.store.run(move |api| {
            // One episode is one episode here, not the ones after it too.
            let r = if i.is_playable() { Ok(vec![i]) } else { api.queue_for(&i, false).map(|q| q.0) };
            Box::new(move |app: &mut App| match r {
                Ok(l) => app.enqueue(l, next),
                Err(e) => app.say(e.to_string()),
            })
        });
    }

    fn enqueue(&mut self, list: Vec<Item>, next: bool) {
        self.say(format!("{} added to the queue", if list.len() == 1 { list[0].name.clone() } else { format!("{} titles", list.len()) }));
        let p = &mut self.player;
        let at = if !next {
            p.queue.len()
        } else if p.active() {
            p.at + 1
        } else {
            p.at
        };
        let at = at.min(p.queue.len());
        p.queue.splice(at..at, list);
    }

    pub fn play_queue_now(&mut self) {
        let (q, at) = (std::mem::take(&mut self.player.queue), self.player.at);
        self.start(q, at);
    }

    fn start(&mut self, queue: Vec<Item>, at: usize) {
        self.finish_current();
        self.player.queue = queue;
        self.player.at = at;
        self.player.speed = 1.0;
        self.player.cut = None;
        let i = &self.player.queue[at];
        self.player.start_at = rules::resume_at(i.position, i.runtime);
        self.open(None, None, None);
    }

    fn jump(&mut self, to: usize) {
        if to < self.player.queue.len() {
            self.finish_current();
            self.player.at = to;
            self.player.cut = None;
            let i = &self.player.queue[to];
            self.player.start_at = if i.kind == Kind::Audio { 0.0 } else { rules::resume_at(i.position, i.runtime) };
            self.open(None, None, None);
        }
    }

    /// Opens the current title. `server`: None lets the rules decide which version.
    fn open(&mut self, server: Option<bool>, audio: Option<i64>, subtitle: Option<i64>) {
        let Some(item) = self.player.now().cloned() else { return self.stop_playing() };
        let p = &mut self.player;
        p.opening += 1;
        p.to_open = None;
        p.stage = Stage::Opening;
        (p.position, p.length, p.reported, p.next_dismissed, p.skipped) = (p.start_at, item.runtime, None, false, None);
        p.seen = Instant::now();
        p.dragging = None;
        p.waiting_for_data = true;
        p.paused = false;
        let (opening, dv_works, quality) = (p.opening, p.dv_works, self.config.quality);
        let (engine, get_proc, display, volume) = (p.mpv.clone(), p.get_proc.clone(), p.display, p.volume);
        let ctx = self.store.ctx();
        self.store.run(move |api| {
            // An item from a list may not carry its streams: the rules need them.
            let item = if item.streams.is_empty() && item.kind != Kind::Audio {
                api.ask(&crate::api::Query::Item(item.id.clone())).ok().and_then(|a| a.items.into_iter().next()).unwrap_or(item)
            } else {
                item
            };
            let server = server.unwrap_or_else(|| rules::starts_with_server(&item, quality, dv_works));
            let source = api.playable(&item, server, audio, subtitle);
            let engine = match (engine, get_proc) {
                (Some(e), _) => Ok(e),
                (None, Some(g)) => Mpv::new(&ctx, g, display, &options(volume)).map(|m| Arc::new(Mutex::new(m))),
                _ => Err("This window can't show video (no OpenGL).".to_owned()),
            };
            Box::new(move |app: &mut App| {
                if app.player.opening != opening || !app.player.active() {
                    if let Ok(e) = engine {
                        app.player.mpv.get_or_insert(e);
                    }
                    return;
                }
                match (source, engine) {
                    (Ok(s), Ok(e)) => {
                        app.player.mpv = Some(e);
                        app.load(s);
                    }
                    (Err(e), _) => app.fail(e.to_string()),
                    (_, Err(e)) => app.fail(e),
                }
            })
        });
    }

    fn load(&mut self, s: Playable) {
        let auth = format!("Authorization: {}", self.images.api.authorization());
        let is_audio = self.player.now().is_some_and(|i| i.kind == Kind::Audio);
        let p = &mut self.player;
        (p.audio, p.subtitle) = (s.audio, s.subtitle);
        let track = |i: Option<i64>| i.and_then(|i| rules::mpv_track(&s.streams, i)).map(|n| n.to_string());
        let (hwdec, filter) = rules::picture(&s.streams, s.server_version);
        p.mpv(|m| {
            m.set("hwdec", hwdec);
            m.set("vf", filter);
            m.set("vid", if is_audio { "no" } else { "auto" });
            m.set("start", &format!("{:.1}", p.start_at));
            m.set("aid", &if s.server_version { "auto".into() } else { track(s.audio).unwrap_or("auto".into()) });
            m.set("sid", &if s.server_version { "no".into() } else { track(s.subtitle).unwrap_or("no".into()) });
            m.set("speed", &p.speed.to_string());
            m.set("pause", "no");
            // Sent as a header, on its own (the list form would cut it at its commas).
            m.command(&["change-list", "http-header-fields", "clr", ""]);
            m.command(&["change-list", "http-header-fields", "append", &auth]);
        });
        p.to_open = Some(s.url.clone());
        p.source = s;
        if p.awake.is_none() && !is_audio {
            p.awake = Some(Awake::new());
        }
    }

    fn fail(&mut self, why: String) {
        self.player.stage = Stage::Idle;
        self.player.awake = None;
        self.player.queue.clear();
        self.player.at = 0;
        self.dialog = Some(crate::app::Dialog::Error(why));
    }

    // ----- Ending -----

    fn report(&mut self, what: &'static str) {
        let p = &mut self.player;
        p.reported = Some(Instant::now());
        let Some(id) = p.now().map(|i| i.id.clone()) else { return };
        let (s, position, paused, a, t) = (p.source.clone(), p.position, p.paused, p.audio, p.subtitle);
        let last = what == "/Stopped";
        self.store.run(move |api| {
            let _ = api.report(what, &id, &s, position, paused, a, t);
            Box::new(move |app: &mut App| {
                if last {
                    app.store.refresh(); // Continue watching, ticks, next episodes
                }
            })
        });
    }

    /// Tells the server where the current title was left, and shows that at once.
    fn finish_current(&mut self) {
        if !matches!(self.player.stage, Stage::Playing) {
            return;
        }
        self.report("/Stopped");
        let (at, len) = (self.player.position, self.player.length);
        if let Some(i) = self.player.queue.get_mut(self.player.at) {
            // Jellyfin's own rule: nine tenths seen is watched.
            let done = len > 0.0 && at > len * 0.9;
            i.position = if done { 0.0 } else { at };
            let (id, place) = (i.id.clone(), i.position);
            self.store.patch(&id, |x| {
                x.position = place;
                x.played |= done;
            });
        }
    }

    pub fn stop_playing(&mut self) {
        self.finish_current();
        let p = &mut self.player;
        p.opening += 1;
        p.to_open = None;
        p.stage = Stage::Idle;
        p.queue.clear();
        p.at = 0;
        p.awake = None;
        p.mpv(|m| m.command(&["stop"]));
    }

    pub fn close_player(&mut self) {
        if matches!(self.player.stage, Stage::Playing) {
            // The window is closing: this one is sent before it does, but never holds it up long.
            let (api, s, id) = (self.store.api.clone(), self.player.source.clone(), self.player.now().map(|i| i.id.clone()).unwrap_or_default());
            let (pos, a, t) = (self.player.position, self.player.audio, self.player.subtitle);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = api.report("/Stopped", &id, &s, pos, false, a, t);
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
        self.config.volume = self.player.volume;
        self.player.stage = Stage::Idle;
        self.player.awake = None;
        if let Some(m) = self.player.mpv.take() {
            m.lock().unwrap().free_picture();
        }
    }

    // ----- Every frame -----

    pub fn playback(&mut self, ctx: &egui::Context) {
        if self.player.to_open.is_some() {
            let sound = self.player.now().is_some_and(|i| i.kind == Kind::Audio);
            match self.player.mpv(|m| (m.ready() || sound, m.no_picture)) {
                Some((true, _)) => {
                    let url = self.player.to_open.take().unwrap();
                    self.player.mpv(|m| m.command(&["loadfile", &url]));
                }
                Some((_, true)) => {
                    self.player.to_open = None;
                    self.fail("This window can't show video. Is the graphics driver up to date?".into());
                }
                _ => {}
            }
        }
        let Some(events) = self.player.mpv(|m| m.events()) else { return };
        for e in events {
            match e {
                Happened::Loaded if self.player.active() => {
                    self.player.stage = Stage::Playing;
                    self.player.shown = ctx.input(|i| i.time);
                    let (s, sub) = (self.player.source.clone(), self.player.subtitle);
                    let chosen = sub.and_then(|i| added_file(&s, i));
                    self.player.mpv(|m| {
                        // These load in the background, in any order: the chosen one shows when it's there.
                        for (url, title, lang) in &s.external_subtitles {
                            let how = if chosen == Some(url) { "select" } else { "auto" };
                            m.command(&["sub-add", url, how, title, lang]);
                        }
                    });
                    self.report("");
                }
                Happened::Finished if matches!(self.player.stage, Stage::Playing) => self.ended(),
                Happened::Failed(why) if self.player.active() => {
                    let p = &self.player;
                    if rules::falls_back_to_server(self.config.quality, p.source.server_version) && p.now().is_some_and(|i| i.kind != Kind::Audio) {
                        eprintln!("The original didn't open ({why}): the server's version instead");
                        self.player.start_at = self.player.position;
                        self.open(Some(true), None, None);
                    } else {
                        self.fail(format!("This title couldn't be played: {why}."));
                    }
                }
                Happened::Log(level, place, text) => {
                    eprintln!("mpv [{level}] {place}: {text}");
                    let converting = rules::is_dolby_vision_only(&self.player.source.streams) && !self.player.source.server_version;
                    if converting && self.player.dv_works && rules::dv_step_failed(&level, &place, &text) {
                        self.player.dv_works = false;
                        if self.config.quality == Quality::Automatic {
                            self.player.start_at = self.player.position;
                            self.open(Some(true), None, None);
                        }
                    }
                }
                _ => {}
            }
        }
        if !matches!(self.player.stage, Stage::Playing) {
            return;
        }
        let Some((position, length, paused, cache)) =
            self.player.mpv(|m| (m.num("time-pos"), m.num("duration"), m.is("pause"), m.is("paused-for-cache") || m.is("seeking")))
        else {
            return;
        };
        let p = &mut self.player;
        p.seen = Instant::now();
        if position > 0.0 {
            p.position = position;
        }
        if length > 0.0 {
            p.length = length;
        }
        p.waiting_for_data = cache;
        let changed = paused != p.paused;
        p.paused = paused;
        if changed || p.reported.is_some_and(|t| t.elapsed() > Duration::from_secs(10)) {
            self.report("/Progress");
        }
        let p = &mut self.player;
        // Intros skip by themselves when that's switched on, once each (going back shows them).
        if self.config.skip_intros
            && let Some((_, from, to)) = p.source.segments.iter().find(|s| s.0 == "Intro" && p.position >= s.1 && p.position < s.2 - 2.0).cloned()
            && p.skipped != Some(from)
        {
            p.skipped = Some(from);
            self.seek_to(to);
        }
        // Controls and progress lines move on even when the picture doesn't.
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn ended(&mut self) {
        let p = &mut self.player;
        let at = p.position + if p.paused { 0.0 } else { p.seen.elapsed().as_secs_f64() * p.speed };
        if rules::cut_off(at, p.length, p.cut) {
            eprintln!("The video stopped at {} of {}: opening it again there", clock(at), clock(p.length));
            p.cut = Some(at);
            p.start_at = at;
            // Should the server not answer: the place is kept here at least.
            if let Some(i) = p.queue.get_mut(p.at) {
                i.position = at;
                let id = i.id.clone();
                self.store.patch(&id, |x| x.position = at);
            }
            let p = &self.player;
            return self.open(Some(p.source.server_version), p.audio, p.subtitle);
        }
        self.player.position = self.player.length;
        if self.player.next().is_some() {
            self.jump(self.player.at + 1);
        } else {
            self.stop_playing();
        }
    }

    fn seek_to(&mut self, to: f64) {
        let p = &mut self.player;
        let to = to.clamp(0.0, (p.length - 1.0).max(0.0));
        p.position = to;
        p.next_dismissed = false;
        p.mpv(|m| m.command(&["seek", &format!("{to:.2}"), "absolute"]));
        self.report("/Progress");
    }

    fn pause(&mut self, on: bool) {
        self.player.mpv(|m| m.set("pause", if on { "yes" } else { "no" }));
        self.store.ctx().request_repaint();
    }

    fn set_volume(&mut self, v: f64) {
        self.player.volume = v.clamp(0.0, 100.0);
        self.player.muted = false;
        let v = self.player.volume;
        self.player.mpv(|m| {
            m.set("volume", &v.to_string());
            m.set("mute", "no");
        });
        self.config.volume = v;
    }

    fn set_audio(&mut self, index: i64) {
        self.player.audio = Some(index);
        if self.player.source.server_version {
            // The server mixes one sound track into its version: it makes a new one.
            self.player.start_at = self.player.position;
            return self.open(Some(true), Some(index), self.player.subtitle);
        }
        if let Some(n) = rules::mpv_track(&self.player.source.streams, index) {
            self.player.mpv(|m| m.set("aid", &n.to_string()));
        }
        self.report("/Progress");
    }

    fn set_subtitle(&mut self, index: Option<i64>) {
        self.player.subtitle = index;
        let s = &self.player.source;
        let drawn_by_server = |i: i64| s.server_version && s.streams.iter().any(|x| x.index == i && x.delivery_url.is_empty());
        if index.is_some_and(drawn_by_server) {
            self.player.start_at = self.player.position;
            return self.open(Some(true), self.player.audio, index);
        }
        let file = index.and_then(|i| added_file(s, i)).cloned();
        let inside = index.filter(|_| !s.server_version).and_then(|i| rules::mpv_track(&s.streams, i));
        self.player.mpv(|m| {
            let added = || {
                let file = file.as_ref()?;
                let n = m.num("track-list/count") as usize;
                let at = (0..n).find(|n| m.get(&format!("track-list/{n}/external-filename")).as_ref() == Some(file))?;
                m.get(&format!("track-list/{at}/id"))
            };
            m.set("sid", &added().or(inside.map(|n| n.to_string())).unwrap_or("no".into()));
        });
        self.report("/Progress");
    }

    // ----- The picture and its controls -----

    pub fn video(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        let Some(item) = self.player.now().cloned() else { return };
        self.draw_video(ui, &item);

        self.player_keys(&ctx);
        let screen = ui.interact(full, egui::Id::unique("screen"), Sense::click());
        if screen.double_clicked() {
            self.toggle_fullscreen(&ctx);
        } else if screen.clicked() {
            // (A double click pauses and resumes again on its way: that evens out.)
            self.pause(!self.player.paused);
        }
        crate::window::top(ui);
        let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down());
        if moved {
            self.player.shown = now;
        }
        let busy = self.player.paused || self.player.dragging.is_some() || egui::Popup::is_any_open(&ctx) || matches!(self.player.stage, Stage::Opening);
        let visible = busy || now - self.player.shown < 2.5;
        let a = ctx.animate_bool_with_time(egui::Id::unique("controls"), visible, 0.15);
        if visible != self.player.raised {
            // Subtitles step up out of the controls' way.
            self.player.raised = visible;
            self.player.mpv(|m| m.set("sub-pos", if visible { "87" } else { "100" }));
        }
        if a > 0.0 {
            self.controls(ui, &item, a);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        if visible && !busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.cards_over_video(ui, a);
    }

    /// The picture itself, or its opening screen.
    fn draw_video(&mut self, ui: &mut Ui, item: &Item) {
        let full = ui.max_rect();
        let ctx = ui.ctx().clone();
        // Until mpv has the video's first picture, the opening screen stays.
        if matches!(self.player.stage, Stage::Playing)
            && let Some(m) = self.player.mpv.clone()
            && self.player.mpv(|m| m.is("vo-configured")) == Some(true)
        {
            let draw = egui_glow::CallbackFn::new(move |info, painter| {
                use eframe::glow::HasContext;
                let fbo = unsafe { painter.gl().get_parameter_i32(eframe::glow::DRAW_FRAMEBUFFER_BINDING) };
                let [w, h] = info.screen_size_px;
                if let Ok(mut m) = m.lock() {
                    m.draw(fbo, w as i32, h as i32);
                }
            });
            ui.painter().add(Shape::Callback(egui::PaintCallback { rect: full, callback: Arc::new(draw) }));
        } else if let Some(pic) = Pic::backdrop(item).or_else(|| Pic::poster(item))
            && let Some(s) = self.images.blurred(&ctx, &pic)
        {
            // Opening: its own colours and name, then straight into the picture.
            ui.painter().image(s.tex, full, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), white(s.alpha));
            let title = if item.series_name.is_empty() { &item.name } else { &item.series_name };
            text(ui.painter(), full.center() - vec2(0.0, 40.0), Align2::CENTER_CENTER, title, 33.0, Weight::Medium, TEXT, 1200.0);
        }
        if self.player.to_open.is_some()
            && let Some(m) = self.player.mpv.clone()
        {
            let prepare = egui_glow::CallbackFn::new(move |_, _| {
                if let Ok(mut m) = m.lock() {
                    m.prepare();
                }
            });
            ui.painter().add(Shape::Callback(egui::PaintCallback { rect: full, callback: Arc::new(prepare) }));
            ctx.request_repaint();
        }
        if self.player.waiting_for_data && self.player.dragging.is_none() {
            let c = full.center() + vec2(0.0, if matches!(self.player.stage, Stage::Opening) { 30.0 } else { 0.0 });
            spinner(ui.painter(), c, 22.0);
        }
    }

    fn player_keys(&mut self, ctx: &egui::Context) {
        let hit = |k: Key| ctx.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, k)) as f64;
        let mut wake = false;
        if hit(Key::Space) + hit(Key::K) > 0.0 {
            self.pause(!self.player.paused);
            wake = true;
        }
        let by = 10.0 * (hit(Key::ArrowRight) + hit(Key::L) - hit(Key::ArrowLeft) - hit(Key::J));
        if by != 0.0 {
            self.seek_to(self.player.position + by);
            wake = true;
        }
        let v = 5.0 * (hit(Key::ArrowUp) - hit(Key::ArrowDown))
            + ctx.input(|i| (i.smooth_scroll_delta().y / 12.0) as f64) * (!egui::Popup::is_any_open(ctx)) as i32 as f64;
        if v != 0.0 {
            self.set_volume(self.player.volume + v);
            wake = true;
        }
        if hit(Key::M) > 0.0 {
            self.mute();
            wake = true;
        }
        if hit(Key::F) > 0.0 {
            self.toggle_fullscreen(ctx);
        }
        if hit(Key::N) > 0.0 && self.player.next().is_some() {
            self.jump(self.player.at + 1);
        }
        if hit(Key::S) > 0.0 {
            // Subtitles on and off.
            let first = self.player.source.streams.iter().find(|s| s.kind == "Subtitle").map(|s| s.index);
            let to = if self.player.subtitle.is_some() { None } else { first };
            self.set_subtitle(to);
        }
        let mouse_back = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1));
        if (hit(Key::Escape) + hit(Key::Backspace) > 0.0 || mouse_back) && !egui::Popup::is_any_open(ctx) {
            self.stop_playing();
        }
        if wake {
            self.player.shown = ctx.input(|i| i.time);
        }
    }

    fn mute(&mut self) {
        self.player.muted = !self.player.muted;
        let on = self.player.muted;
        self.player.mpv(|m| m.set("mute", if on { "yes" } else { "no" }));
    }

    fn controls(&mut self, ui: &mut Ui, item: &Item, a: f32) {
        let full = ui.max_rect();
        ui.set_opacity(a);
        shade(ui, Rect::from_min_size(full.min, vec2(full.width(), 160.0)), true);
        shade(ui, full.with_min_y(full.bottom() - 220.0), false);
        let p = ui.painter().clone();

        // Top: back, what's playing, full screen.
        if icon_button(ui, pos2(48.0, 48.0), vec2(44.0, 44.0), 20.0, Icon::Back, "Back (Esc)", false).clicked() {
            return self.stop_playing();
        }
        let (title, sub) = if item.series_name.is_empty() {
            (item.name.clone(), item.years())
        } else {
            (item.series_name.clone(), format!("{} · {}", item.subtitle(), item.name))
        };
        text(&p, pos2(88.0, 38.0), Align2::LEFT_CENTER, &title, 18.0, Weight::Medium, TEXT, full.width() - 260.0);
        text(&p, pos2(88.0, 62.0), Align2::LEFT_CENTER, &sub, 14.0, Weight::Regular, white(0.7), full.width() - 260.0);

        // The timeline.
        let y = full.bottom() - 104.0;
        let bar = Rect::from_min_max(pos2(full.left() + 32.0, y - 2.0), pos2(full.right() - 32.0, y + 2.0));
        let resp =
            ui.interact(bar.expand2(vec2(0.0, 14.0)), egui::Id::unique("timeline"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let len = self.player.length.max(1.0);
        let at_mouse = |m: egui::Pos2| ((m.x - bar.left()) / bar.width()).clamp(0.0, 1.0) as f64 * len;
        if resp.is_pointer_button_down_on() || resp.dragged() {
            self.player.dragging = resp.interact_pointer_pos().map(at_mouse);
        } else if let Some(to) = self.player.dragging.take() {
            self.seek_to(to);
        }
        let position = self.player.dragging.unwrap_or(self.player.position);
        let grow = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.dragged(), 0.1);
        let line = bar.expand2(vec2(0.0, grow));
        let x = |t: f64| line.left() + line.width() * (t / len).clamp(0.0, 1.0) as f32;
        p.rect_filled(line, 3.0, white(0.25));
        let loaded = self.player.mpv(|m| m.num("demuxer-cache-time")).unwrap_or(0.0);
        p.rect_filled(line.with_max_x(x(loaded.max(position))), 3.0, white(0.25));
        p.rect_filled(line.with_max_x(x(position)), 3.0, AMBER);
        for (_, from, _) in self.player.source.segments.iter().filter(|s| s.0 == "Outro") {
            p.rect_filled(Rect::from_center_size(pos2(x(*from), y), vec2(3.0, 4.0 + 2.0 * grow)), 0.0, Color32::BLACK);
        }
        p.circle_filled(pos2(x(position), y), 6.0 + 2.0 * grow, AMBER);
        if let Some(m) = resp.hover_pos() {
            let t = clock(at_mouse(m));
            let c = pos2(m.x.clamp(full.left() + 60.0, full.right() - 60.0), y - 30.0);
            p.rect_filled(Rect::from_center_size(c, vec2(72.0, 28.0)), 6.0, Color32::from_rgb(0x2b, 0x2d, 0x2f));
            text(&p, c, Align2::CENTER_CENTER, &t, 14.0, Weight::Medium, TEXT, 80.0);
        }

        // Below it: the time, the main buttons, and the choices.
        let y = full.bottom() - 52.0;
        let r = text(&p, pos2(32.0, y), Align2::LEFT_CENTER, &clock(position), 14.0, Weight::Medium, TEXT, 100.0);
        let r = text(&p, pos2(r.right() + 6.0, y), Align2::LEFT_CENTER, &format!("/ {}", clock(len)), 14.0, Weight::Regular, white(0.6), 100.0);
        let ends = local_time_in((len - position) / self.player.speed);
        if let Some(e) = ends {
            text(&p, pos2(r.right() + 18.0, y), Align2::LEFT_CENTER, &format!("Ends at {e}"), 14.0, Weight::Regular, white(0.6), 160.0);
        }
        let c = full.center().x;
        let at = |n: f32| pos2(c + n * 60.0, y);
        let big = vec2(48.0, 48.0);
        if self.player.at > 0 && icon_button(ui, at(-2.0), big, 20.0, Icon::Previous, "Previous", false).clicked() {
            return self.jump(self.player.at - 1);
        }
        if icon_button(ui, at(-1.0), big, 25.0, Icon::Back10, "Back 10 seconds (←)", false).clicked() {
            self.seek_to(self.player.position - 10.0);
        }
        let i = if self.player.paused { Icon::Play } else { Icon::Pause };
        let middle = icon_button(ui, at(0.0), vec2(56.0, 56.0), 28.0, i, "Play or pause (Space)", false);
        if middle.clicked() {
            self.pause(!self.player.paused);
        }
        if icon_button(ui, at(1.0), big, 25.0, Icon::Forward10, "Forward 10 seconds (→)", false).clicked() {
            self.seek_to(self.player.position + 10.0);
        }
        if let Some(n) = self.player.next().cloned()
            && icon_button(ui, at(2.0), big, 20.0, Icon::Next, &format!("Next: {} (N)", n.name), false).clicked()
        {
            return self.jump(self.player.at + 1);
        }

        let at = |n: f32| pos2(full.right() - 52.0 - n * 48.0, y);
        let side = vec2(44.0, 44.0);
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        if icon_button(ui, at(0.0), side, 18.0, if fullscreen { Icon::Shrink } else { Icon::Expand }, "Full screen (F)", false).clicked() {
            self.toggle_fullscreen(ui.ctx());
        }
        self.volume(ui, pos2(full.right() - 210.0, y));
        let at = |n: f32| pos2(full.right() - 254.0 - n * 48.0, y);
        let b = icon_button(ui, at(0.0), side, 21.0, Icon::Subtitles, "Subtitles (S)", self.player.subtitle.is_some());
        menu(&b, 340.0, |ui| self.subtitle_menu(ui));
        let b = icon_button(ui, at(1.0), side, 20.0, Icon::Sound, "Audio", false);
        menu(&b, 340.0, |ui| self.audio_menu(ui));
        let b = icon_button(ui, at(2.0), side, 20.0, Icon::Gear, "Quality and speed", self.player.speed != 1.0);
        menu(&b, 300.0, |ui| self.quality_menu(ui, item));
        let b = icon_button(ui, at(3.0), side, 20.0, Icon::List, "Queue", false);
        menu(&b, 420.0, |ui| self.queue_menu(ui));
    }

    fn volume(&mut self, ui: &mut Ui, at: egui::Pos2) {
        let i = if self.player.muted || self.player.volume == 0.0 { Icon::Muted } else { Icon::Volume };
        if icon_button(ui, at, vec2(40.0, 44.0), 20.0, i, "Mute (M)", false).clicked() {
            self.mute();
        }
        let bar = Rect::from_min_size(at + vec2(26.0, -2.0), vec2(84.0, 4.0));
        let resp =
            ui.interact(bar.expand2(vec2(6.0, 14.0)), egui::Id::unique("volume"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(m) = resp.interact_pointer_pos() {
            self.set_volume(((m.x - bar.left()) / bar.width() * 100.0) as f64);
        }
        let v = if self.player.muted { 0.0 } else { self.player.volume as f32 / 100.0 };
        ui.painter().rect_filled(bar, 2.0, white(0.25));
        ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * v), 2.0, TEXT);
        ui.painter().circle_filled(pos2(bar.left() + bar.width() * v, at.y), 5.5, TEXT);
    }

    fn subtitle_menu(&mut self, ui: &mut Ui) {
        if menu_row(ui, "Off", self.player.subtitle.is_none()) {
            self.set_subtitle(None);
        }
        for s in self.player.source.streams.clone().iter().filter(|s| s.kind == "Subtitle") {
            let mut label = format!("{} ({})", language_name(&s.language), codec_name(&s.codec));
            if !s.title.is_empty() && s.title != language_name(&s.language) {
                label = format!("{label} · {}", s.title);
            }
            if menu_row(ui, &label, self.player.subtitle == Some(s.index)) {
                self.set_subtitle(Some(s.index));
            }
        }
        menu_line(ui);
        for (label, name, by) in
            [("Larger", "sub-scale", 0.1), ("Smaller", "sub-scale", -0.1), ("Earlier  −0.1 s", "sub-delay", -0.1), ("Later  +0.1 s", "sub-delay", 0.1)]
        {
            if menu_row(ui, label, false) {
                self.player.mpv(|m| m.command(&["add", name, &by.to_string()]));
            }
        }
    }

    fn audio_menu(&mut self, ui: &mut Ui) {
        for s in self.player.source.streams.clone().iter().filter(|s| s.kind == "Audio") {
            let mut label = audio_name(s);
            if !s.title.is_empty() {
                label = format!("{label} · {}", s.title);
            }
            if menu_row(ui, &label, self.player.audio == Some(s.index)) {
                self.set_audio(s.index);
            }
        }
    }

    fn quality_menu(&mut self, ui: &mut Ui, item: &Item) {
        let server = self.player.source.server_version;
        for (label, want) in [("Original file", false), ("Server's version (converted)", true)] {
            if menu_row(ui, label, server == want) && server != want {
                self.player.start_at = self.player.position;
                self.open(Some(want), self.player.audio, self.player.subtitle);
            }
        }
        let playing = Item { streams: self.player.source.streams.clone(), ..item.clone() };
        let decoder = self.player.mpv(|m| m.get("hwdec-current")).flatten().unwrap_or_default();
        let how =
            if decoder.is_empty() || decoder == "no" { "Decoded by the processor".to_owned() } else { format!("Decoded by the graphics card ({decoder})") };
        crate::app::plain_row(ui, &playing.video_line(), &how);
        menu_line(ui);
        for s in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
            if menu_row(ui, &if s == 1.0 { "Normal speed".to_owned() } else { format!("{s}×") }, self.player.speed == s) {
                self.player.speed = s;
                self.player.mpv(|m| m.set("speed", &s.to_string()));
            }
        }
    }

    fn queue_menu(&mut self, ui: &mut Ui) {
        let (from, all) = (self.player.at, self.player.queue.clone());
        for (n, i) in all.iter().enumerate().skip(from).take(100) {
            let label = if i.series_name.is_empty() { i.name.clone() } else { format!("{} · {}", i.subtitle(), i.name) };
            if menu_row(ui, &label, n == from) && n != from {
                self.jump(n);
            }
        }
    }

    /// Skip intro and Up next: over the picture, whether or not the controls show.
    fn cards_over_video(&mut self, ui: &mut Ui, controls: f32) {
        if !matches!(self.player.stage, Stage::Playing) {
            return;
        }
        ui.set_opacity(1.0);
        let full = ui.max_rect();
        let bottom = full.bottom() - 48.0 - 100.0 * controls;
        let p = &self.player;
        let part = p
            .source
            .segments
            .iter()
            .find(|s| matches!(s.0.as_str(), "Intro" | "Recap" | "Commercial" | "Preview") && p.position >= s.1 && p.position < s.2 - 1.0);
        if let Some((name, _, to)) = part.cloned() {
            let r = Rect::from_min_size(pos2(full.right() - 32.0 - 150.0, bottom - 40.0), vec2(150.0, 40.0));
            ui.painter().rect_filled(r, 6.0, Color32::from_black_alpha(140));
            if button(ui, r, &format!("Skip {}", if name == "Commercial" { "ads".into() } else { name.to_lowercase() }), false).clicked() {
                self.seek_to(to);
            }
            return;
        }
        let credits = p.source.segments.iter().find(|s| s.0 == "Outro").map(|s| s.1);
        if p.next_dismissed || !rules::up_next_due(p.position, p.length, credits) {
            return;
        }
        let Some(n) = p.next().cloned() else { return };
        let r = Rect::from_min_size(pos2(full.right() - 32.0 - 440.0, bottom - 140.0), vec2(440.0, 140.0));
        ui.painter().rect_filled(r, 12.0, Color32::from_rgba_unmultiplied(0x1d, 0x1f, 0x20, 240));
        let still = Rect::from_min_size(r.min + vec2(14.0, 14.0), vec2(199.0, 112.0));
        picture(ui.painter(), &mut self.images, still, Pic::still(&n).as_ref(), 6.0, 0.5);
        let x = still.right() + 16.0;
        let left = ((self.player.length - self.player.position) / self.player.speed).max(0.0) as i64;
        let when = if left < 60 { format!("Up next in {left} s") } else { "Up next".to_owned() };
        text(ui.painter(), pos2(x, r.top() + 28.0), Align2::LEFT_CENTER, &when, 13.0, Weight::Regular, white(0.6), 190.0);
        let name = if n.series_name.is_empty() { n.name.clone() } else { format!("{} · {}", n.subtitle(), n.name) };
        let g = layout(ui.painter(), &name, 15.0, Weight::Medium, TEXT, r.right() - x - 14.0, 2, 20.0);
        ui.painter().galley(pos2(x, r.top() + 40.0), g, TEXT);
        if button(ui, Rect::from_min_size(pos2(x, r.bottom() - 46.0), vec2(96.0, 32.0)), "Play now", true).clicked() {
            return self.jump(self.player.at + 1);
        }
        if button(ui, Rect::from_min_size(pos2(x + 104.0, r.bottom() - 46.0), vec2(80.0, 32.0)), "Hide", false).clicked() {
            self.player.next_dismissed = true;
        }
    }

    // ----- Music -----

    /// Music plays on under the pages, with its controls along the bottom.
    pub fn music_bar(&mut self, ui: &mut Ui) {
        let Some(i) = self.player.now().cloned() else { return };
        let r = ui.max_rect().with_min_y(ui.max_rect().bottom() - 80.0);
        let p = ui.painter().clone();
        ui.interact(r, egui::Id::unique("music-bar"), Sense::click());
        p.rect_filled(r, 0.0, Color32::from_rgb(0x27, 0x29, 0x2b));
        let art = Rect::from_min_size(r.min + vec2(32.0, 14.0), vec2(52.0, 52.0));
        picture(&p, &mut self.images, art, Pic::poster(&i).as_ref(), 6.0, 0.5);
        text(&p, art.right_center() + vec2(16.0, -10.0), Align2::LEFT_CENTER, &i.name, 15.0, Weight::Medium, TEXT, 330.0);
        text(&p, art.right_center() + vec2(16.0, 12.0), Align2::LEFT_CENTER, &format!("{} · {}", i.artist, i.album), 14.0, Weight::Regular, DIM, 330.0);
        if click(ui, art, "album").clicked() && !i.album_id.is_empty() {
            self.nav.open(Page::Detail(Item { id: i.album_id.clone(), name: i.album.clone(), kind: Kind::Album, ..Default::default() }));
        }
        let c = r.center().x;
        let y = r.top() + 30.0;
        if icon_button(ui, pos2(c - 48.0, y), vec2(40.0, 40.0), 16.0, Icon::Previous, "Previous", false).clicked() {
            if self.player.position > 4.0 || self.player.at == 0 { self.seek_to(0.0) } else { self.jump(self.player.at - 1) }
        }
        if icon_button(ui, pos2(c, y), vec2(40.0, 40.0), 20.0, if self.player.paused { Icon::Play } else { Icon::Pause }, "Play or pause", false).clicked() {
            self.pause(!self.player.paused);
        }
        if icon_button(ui, pos2(c + 48.0, y), vec2(40.0, 40.0), 16.0, Icon::Next, "Next", false).clicked() {
            self.jump(self.player.at + 1);
        }
        let bar = Rect::from_center_size(pos2(c, r.top() + 62.0), vec2(480.0, 4.0));
        let resp =
            ui.interact(bar.expand2(vec2(0.0, 8.0)), egui::Id::unique("music-line"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let len = self.player.length.max(1.0);
        if let Some(m) = resp.interact_pointer_pos() {
            self.player.dragging = Some(((m.x - bar.left()) / bar.width()).clamp(0.0, 1.0) as f64 * len);
        } else if let Some(to) = self.player.dragging.take() {
            self.seek_to(to);
        }
        let at = self.player.dragging.unwrap_or(self.player.position);
        p.rect_filled(bar, 2.0, white(0.2));
        p.rect_filled(bar.with_max_x(bar.left() + bar.width() * (at / len).clamp(0.0, 1.0) as f32), 2.0, AMBER);
        text(&p, bar.left_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, &clock(at), 13.0, Weight::Regular, DIM, 60.0);
        text(&p, bar.right_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, &clock(len), 13.0, Weight::Regular, DIM, 60.0);
        self.volume(ui, pos2(r.right() - 220.0, r.center().y));
        let q = icon_button(ui, pos2(r.right() - 272.0, r.center().y), vec2(40.0, 40.0), 18.0, Icon::List, "Queue", false);
        menu(&q, 420.0, |ui| self.queue_menu(ui));
        if icon_button(ui, pos2(r.right() - 52.0, r.center().y), vec2(40.0, 40.0), 15.0, Icon::Close, "Stop", false).clicked() {
            self.stop_playing();
        }
    }
}

/// mpv's settings for the whole run.
fn options(volume: f64) -> Vec<(&'static str, &'static str)> {
    let volume: &'static str = Box::leak(format!("{volume}").into_boxed_str());
    let mut v = vec![
        ("vo", "libmpv"),
        ("idle", "yes"),
        ("config", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("ytdl", "no"),
        ("audio-client-name", "Rollback"),
        ("volume", volume),
        ("volume-max", "100"),
        ("tone-mapping", "auto"),
        ("hdr-compute-peak", "no"),
        ("hr-seek", "absolute"),
        ("sub-ass-override", "scale"),
        ("sub-auto", "no"),
        // Enough read ahead that a hiccup in the network never shows.
        ("cache", "yes"),
        ("cache-pause-initial", "yes"),
        ("cache-pause-wait", "1"),
        ("demuxer-max-bytes", "256MiB"),
        ("demuxer-max-back-bytes", "128MiB"),
        ("demuxer-readahead-secs", "60"),
        ("stream-lavf-o", "reconnect=1,reconnect_on_network_error=1,reconnect_delay_max=4"),
    ];
    // ROLLBACK_MPV="name=value name=value": other settings, for tests and for tracking a problem down.
    let extra: &'static str = Box::leak(std::env::var("ROLLBACK_MPV").unwrap_or_default().into_boxed_str());
    v.extend(extra.split_whitespace().filter_map(|o| o.split_once('=')));
    v
}

/// The address of a subtitle that comes as a file next to the video, if this one does.
fn added_file(s: &Playable, index: i64) -> Option<&String> {
    let at = s.added.iter().position(|i| *i == index)?;
    s.external_subtitles.get(at).map(|x| &x.0)
}

/// Dark at the window's edge, clear towards the picture.
fn shade(ui: &Ui, r: Rect, top: bool) {
    let mut m = egui::Mesh::default();
    let dark = Color32::from_black_alpha(190).gamma_multiply(ui.opacity());
    let (a, b) = if top { (dark, Color32::TRANSPARENT) } else { (Color32::TRANSPARENT, dark) };
    for (pos, c) in [(r.left_top(), a), (r.right_top(), a), (r.right_bottom(), b), (r.left_bottom(), b)] {
        m.colored_vertex(pos, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(m));
}

/// The clock on the wall in `seconds` from now ("22:41").
fn local_time_in(seconds: f64) -> Option<String> {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64() + seconds.max(0.0);
    let t = t as i64 + utc_offset()?;
    Some(format!("{:02}:{:02}", t.rem_euclid(86400) / 3600, t.rem_euclid(3600) / 60))
}

/// Seconds this PC's clock is ahead of UTC.
fn utc_offset() -> Option<i64> {
    static OFFSET: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(|| {
        #[cfg(windows)]
        {
            #[repr(C)]
            struct Time([u16; 8]);
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetLocalTime(t: *mut Time);
                fn GetSystemTime(t: *mut Time);
            }
            let (mut l, mut u) = (Time([0; 8]), Time([0; 8]));
            unsafe {
                GetSystemTime(&mut u);
                GetLocalTime(&mut l);
            }
            let m = |t: &Time| t.0[4] as i64 * 60 + t.0[5] as i64;
            let mut d = m(&l) - m(&u);
            if l.0[2] != u.0[2] {
                // Another day there: past midnight one way or the other.
                let ahead = l.0[3] == u.0[3] + 1 || (l.0[3] == 1 && u.0[3] > 1);
                d += if ahead { 1440 } else { -1440 };
            }
            Some(d * 60)
        }
        #[cfg(not(windows))]
        {
            let o = std::process::Command::new("date").arg("+%z").output().ok()?;
            let s = String::from_utf8(o.stdout).ok()?;
            let n: i64 = s.trim().parse().ok()?;
            Some((n / 100 * 60 + n % 100) * 60)
        }
    })
}

/// Keeps the screen on while a video plays, until dropped.
struct Awake {
    #[cfg(not(windows))]
    child: Option<std::process::Child>,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

impl Awake {
    #[cfg(windows)]
    fn new() -> Awake {
        unsafe { SetThreadExecutionState(0x8000_0003) }; // continuous, system and display needed
        Awake {}
    }
    #[cfg(not(windows))]
    fn new() -> Awake {
        let child = std::process::Command::new("systemd-inhibit")
            .args(["--what=idle:sleep", "--who=Rollback", "--why=Playing a video", "--mode=block", "sleep", "infinity"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
        Awake { child }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            SetThreadExecutionState(0x8000_0000);
        }
        #[cfg(not(windows))]
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_subtitles_are_found_by_their_address() {
        let file = |a: &str| (a.to_owned(), String::new(), String::new());
        let p = Playable { server_version: true, added: vec![3, 4], external_subtitles: vec![file("/a.srt"), file("/b.srt")], ..Default::default() };
        assert_eq!(added_file(&p, 4), Some(&"/b.srt".to_owned()));
        assert_eq!(added_file(&p, 2), None, "drawn into the picture by the server");
    }

    #[test]
    fn the_engine_is_told_nothing_twice() {
        let o = options(80.0);
        let mut names: Vec<_> = o.iter().map(|x| x.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), o.len());
        assert!(o.contains(&("volume", "80")) && o.contains(&("vo", "libmpv")));
    }
}
