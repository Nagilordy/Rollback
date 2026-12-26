//! Big picture: Rollback for the TV, from the couch, with a controller or a remote. A mode of its
//! own over the same library, player and settings as the desktop view.
//!
//! Sizes are a TV's: a canvas 1080 high, read from three metres away.

pub mod focus;
pub mod input;
pub mod keyboard;
mod pages;

use super::{App, Dialog, Page};
use crate::{
    api::{Filter, Query},
    images::Pic,
    model::{Item, Kind},
    ui::*,
    window,
};
use egui::{Align2, Color32, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui, epaint::RectShape, pos2, vec2};
use focus::{Focus, Row, keep_in_view};
use input::{Act, Echo, From, Pads};
use std::{collections::HashMap, rc::Rc, sync::atomic::Ordering};

pub const X: f32 = 168.0; // where pages start, right of the rail
pub const INK: Color32 = Color32::from_rgb(0x1a, 0x14, 0x05);
const PANEL: Color32 = Color32::from_rgb(0x24, 0x26, 0x28);

pub type Do = Rc<dyn Fn(&mut App)>;

/// A list that slides in from the right: choices, or what can be done with something.
#[derive(Clone)]
pub struct Sheet {
    pub title: String,
    pub items: Vec<Line>,
    pub at: usize,
}

#[derive(Clone)]
pub struct Line {
    pub label: String,
    pub on: bool,
    /// Stays open after it was chosen (a little larger, a little later…).
    pub stays: bool,
    pub run: Do,
}

impl Sheet {
    pub fn new(title: &str) -> Sheet {
        Sheet { title: title.to_owned(), items: vec![], at: 0 }
    }
    pub fn add(&mut self, label: impl Into<String>, on: bool, run: impl Fn(&mut App) + 'static) {
        if on {
            self.at = self.items.len();
        }
        self.items.push(Line { label: label.into(), on, stays: false, run: Rc::new(run) });
    }
    pub fn add_staying(&mut self, label: impl Into<String>, run: impl Fn(&mut App) + 'static) {
        self.items.push(Line { label: label.into(), on: false, stays: true, run: Rc::new(run) });
    }
}

#[derive(Default)]
struct Wash {
    now: Option<Pic>,
    before: Option<Pic>,
    since: f64,
    wish: Option<Pic>,
    wished: f64,
}

pub struct Big {
    pads: Pads,
    echo: Echo,
    started: bool,
    /// The mouse was used last: it selects what it's over, and shows.
    mouse: bool,
    moved: bool,
    wheel: f32,
    wheeled: f64,
    /// The mouse pointed last: that selects, but nothing scrolls away under it.
    steady: bool,
    /// The rail is unfolded, and where in it.
    rail: Option<usize>,
    places: HashMap<String, Focus>,
    pub sheet: Option<Sheet>,
    wash: Wash,
    page: (String, f64), // which one shows, since when
    filters: HashMap<String, Filter>,
    seasons: HashMap<String, String>,
    pub keys: keyboard::Keyboard,
    /// Music goes on behind the pages.
    pub music_away: bool,
    pub osd: Osd,
}

/// The player's controls on a TV.
#[derive(Default)]
pub struct Osd {
    pub shown: f64,
    pub timeline: bool,
    pub at: usize,
    pub scrub: Option<(f64, f64, u32)>, // to, last moved, how many times in a row
}

/// How far the wheel turned, in notches. (A touchpad gives points: many small ones make one.)
fn notches(events: &[egui::Event]) -> f32 {
    let one = |e: &egui::Event| match e {
        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / 90.0,
        egui::Event::MouseWheel { delta, .. } => delta.y.clamp(-1.0, 1.0),
        _ => 0.0,
    };
    events.iter().map(one).sum()
}

impl Big {
    pub fn new(ctx: &egui::Context) -> Big {
        Big {
            pads: Pads::new(ctx),
            echo: Echo::default(),
            started: false,
            mouse: false,
            moved: false,
            wheel: 0.0,
            wheeled: 0.0,
            steady: false,
            rail: None,
            places: HashMap::new(),
            sheet: None,
            wash: Wash::default(),
            page: Default::default(),
            filters: HashMap::new(),
            seasons: HashMap::new(),
            keys: Default::default(),
            music_away: false,
            osd: Osd { shown: -100.0, timeline: false, at: 5, scrub: None },
        }
    }

    /// Everything pressed since the last frame, from every device, once each.
    fn read(&mut self, ctx: &egui::Context) -> Vec<Act> {
        use egui::Key;
        const KEYS: [(Key, Act); 17] = [
            (Key::ArrowUp, Act::Up),
            (Key::ArrowDown, Act::Down),
            (Key::ArrowLeft, Act::Left),
            (Key::ArrowRight, Act::Right),
            (Key::Enter, Act::Ok),
            (Key::Escape, Act::Back),
            (Key::BrowserBack, Act::Back),
            (Key::Backspace, Act::Erase),
            (Key::Tab, Act::Menu),
            (Key::F1, Act::Menu),
            (Key::Space, Act::Pause),
            (Key::F7, Act::Previous),
            (Key::F8, Act::Pause),
            (Key::F9, Act::Next),
            (Key::PageUp, Act::SkipBack),
            (Key::PageDown, Act::SkipForward),
            (Key::End, Act::Next),
        ];
        let (now, focused) = ctx.input(|i| (i.time, i.focused));
        let mut all: Vec<(Act, From)> = self.pads.rx.try_iter().collect();
        if !focused {
            all.clear(); // a controller is for whatever is in front
        }
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e
                    && !modifiers.command
                    && !modifiers.alt
                    && let Some(k) = KEYS.iter().find(|k| k.0 == *key)
                {
                    all.push((k.1, From::Keys));
                }
            }
        });
        let acts: Vec<Act> = all.into_iter().filter(|(a, f)| self.echo.is_new(*a, *f, now)).map(|a| a.0).collect();
        let (delta, scroll, side) = ctx.input(|i| (i.pointer.delta(), notches(&i.events), i.pointer.button_pressed(egui::PointerButton::Extra1)));
        self.moved = delta.length() > 0.0;
        if self.moved {
            self.mouse = true;
        } else if !acts.is_empty() {
            self.mouse = false;
        }
        let mut acts = acts;
        // The wheel walks through the rows.
        self.wheel += scroll;
        // One row at a time: some mice send one notch as several, and a spin would fly past.
        if self.wheel.abs() >= 1.0 {
            if now - self.wheeled > 0.12 {
                acts.push(if self.wheel > 0.0 { Act::Up } else { Act::Down });
                self.wheeled = now;
            }
            self.wheel = 0.0;
        }
        self.steady = (self.steady || self.moved) && acts.is_empty();
        if side {
            acts.push(Act::Back);
        }
        acts
    }

    /// The mouse over something: (it selects it, it was clicked).
    pub fn touch(&self, ui: &Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> (bool, bool) {
        // (Not focusable: the selection here is ours, not egui's.)
        let resp = ui.interact(r.intersect(ui.clip_rect()), Id::unique(("big", id)), Sense::CLICK);
        (self.moved && resp.contains_pointer(), resp.clicked())
    }

    pub fn select(&mut self, key: &str, rows: &[Row], row: usize, col: usize) {
        self.places.entry(key.to_owned()).or_default().set(rows, row, col);
    }

    /// Where something scrolls to: `to`, unless only the mouse moved.
    pub fn scroll_to(&self, ctx: &egui::Context, id: Id, to: f32) -> f32 {
        let id = id.with("to");
        if self.steady {
            return ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
        }
        ctx.data_mut(|d| d.insert_temp(id, to));
        to
    }

    pub fn shapes(&self) -> bool {
        self.pads.shapes.load(Ordering::Relaxed)
    }
}

/// Follows `to` smoothly, whatever the frame rate.
pub fn glide(ctx: &egui::Context, id: Id, to: f32, speed: f32) -> f32 {
    let from: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(to);
    let dt = ctx.input(|i| i.stable_dt).min(0.05);
    let v = from + (to - from) * (1.0 - (-dt * speed).exp());
    let v = if (to - v).abs() < 0.3 { to } else { v };
    if v != to {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, v));
    v
}

/// A picture over `r`, fetched for `size` (so growing when it's selected doesn't fetch it again).
fn art(app: &mut App, p: &egui::Painter, r: Rect, size: egui::Vec2, pic: Option<&Pic>, radius: f32, focus: f32) -> bool {
    let shown = pic.and_then(|pic| app.images.get(p.ctx(), pic, size));
    let alpha = shown.as_ref().map(|s| s.alpha).unwrap_or(0.0);
    if alpha < 1.0 {
        p.rect_filled(r, radius, Color32::from_rgb(0x2e, 0x30, 0x32));
    }
    let Some(s) = shown else { return false };
    let (have, want) = (s.size.x / s.size.y, r.width() / r.height());
    let uv = if have > want {
        Rect::from_min_size(pos2((1.0 - want / have) / 2.0, 0.0), vec2(want / have, 1.0))
    } else {
        Rect::from_min_size(pos2(0.0, (1.0 - have / want) * focus), vec2(1.0, have / want))
    };
    p.add(Shape::Rect(RectShape::filled(r, radius, white(alpha)).with_texture(s.tex, uv)));
    true
}

/// What's selected lifts off the page and has the amber edge.
fn lift(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, r: Rect, on: bool, by: f32) -> (Rect, f32) {
    let t = ui.ctx().animate_bool_with_time(Id::unique(("lift", id)), on, 0.13);
    let r = r.expand2(vec2(by, by * r.height() / r.width()) * t);
    if t > 0.0 {
        let s = egui::Shadow { offset: [0, 10], blur: 34, spread: 0, color: Color32::from_black_alpha((150.0 * t) as u8) };
        ui.painter().add(s.as_shape(r, 10.0));
    }
    (r, t)
}

fn edge(p: &egui::Painter, r: Rect, radius: f32, t: f32) {
    if t > 0.0 {
        p.rect_stroke(r, radius, Stroke::new(5.0, AMBER.gamma_multiply(t)), StrokeKind::Outside);
    }
}

/// A button with a word, an icon, or both. Selected it's amber.
pub fn pill(ui: &Ui, r: Rect, i: Option<Icon>, label: &str, on: bool, id: impl std::hash::Hash + std::fmt::Debug) {
    let t = ui.ctx().animate_bool_with_time(Id::unique(("pill", id)), on, 0.1);
    let p = ui.painter();
    p.rect_filled(r, 12.0, lerp(white(0.12), AMBER, t));
    let color = lerp(TEXT, INK, t);
    let w = text_width(p, label, 24.0, Weight::Medium).min(r.width() - 24.0);
    let gap = if i.is_some() && !label.is_empty() { 14.0 } else { 0.0 };
    let iw = if i.is_some() { 24.0 } else { 0.0 };
    let x = r.center().x - (w + gap + iw) / 2.0;
    if let Some(i) = i {
        icon(p, pos2(x + 12.0, r.center().y), 24.0, i, color);
    }
    text(p, pos2(x + iw + gap, r.center().y), Align2::LEFT_CENTER, label, 24.0, Weight::Medium, color, r.width() - 24.0);
}

pub fn pill_width(p: &egui::Painter, i: Option<Icon>, label: &str) -> f32 {
    let w = if label.is_empty() { 0.0 } else { text_width(p, label, 24.0, Weight::Medium) };
    w + if i.is_some() { 24.0 } else { 0.0 } + if i.is_some() && !label.is_empty() { 14.0 } else { 0.0 } + 52.0
}

/// How large to draw the TV's canvas on a screen of this size (in the system's own units): all of
/// it always fits, 1920 × 1080 on anything as wide as that.
pub fn big_scale(size: egui::Vec2) -> f32 {
    (size.x / 1920.0).min(size.y / 1080.0).clamp(0.3, 4.0)
}

/// How wide the rail is, folded (0) to unfolded (1).
fn rail_width(t: f32) -> f32 {
    96.0 + 300.0 * t
}

/// How visible a name (the logo's, a place's) is while the rail unfolds: not at all until there's room
/// for the whole word (it ends at `end`), so it's never seen cut off.
fn name_shown(t: f32, end: f32) -> f32 {
    let from = ((end - rail_width(0.0)) / (rail_width(1.0) - rail_width(0.0))).clamp(0.0, 0.95);
    ((t - from) / (1.0 - from)).clamp(0.0, 1.0)
}

/// The height of one place on the rail.
const PITCH: f32 = 74.0;

/// Where the rail's place `n` starts: the last `foot` ones always stand at the bottom, the others
/// start at the top and scroll.
fn rail_row(n: usize, count: usize, foot: usize, scroll: f32, top: f32, bottom: f32) -> f32 {
    if n + foot >= count { bottom - (count - n) as f32 * PITCH } else { top + n as f32 * PITCH - scroll }
}

/// The logo: a line that rolls back into a reel. Drawn, so it's sharp at any size.
fn logo(p: &egui::Painter, c: egui::Pos2, size: f32) {
    let k = size / 52.0;
    let at = |x: f32, y: f32| c + vec2(x - 26.0, y - 26.0) * k;
    let mut line = vec![at(6.0, 44.0)];
    // From the bottom of the circle, over the right and the top, to its left.
    line.extend((0..=54).map(|n| {
        let a = (90.0 - n as f32 * 5.0).to_radians();
        at(28.5 + 18.5 * a.cos(), 25.5 + 18.5 * a.sin())
    }));
    for end in [line[0], line[line.len() - 1]] {
        p.circle_filled(end, 2.75 * k, TEXT);
    }
    p.add(egui::Shape::line(line, Stroke::new(6.0 * k, TEXT)));
    p.circle_filled(at(28.5, 25.5), 6.0 * k, AMBER);
}

/// The places on the rail, from the top.
enum Place {
    Go(Icon, String, Box<Page>),
    Playing(String),
}

impl App {
    /// Changes between big picture and the desktop view.
    pub fn set_big(&mut self, ctx: &egui::Context, on: bool) {
        self.config.big = on;
        self.config.save();
        self.big.started = on;
        self.big.sheet = None;
        self.big.rail = None;
        self.big.music_away = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    /// In the desktop view: a press of Menu / Options on a controller opens big picture.
    pub fn watch_for_controller(&mut self, ctx: &egui::Context) {
        let started = self.big.pads.rx.try_iter().any(|a| a.0 == Act::Pause);
        if started && ctx.input(|i| i.focused) && !self.player.covers_window() {
            self.set_big(ctx, true);
        }
    }

    pub fn big_picture(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        if !self.big.started {
            self.big.started = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
        let zoom = big_scale(ctx.content_rect().size() * ctx.zoom_factor()) * self.config.zoom;
        if (zoom - ctx.zoom_factor()).abs() > 0.002 {
            ctx.set_zoom_factor(zoom);
        }
        self.images.begin_frame(&ctx);
        // What a field of the desktop view left selected must not take our keys.
        ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F11)) {
            self.toggle_fullscreen(&ctx);
        }
        let mut acts = self.big.read(&ctx);
        let full = ctx.content_rect();
        let mut ui = root.new_child(egui::UiBuilder::new().max_rect(full).id_salt("big"));
        let ui = &mut ui;
        window::top(ui);
        if self.dialog.is_some() && acts.iter().any(|a| matches!(a, Act::Ok | Act::Back | Act::Erase)) {
            self.dialog = None;
            acts.clear();
        }
        let sheet = self.sheet_acts(&mut acts);

        let mut quiet = false;
        if self.big_player_covers() {
            quiet = self.big_player(ui, &acts);
        } else if self.signin.is_some() {
            ui.painter().rect_filled(full, 0.0, BG);
            self.big_sign_in(ui, &acts);
        } else {
            ui.painter().rect_filled(full, 0.0, BG);
            self.big_pages(ui, acts);
            ctx.request_repaint_after(std::time::Duration::from_secs(20)); // the clock
        }
        self.draw_sheet(ui, sheet);
        self.big_dialog(ui);
        self.big_toast(ui);
        if !self.big.mouse {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        window::frame(ui, quiet || !self.big.mouse);
    }

    fn big_pages(&mut self, ui: &mut Ui, mut acts: Vec<Act>) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let path = self.nav.path();
        let page = path.last().cloned().unwrap_or(Page::Home);
        let key = pages::key_of(&page);
        if self.big.page.0 != key {
            self.big.page = (key, now);
        }
        let on_rail = !matches!(page, Page::Detail(_) | Page::Person(..)) || path.len() == 1;
        let places = self.rail_places();
        if let Some(at) = self.big.rail {
            self.rail_acts(&places, at, &path, &acts, &ctx);
            acts.clear();
        } else if acts.iter().any(|a| matches!(a, Act::Back)) || (!matches!(page, Page::Search) && acts.contains(&Act::Erase)) {
            acts.clear();
            if path.len() > 1 {
                self.nav.back();
            } else {
                self.open_rail(&places, &path);
            }
        }
        self.store.get(&Query::Me); // (tells when the sign-in has ended)
        // (Its own layer of the drawing: a page narrows where it draws, the rail mustn't.)
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).id_salt("page"));
        let left = self.big_page(&mut inner, &page, acts);
        if left && on_rail {
            self.open_rail(&places, &path);
        }
        if on_rail {
            self.draw_rail(ui, &places, &path);
        }
        self.hints(ui, &page);
    }

    // ----- The rail -----

    fn rail_places(&mut self) -> Vec<Place> {
        let mut all = vec![Place::Go(Icon::Search, "Search".into(), Box::new(Page::Search)), Place::Go(Icon::Home, "Home".into(), Box::new(Page::Home))];
        for v in self.views() {
            let i = match v.collection.as_str() {
                "movies" | "homevideos" | "musicvideos" => Icon::Film,
                "tvshows" => Icon::Tv,
                "music" => Icon::Music,
                "boxsets" => Icon::Grid,
                _ => Icon::Film,
            };
            all.push(Place::Go(i, v.name.clone(), Box::new(Page::Library(v))));
        }
        if self.player.active() {
            all.push(Place::Playing("Now playing".into()));
        }
        all.push(Place::Go(Icon::Gear, "Settings".into(), Box::new(Page::Settings)));
        all
    }

    fn here(places: &[Place], path: &[Page]) -> usize {
        places.iter().position(|p| matches!(p, Place::Go(_, _, g) if path.first().is_some_and(|h| h.same(g)))).unwrap_or(1)
    }

    fn open_rail(&mut self, places: &[Place], path: &[Page]) {
        self.big.rail = Some(Self::here(places, path));
    }

    fn rail_acts(&mut self, places: &[Place], mut at: usize, path: &[Page], acts: &[Act], ctx: &egui::Context) {
        at = at.min(places.len() - 1);
        for a in acts {
            match a {
                Act::Up => at = at.saturating_sub(1),
                Act::Down => at = (at + 1).min(places.len() - 1),
                Act::Ok => return self.go_to(&places[at]),
                Act::Right => return self.big.rail = None,
                Act::Back | Act::Erase if path == [Page::Home] => return self.leaving(ctx),
                Act::Back | Act::Erase => return self.go_to(&places[1]),
                _ => {}
            }
        }
        self.big.rail = Some(at);
    }

    fn go_to(&mut self, p: &Place) {
        self.big.rail = None;
        match p {
            Place::Go(_, _, page) => self.nav.root((**page).clone()),
            Place::Playing(_) => self.big.music_away = false,
        }
    }

    fn leaving(&mut self, ctx: &egui::Context) {
        let mut s = Sheet::new("Leave big picture?");
        s.add("Stay here", false, |_| {});
        let c = ctx.clone();
        s.add("Desktop view", false, move |app| app.set_big(&c, false));
        let c = ctx.clone();
        s.add("Close Rollback", false, move |_| c.send_viewport_cmd(egui::ViewportCommand::Close));
        self.big.sheet = Some(s);
    }

    fn draw_rail(&mut self, ui: &mut Ui, places: &[Place], path: &[Page]) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let open = self.big.rail.is_some();
        let t = ctx.animate_bool_with_time_and_easing(Id::unique("rail"), open, 0.2, egui::emath::easing::cubic_out);
        if t > 0.0 {
            ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((110.0 * t) as u8));
        }
        let r = Rect::from_min_max(pos2(24.0, 40.0), pos2(24.0 + rail_width(t), full.bottom() - 40.0));
        let p = ui.painter().with_clip_rect(r.expand(60.0));
        if t > 0.0 {
            let s = egui::Shadow { offset: [0, 12], blur: 50, spread: 0, color: Color32::from_black_alpha((150.0 * t) as u8) };
            p.add(s.as_shape(r, 24.0));
        }
        p.rect_filled(r, 24.0, lerp(Color32::from_rgba_unmultiplied(0x2a, 0x2c, 0x2e, 205), PANEL, t));
        p.rect_stroke(r, 24.0, Stroke::new(1.0, white(0.07)), StrokeKind::Inside);
        let p = p.with_clip_rect(r);
        // The logo, and unfolded the name after it.
        let y = r.top() + 60.0;
        logo(&p, pos2(72.0, y), 50.0);
        let x = 114.0;
        let shown = name_shown(t, x + text_width(&p, "rollback", 38.0, Weight::Bold) + 12.0 - r.left());
        if shown > 0.0 {
            let x = x - 12.0 * (1.0 - shown);
            let w = text(&p, pos2(x, y), Align2::LEFT_CENTER, "rollbac", 38.0, Weight::Bold, white(shown), 300.0).right();
            text(&p, pos2(w, y), Align2::LEFT_CENTER, "k", 38.0, Weight::Bold, AMBER.gamma_multiply(shown), 60.0);
        }

        let here = Self::here(places, path);
        let (top, bottom) = (r.top() + 124.0, r.bottom() - 74.0);
        // Settings, and what's playing, always stand at the bottom.
        let foot = places.iter().filter(|p| matches!(p, Place::Playing(_) | Place::Go(Icon::Gear, ..))).count();
        let line = bottom - foot as f32 * PITCH - 12.0;
        p.hline(r.left() + 20.0..=r.right() - 20.0, line, Stroke::new(1.0, white(0.12)));
        let id = Id::unique("rail-scroll");
        let was: f32 = ctx.data(|d| d.get_temp(id.with("to"))).unwrap_or(0.0);
        let at = self.big.rail.unwrap_or(here).min(places.len() - 1);
        let to = if at + foot < places.len() { keep_in_view(was, at as f32 * PITCH, PITCH, line - 8.0 - top, 0.0) } else { was };
        ctx.data_mut(|d| d.insert_temp(id.with("to"), to));
        let scroll = glide(&ctx, id, to, 16.0);
        let area = Rect::from_min_max(pos2(r.left(), top), pos2(r.right(), bottom));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("rail"));
        for (n, place) in places.iter().enumerate() {
            let y = rail_row(n, places.len(), foot, scroll, top, bottom);
            let q = Rect::from_min_size(pos2(r.left() + 12.0, y), vec2(r.width() - 24.0, PITCH - 8.0));
            let part = if n + foot < places.len() { area.with_max_y(line - 1.0) } else { area };
            if !part.intersects(q) {
                continue;
            }
            inner.set_clip_rect(part);
            let (i, name) = match place {
                Place::Go(i, n, _) => (*i, n),
                Place::Playing(n) => (Icon::Sound, n),
            };
            let chosen = open && n == at;
            if chosen {
                inner.painter().rect_filled(q, 16.0, AMBER);
            } else if n == here {
                inner.painter().rect_filled(q, 16.0, AMBER.gamma_multiply(0.18 * (1.0 - t)));
            }
            let color = match (chosen, n == here) {
                (true, _) => INK,
                (_, true) => AMBER,
                _ => white(0.75),
            };
            let c = pos2(72.0, q.center().y);
            icon(inner.painter(), c, 29.0, i, color);
            let end = 114.0 + text_width(inner.painter(), name, 27.0, Weight::Medium).min(290.0) + 12.0 - r.left();
            let shown = name_shown(t, end);
            if shown > 0.0 {
                let color = if chosen { INK } else { TEXT };
                text(inner.painter(), pos2(114.0, c.y), Align2::LEFT_CENTER, name, 27.0, Weight::Medium, color.gamma_multiply(shown), 290.0);
            }
            let (over, clicked) = self.big.touch(&inner, q, ("rail", n));
            if over {
                self.big.rail = Some(n);
            }
            if clicked {
                self.go_to(place);
            }
        }
        // The mouse left it again.
        if open && self.big.moved && ctx.input(|i| i.pointer.hover_pos()).is_some_and(|m| m.x > r.right() + 40.0) {
            self.big.rail = None;
        }
        if let Some(s) = crate::player::big::now_text() {
            text(&p, pos2(72.0 + 10.0 * t, r.bottom() - 46.0), Align2::CENTER_CENTER, &s, 22.0, Weight::Medium, white(0.8), 96.0);
        }
    }

    // ----- Lists that slide in -----

    /// Walks the open sheet; what it did isn't for the page under it.
    fn sheet_acts(&mut self, acts: &mut Vec<Act>) -> Option<Sheet> {
        let mut s = self.big.sheet.take()?;
        for a in std::mem::take(acts) {
            match a {
                Act::Up => s.at = s.at.saturating_sub(1),
                Act::Down => s.at = (s.at + 1).min(s.items.len().max(1) - 1),
                Act::Ok => {
                    if !self.choose(&s) {
                        return None;
                    }
                }
                Act::Back | Act::Erase | Act::Left | Act::Menu => return None,
                _ => {}
            }
        }
        self.big.sheet = Some(s.clone());
        Some(s)
    }

    /// Runs the chosen line. Whether the sheet stays.
    fn choose(&mut self, s: &Sheet) -> bool {
        let Some(l) = s.items.get(s.at).cloned() else { return false };
        (l.run)(self);
        l.stays
    }

    fn draw_sheet(&mut self, ui: &mut Ui, shown: Option<Sheet>) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let t = ctx.animate_bool_with_time_and_easing(Id::unique("sheet"), shown.is_some(), 0.16, egui::emath::easing::cubic_out);
        let Some(mut s) = shown else { return };
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("sheet"));
        let ui = &mut ui;
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((120.0 * t) as u8));
        let (_, outside) = self.big.touch(ui, full, "outside");
        let r = Rect::from_min_size(pos2(full.right() - 24.0 - 560.0 + 80.0 * (1.0 - t), full.top() + 40.0), vec2(560.0, full.height() - 80.0));
        ui.set_opacity(t);
        ui.painter().rect_filled(r, 24.0, PANEL);
        ui.painter().rect_stroke(r, 24.0, Stroke::new(1.0, white(0.07)), StrokeKind::Inside);
        let (_, inside) = self.big.touch(ui, r, "inside");
        text(ui.painter(), pos2(r.left() + 40.0, r.top() + 60.0), Align2::LEFT_CENTER, &s.title, 30.0, Weight::Medium, TEXT, r.width() - 80.0);
        let area = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + 108.0), pos2(r.right() - 16.0, r.bottom() - 20.0));
        ui.set_clip_rect(area);
        let pitch = 68.0;
        let to = keep_in_view(0.0, s.at as f32 * pitch, pitch, area.height(), pitch);
        let to = to.min((s.items.len() as f32 * pitch - area.height()).max(0.0));
        let scroll = glide(&ctx, Id::unique(("sheet", &s.title)), to, 16.0);
        let mut chosen = false;
        for n in 0..s.items.len() {
            let q = Rect::from_min_size(pos2(area.left(), area.top() + n as f32 * pitch - scroll), vec2(area.width(), pitch - 6.0));
            if !area.intersects(q) {
                continue;
            }
            let (l, on) = (&s.items[n], n == s.at);
            if on {
                ui.painter().rect_filled(q, 12.0, AMBER);
            }
            let color = if on { INK } else { TEXT };
            text(ui.painter(), pos2(q.left() + 24.0, q.center().y), Align2::LEFT_CENTER, &l.label, 24.0, Weight::Medium, color, q.width() - 90.0);
            if l.on {
                icon(ui.painter(), pos2(q.right() - 34.0, q.center().y), 22.0, Icon::Tick, if on { INK } else { AMBER });
            }
            let (over, clicked) = self.big.touch(ui, q, ("sheet", n));
            if over || clicked {
                s.at = n;
            }
            chosen |= clicked;
        }
        // (Unless it opened another one meanwhile.)
        if chosen {
            self.big.sheet = None;
            if self.choose(&s) && self.big.sheet.is_none() {
                self.big.sheet = Some(s);
            }
        } else if outside && !inside {
            self.big.sheet = None;
        } else if let Some(open) = &mut self.big.sheet {
            open.at = s.at;
        }
    }

    /// Y / Triangle on something: what can be done with it.
    pub fn sheet_for(&mut self, i: &Item) {
        let mut s = Sheet::new(&i.name);
        let me = i.clone();
        if i.kind != Kind::Person {
            s.add(if i.position > 0.0 { "Resume" } else { "Play" }, false, move |app| app.big_play(&me));
        }
        if i.position > 0.0 {
            let me = Item { position: 0.0, ..i.clone() };
            s.add("Play from the start", false, move |app| app.big_play(&me));
        }
        if matches!(i.kind, Kind::Series | Kind::Season | Kind::Album | Kind::BoxSet | Kind::Artist) {
            let me = i.clone();
            s.add("Shuffle", false, move |app| app.play(&me, true));
        }
        let me = i.clone();
        if i.kind != Kind::Audio {
            s.add("Details", false, move |app| app.nav.open(Page::of(&me)));
        }
        if i.kind == Kind::Episode && !i.series_id.is_empty() {
            let show = Item { id: i.series_id.clone(), name: i.series_name.clone(), kind: Kind::Series, ..Default::default() };
            s.add("Go to the show", false, move |app| app.nav.open(Page::Detail(show.clone())));
        }
        if matches!(i.kind, Kind::Movie | Kind::Series | Kind::Season | Kind::Episode) {
            let me = i.clone();
            s.add(if i.played { "Mark as not watched" } else { "Mark as watched" }, false, move |app| app.set_played(&me, !me.played));
        }
        let me = i.clone();
        s.add(if i.favorite { "Remove from favourites" } else { "Add to favourites" }, false, move |app| app.set_favorite(&me, !me.favorite));
        if i.kind != Kind::Person {
            let me = i.clone();
            s.add("Add to the queue", false, move |app| app.queue(&me, false));
        }
        self.big.sheet = Some(s);
    }

    pub fn big_play(&mut self, i: &Item) {
        self.big.music_away = false;
        self.big.osd = Osd { shown: -100.0, timeline: false, at: 5, scrub: None };
        self.play(i, false);
    }

    // ----- Small things on top -----

    fn big_dialog(&mut self, ui: &mut Ui) {
        // (The desktop view's own dialogs, open while changing over, don't belong here.)
        let Some(Dialog::Error(s)) = &self.dialog else { return self.dialog = None };
        let s = s.clone();
        let full = ui.max_rect();
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("dialog"));
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha(170));
        let g = layout(ui.painter(), &s, 26.0, Weight::Regular, TEXT, 720.0, 8, 38.0);
        let r = Rect::from_center_size(full.center(), vec2(840.0, g.size().y + 210.0));
        ui.painter().rect_filled(r, 24.0, PANEL);
        ui.painter().galley(r.min + vec2(60.0, 56.0), g, TEXT);
        let b = Rect::from_min_size(pos2(r.right() - 220.0, r.bottom() - 108.0), vec2(160.0, 64.0));
        pill(&ui, b, None, "OK", true, "dialog-ok");
        self.big.touch(&ui, full, "dialog");
        if self.big.touch(&ui, b, "dialog-ok").1 {
            self.dialog = None;
        }
        ui.set_opacity(1.0);
    }

    fn big_toast(&mut self, ui: &Ui) {
        let Some((s, at)) = &self.toast else { return };
        let t = at.elapsed().as_secs_f32();
        if t > 4.0 {
            self.toast = None;
            return;
        }
        let a = (t / 0.12).min(1.0) * ((4.0 - t) / 0.3).min(1.0);
        let (p, full) = (ui.painter(), ui.max_rect());
        let w = text_width(p, s, 24.0, Weight::Medium).min(1200.0);
        let r = Rect::from_center_size(pos2(full.center().x, full.bottom() - 90.0), vec2(w + 72.0, 68.0));
        p.rect_filled(r, 34.0, Color32::from_rgb(0x3a, 0x3c, 0x3f).gamma_multiply(a));
        text(p, r.center(), Align2::CENTER_CENTER, s, 24.0, Weight::Medium, white(a), 1200.0);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    /// Which button does what, for a moment after a page opened.
    fn hints(&mut self, ui: &Ui, page: &Page) {
        let since = ui.input(|i| i.time) - self.big.page.1;
        if since > 6.0 || self.big.mouse || self.big.rail.is_some() || self.big.sheet.is_some() {
            return;
        }
        let ok = if matches!(page, Page::Home) { "Play" } else { "Select" };
        let list = [(Act::Ok, ok), (Act::Menu, "More"), (Act::Back, if self.nav.path().len() > 1 { "Back" } else { "Menu" })];
        let a = ((6.0 - since) / 0.4).min(1.0).min(since / 0.4) as f32;
        let full = ui.max_rect();
        let p = ui.painter();
        let width: f32 = list.iter().map(|l| 34.0 + 10.0 + text_width(p, l.1, 20.0, Weight::Medium) + 28.0).sum();
        let r = Rect::from_min_size(pos2(full.right() - width - 48.0, full.bottom() - 76.0), vec2(width + 24.0, 52.0));
        p.rect_filled(r, 26.0, Color32::from_rgba_unmultiplied(0x24, 0x26, 0x28, 235).gamma_multiply(a));
        let mut x = r.left() + 34.0;
        for (act, label) in list {
            glyph(p, pos2(x, r.center().y), act, self.big.shapes(), a);
            x = text(p, pos2(x + 26.0, r.center().y), Align2::LEFT_CENTER, label, 20.0, Weight::Medium, white(a), 300.0).right() + 45.0;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(if (0.5..5.5).contains(&since) { 100 } else { 16 }));
    }

    /// The page's background: the colours of what's selected, once the selection rests on it.
    fn wash(&mut self, ui: &Ui, pic: Option<Pic>) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let w = &mut self.big.wash;
        if w.wish != pic {
            (w.wish, w.wished) = (pic, now);
        }
        if w.now != w.wish {
            if now - w.wished > 0.18 {
                w.before = w.now.take();
                (w.now, w.since) = (w.wish.clone(), now);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        let t = ((now - w.since) / 0.5).clamp(0.0, 1.0) as f32;
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (before, after) = (w.before.clone(), w.now.clone());
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for (pic, a) in [(before, 1.0), (after, t)] {
            if let Some(s) = pic.and_then(|p| self.images.blurred(&ctx, &p)) {
                ui.painter().image(s.tex, ui.max_rect(), uv, white(s.alpha * a));
            }
        }
    }
}

/// A controller's button, as printed on it.
pub fn glyph(p: &egui::Painter, c: egui::Pos2, a: Act, shapes: bool, alpha: f32) {
    p.circle_filled(c, 17.0, white(0.16 * alpha));
    let line = Stroke::new(2.4, white(alpha));
    match (shapes, a) {
        (true, Act::Ok) => {
            for (x, y) in [(6.5, 6.5), (6.5, -6.5)] {
                p.line_segment([c - vec2(x, y), c + vec2(x, y)], line);
            }
        }
        (true, Act::Back) => {
            p.circle_stroke(c, 7.5, line);
        }
        (true, Act::Menu) => {
            p.add(Shape::closed_line(vec![c + vec2(0.0, -8.5), c + vec2(8.0, 5.5), c + vec2(-8.0, 5.5)], line));
        }
        _ => {
            let s = match a {
                Act::Ok => "A",
                Act::Back => "B",
                _ => "Y",
            };
            text(p, c, Align2::CENTER_CENTER, s, 19.0, Weight::Bold, white(alpha), 40.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tv_canvas_always_fits() {
        assert_eq!(big_scale(vec2(1920.0, 1080.0)), 1.0);
        assert_eq!(big_scale(vec2(3840.0, 2160.0)), 2.0);
        assert!((big_scale(vec2(1280.0, 800.0)) - 2.0 / 3.0).abs() < 0.001, "Steam Deck: as wide as it is");
        assert_eq!(big_scale(vec2(3440.0, 1440.0)), 1440.0 / 1080.0, "ultrawide: as high as it is");
    }

    #[test]
    fn the_rail_never_shows_a_cut_off_name() {
        for end in [200.0, 260.0, 380.0] {
            assert_eq!(name_shown(0.0, end), 0.0, "folded: only the logo");
            assert_eq!(name_shown(1.0, end), 1.0, "unfolded: the whole name");
            for t in (0..=100).map(|n| n as f32 / 100.0) {
                assert!(name_shown(t, end) == 0.0 || rail_width(t) >= end, "at {t} the name ends at {end}, the rail at {}", rail_width(t));
            }
        }
    }

    #[test]
    fn settings_always_stands_at_the_bottom_of_the_rail() {
        // Twenty libraries, scrolled or not: the last place stays where it is, the others move.
        for scroll in [0.0, 300.0] {
            assert_eq!(rail_row(22, 23, 1, scroll, 100.0, 900.0), 900.0 - PITCH);
            assert_eq!(rail_row(21, 23, 2, scroll, 100.0, 900.0), 900.0 - 2.0 * PITCH, "with something playing");
            assert_eq!(rail_row(2, 23, 1, scroll, 100.0, 900.0), 100.0 + 2.0 * PITCH - scroll);
        }
    }
}
