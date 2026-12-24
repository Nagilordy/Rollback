//! The window: where you are, the sidebar, and what every page shares.

#[cfg(feature = "bigpicture")]
#[path = "big/mod.rs"]
pub mod big;

use crate::window;
use crate::{
    api::{Api, Query},
    images::{Images, Pic},
    model::{Item, Json, Kind},
    player::Player,
    signin::SignIn,
    store::{Config, Msg, Store, Then},
    ui::{self, *},
};
use egui::{Align2, Color32, Key, Modifiers, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use std::time::Instant;

pub const LEFT: f32 = 384.0; // where pages start
// The sidebar: large enough to read and hit in a 1600 wide window too, where the design is drawn
// smaller. Windows asks for text of 14 and controls of 32 to 40 there.
const SEARCH: f32 = 44.0;
const ROW: f32 = 48.0;
const MENU_TEXT: f32 = 17.0;
pub const EDGE: f32 = 32.0;
pub const GAP: f32 = 32.0;
/// The design's canvas. Its layout is kept on any window by scaling it, within reason.
const CANVAS: f32 = 1920.0;

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    Home,
    Library(Item),
    Detail(Item),
    Person(String, String),
    Search,
    Settings,
}

impl Page {
    /// What a click on an item opens.
    pub fn of(i: &Item) -> Page {
        match i.kind {
            Kind::Person => Page::Person(i.id.clone(), i.name.clone()),
            _ => Page::Detail(i.clone()),
        }
    }
    pub fn title(&self) -> &str {
        match self {
            Page::Home => "Home",
            Page::Search => "Search",
            Page::Settings => "Settings",
            Page::Library(i) | Page::Detail(i) => &i.name,
            Page::Person(_, n) => n,
        }
    }
    /// The same place (an item may have changed since).
    fn same(&self, o: &Page) -> bool {
        match (self, o) {
            (Page::Library(a), Page::Library(b)) | (Page::Detail(a), Page::Detail(b)) => a.id == b.id,
            _ => self == o,
        }
    }
}

/// The pages behind the current one, newest last. Each remembers how it was reached, which is the
/// path shown at its top: Anime › Hell Girl › Fourth Twilight.
#[derive(Default)]
pub struct Nav {
    stack: Vec<Vec<Page>>,
}

impl Nav {
    pub fn path(&self) -> Vec<Page> {
        self.stack.last().cloned().unwrap_or(vec![Page::Home])
    }
    /// Starts over at a page of the sidebar.
    pub fn root(&mut self, p: Page) {
        if self.path().len() == 1 && self.path()[0].same(&p) {
            return;
        }
        self.stack.push(vec![p]);
        self.trim();
    }
    pub fn open(&mut self, p: Page) {
        let mut path = self.path();
        if path.last().is_some_and(|l| l.same(&p)) {
            return;
        }
        if path == [Page::Home] || matches!(p, Page::Person(..)) && path.len() > 2 {
            path = path.into_iter().take(1).collect();
        }
        path.push(p);
        self.stack.push(path);
        self.trim();
    }
    /// Back up the path shown at the top.
    pub fn up_to(&mut self, i: usize) {
        let path = self.path();
        self.stack.push(path[..=i].to_vec());
        self.trim();
    }
    pub fn back(&mut self) -> bool {
        self.stack.pop().is_some()
    }
    fn trim(&mut self) {
        if self.stack.len() > 100 {
            self.stack.remove(0);
        }
    }
}

pub enum Dialog {
    Edit { id: String, name: String, original: String, year: String, genres: String, overview: String },
    Error(String),
}

pub struct App {
    pub config: Config,
    pub store: Store,
    pub images: Images,
    pub nav: Nav,
    pub player: Player,
    pub signin: Option<SignIn>,
    pub dialog: Option<Dialog>,
    pub search: String,
    pub searched: (String, f64),
    pub admin: bool,
    /// The parts of the page's area not covered by the music bar.
    pub bottom: f32,
    toast: Option<(String, Instant)>,
    focus_lost: Option<Instant>,
    #[cfg(feature = "bigpicture")]
    pub big: big::Big,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> App {
        let ctx = &cc.egui_ctx;
        ui::set_fonts(ctx, vec![]);
        ctx.set_theme(egui::Theme::Dark);
        ctx.all_styles_mut(|s| {
            s.visuals.panel_fill = BG;
            s.visuals.selection.bg_fill = Color32::from_rgb(0x7a, 0x55, 0x08);
            s.visuals.popup_shadow = egui::Shadow::NONE;
            s.visuals.window_fill = Color32::from_rgb(0x2b, 0x2d, 0x2f);
            s.visuals.window_stroke = Stroke::new(1.0, white(0.08));
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.4;
            s.spacing.scroll = egui::style::ScrollStyle { bar_width: 8.0, floating_allocated_width: 0.0, ..egui::style::ScrollStyle::floating() };
            s.text_styles.insert(egui::TextStyle::Body, font(14.0, Weight::Regular));
        });
        ctx.options_mut(|o| {
            o.zoom_with_keyboard = false; // done here, together with the canvas' own scale
            o.input_options.line_scroll_speed = 90.0;
        });
        let config = Config::load();
        let api = config.api();
        let store = Store::new(ctx, api);
        let images = Images::new(store.api.clone());
        std::thread::spawn(|| {
            crate::store::tidy_cache(&crate::store::dir("cache").join("pictures"), 1 << 30);
            crate::store::tidy_cache(&crate::store::dir("cache").join("data"), 100 << 20);
        });
        App {
            signin: config.token.is_empty().then(|| SignIn::new(&config)),
            player: Player::new(cc, &config),
            config,
            store,
            images,
            nav: Nav::default(),
            dialog: None,
            search: String::new(),
            searched: (String::new(), 0.0),
            admin: false,
            bottom: 0.0,
            toast: None,
            focus_lost: None,
            #[cfg(feature = "bigpicture")]
            big: big::Big::new(ctx),
        }
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    pub fn signed_in(&mut self) {
        self.store.change_user(self.config.api());
        self.images.clear(self.store.api.clone());
        self.nav = Nav::default();
        self.signin = None;
        self.search.clear();
    }

    pub fn sign_out(&mut self) {
        self.stop_playing();
        let api = self.store.api.clone();
        std::thread::spawn(move || api.sign_out());
        self.config.token.clear();
        self.config.user_id.clear();
        self.config.save();
        self.store.change_user(self.config.api());
        self.nav = Nav::default();
        self.signin = Some(SignIn::new(&self.config));
    }

    /// Runs something on the server; then says so (or what went wrong) and brings pages up to date.
    pub fn change<T: 'static>(&self, done: &str, work: impl FnOnce(&Api) -> crate::api::Result<T> + Send + 'static) {
        let done = done.to_owned();
        self.store.run(move |api| {
            let r = work(api).map(|_| ());
            Box::new(move |app: &mut App| {
                match r {
                    Ok(()) if done.is_empty() => {}
                    Ok(()) => app.say(done),
                    Err(e) => app.say(e.to_string()),
                }
                app.store.refresh();
            }) as Then
        });
    }

    pub fn set_played(&mut self, i: &Item, on: bool) {
        self.store.patch(&i.id, |x| (x.played, x.position) = (on, 0.0));
        let id = i.id.clone();
        self.change("", move |a| a.set_played(&id, on));
    }

    pub fn set_favorite(&mut self, i: &Item, on: bool) {
        self.store.patch(&i.id, |x| x.favorite = on);
        let id = i.id.clone();
        self.change("", move |a| a.set_favorite(&id, on));
    }

    fn scale(&self, ctx: &egui::Context) {
        let width = ctx.content_rect().width() * ctx.zoom_factor();
        let zoom = canvas_scale(width) * self.config.zoom;
        if (zoom - ctx.zoom_factor()).abs() > 0.004 {
            ctx.set_zoom_factor(zoom);
        }
    }

    pub fn toggle_fullscreen(&self, ctx: &egui::Context) {
        let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.focused().is_some()) && ctx.egui_wants_keyboard_input();
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::NONE, Key::F11) {
            self.toggle_fullscreen(ctx);
        }
        for (k, step) in [(Key::Plus, 0.1), (Key::Equals, 0.1), (Key::Minus, -0.1), (Key::Num0, 0.0)] {
            if pressed(Modifiers::COMMAND, k) {
                self.config.zoom = if step == 0.0 { 1.0 } else { (self.config.zoom + step).clamp(0.6, 1.8) };
                self.config.save();
            }
        }
        if self.player.covers_window() {
            return;
        }
        if pressed(Modifiers::COMMAND, Key::F) || (!typing && pressed(Modifiers::NONE, Key::Slash)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("search")));
        }
        let mouse_back = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1));
        let back = mouse_back
            || pressed(Modifiers::ALT, Key::ArrowLeft)
            || (!typing && (pressed(Modifiers::NONE, Key::Escape) || pressed(Modifiers::NONE, Key::Backspace)));
        if back && self.dialog.take().is_none() && !egui::Popup::is_any_open(ctx) {
            self.nav.back();
        }
    }

    // ----- The sidebar -----

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        // The name, with its last letter turned into the way back.
        let w = text(&p, pos2(31.0, 44.0), Align2::LEFT_CENTER, "rollbac", 26.0, Weight::Bold, TEXT, 200.0).right();
        text(&p, pos2(w - 0.5, 44.0), Align2::LEFT_CENTER, "k", 26.0, Weight::Bold, AMBER, 40.0);
        self.activity(ui);
        self.avatar(ui);

        // Search
        let r = Rect::from_min_size(pos2(32.0, 76.0), vec2(320.0, SEARCH));
        icon(&p, pos2(55.0, r.center().y), 18.0, Icon::Search, white(0.55));
        let resp = field(ui, r, &mut self.search, "Search Library", egui::Id::unique("search"), true, 44.0, false);
        if !self.search.is_empty() && icon_button(ui, pos2(330.0, r.center().y), vec2(34.0, 34.0), 12.0, Icon::Close, "Clear", false).clicked() {
            self.search.clear();
            if self.nav.path()[0] == Page::Search {
                self.nav.back();
            }
        } else if (resp.changed() || resp.gained_focus()) && !self.search.trim().is_empty() {
            self.nav.root(Page::Search);
        }

        let area = Rect::from_min_max(pos2(0.0, 140.0), pos2(368.0, ui.max_rect().bottom() - self.bottom));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("sidebar"));
        inner.set_clip_rect(area);
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut inner, |ui| self.places(ui, area.top()));
    }

    fn places(&mut self, ui: &mut Ui, top: f32) {
        let start = ui.cursor().top() - top; // how far it's scrolled
        let path = self.nav.path();
        let here = path.first().cloned().unwrap_or(Page::Home);
        let mut y = start + 164.0;
        let p = ui.painter().clone();
        text(&p, pos2(32.0, y), Align2::LEFT_CENTER, "Media", 16.0, Weight::Regular, DIM, 300.0);
        y += 26.0;

        let tile = |y: f32| Rect::from_min_size(pos2(32.0, y), vec2(ROW, ROW));
        let r = tile(y);
        let resp = click(ui, Rect::from_min_size(r.min, vec2(320.0, ROW)), "home");
        let h = hover(ui, &resp);
        p.rect_filled(r, RADIUS, white(0.12 + 0.05 * h));
        icon(&p, r.center(), 21.0, Icon::Home, TEXT);
        text(&p, pos2(96.0, r.center().y), Align2::LEFT_CENTER, "Home", MENU_TEXT, Weight::Medium, TEXT, 252.0);
        if here == Page::Home {
            p.rect_stroke(r, RADIUS, Stroke::new(2.0, AMBER), StrokeKind::Inside);
        }
        if resp.clicked() {
            self.nav.root(Page::Home);
        }
        y += ROW + 16.0;

        for v in self.views() {
            let r = tile(y);
            let resp = click(ui, Rect::from_min_size(r.min, vec2(320.0, ROW)), &v.id);
            let on = matches!(&here, Page::Library(l) if l.id == v.id);
            let pic = self.cover(&v);
            picture(&p, &mut self.images, r, pic.as_ref(), RADIUS, 0.12);
            if pic.is_none() {
                icon(&p, r.center(), 21.0, if v.collection == "music" { Icon::Music } else { Icon::Grid }, TEXT);
            }
            self.tile_edge(ui, r, &resp, on);
            text(&p, pos2(96.0, r.center().y), Align2::LEFT_CENTER, &v.name, MENU_TEXT, Weight::Medium, TEXT, 252.0);
            if resp.clicked() {
                self.nav.root(Page::Library(v));
            }
            y += ROW + 16.0;
        }

        let waiting = self.player.waiting();
        if waiting > 0 && !self.player.active() {
            y += 24.0;
            let r = Rect::from_min_size(pos2(32.0, y), vec2(320.0, ROW));
            if button(ui, r, &format!("Play queue · {waiting}"), false).clicked() {
                self.play_queue_now();
            }
            y += ROW + 16.0;
        }
        ui.allocate_space(vec2(1.0, y - start - top + 24.0));
    }

    fn tile_edge(&self, ui: &Ui, r: Rect, resp: &egui::Response, on: bool) {
        let h = hover(ui, resp);
        ui.painter().rect_filled(r, RADIUS, white(0.10 * h));
        if on {
            ui.painter().rect_stroke(r, RADIUS, Stroke::new(2.0, AMBER), StrokeKind::Inside);
        }
    }

    pub fn views(&mut self) -> Vec<Item> {
        let known = |v: &&Item| !matches!(v.collection.as_str(), "playlists" | "livetv" | "books");
        self.store.get(&Query::Views).map(|a| a.items.iter().filter(known).cloned().collect()).unwrap_or_default()
    }

    /// A library's picture: the title chosen for it, else its best rated one.
    fn cover(&mut self, v: &Item) -> Option<Pic> {
        let q = match self.config.covers.get(&v.id) {
            Some(id) => Query::Item(id.clone()),
            None => Query::Cover(v.id.clone()),
        };
        Pic::poster(&self.store.first(&q)?)
    }

    /// "3 ⩘": how many are watching something on the server now.
    fn activity(&mut self, ui: &mut Ui) {
        let sessions = self.store.get(&Query::Sessions);
        let playing: Vec<_> = sessions
            .iter()
            .flat_map(|a| a.raw.as_array().cloned().unwrap_or_default())
            .filter(|s| s.get("NowPlayingItem").is_some_and(|i| i.is_object()))
            .collect();
        let label = if playing.is_empty() { String::new() } else { playing.len().to_string() };
        let p = ui.painter().clone();
        let w = text_width(&p, &label, 16.0, Weight::Medium);
        let width = if label.is_empty() { 44.0 } else { w + 46.0 };
        let r = Rect::from_min_size(pos2(304.0 - width, 28.0), vec2(width, 32.0));
        let resp = click(ui, r, "activity");
        p.rect_filled(r, 16.0, Color32::from_rgba_unmultiplied(0xe5, 0xa0, 0x0d, 38 + (25.0 * hover(ui, &resp)) as u8));
        text(&p, pos2(r.left() + 13.0, 44.0), Align2::LEFT_CENTER, &label, 16.0, Weight::Medium, AMBER, 60.0);
        icon(&p, pos2(r.right() - 22.0, 44.0), 18.0, Icon::Pulse, AMBER);
        menu(&resp, 340.0, |ui| {
            if playing.is_empty() {
                plain_row(ui, "Nobody is watching right now", "");
            }
            for s in &playing {
                let i = Item::read(&s["NowPlayingItem"]);
                let name = if i.series_name.is_empty() { i.name.clone() } else { format!("{} {}", i.series_name, i.subtitle()) };
                let paused = s.get("PlayState").and_then(|p| p.b("IsPaused")) == Some(true);
                let how = if s.get("TranscodingInfo").is_some_and(|t| t.is_object()) { " · converted" } else { "" };
                plain_row(ui, &format!("{}{}", name, if paused { "  (paused)" } else { "" }), &format!("{} · {}{how}", s.s("UserName"), s.s("DeviceName")));
            }
        });
    }

    fn avatar(&mut self, ui: &mut Ui) {
        let r = Rect::from_center_size(pos2(334.0, 44.0), vec2(36.0, 36.0));
        let me = self.store.get(&Query::Me);
        let tag = me.as_ref().map(|m| m.raw.s("PrimaryImageTag")).filter(|t| !t.is_empty());
        self.admin = me.as_ref().and_then(|m| m.raw.get("Policy")?.b("IsAdministrator")).unwrap_or(false);
        let resp = click(ui, r, "me");
        let pic = tag.map(|t| Pic(self.config.user_id.clone(), "User", t));
        if !picture(ui.painter(), &mut self.images, r, pic.as_ref(), 18.0, 0.3) {
            initial(ui.painter(), r, &self.config.user_name);
        }
        menu(&resp, 260.0, |ui| {
            plain_row(ui, &self.config.user_name, &self.config.server_name);
            menu_line(ui);
            #[cfg(feature = "bigpicture")]
            if menu_row(ui, "Big picture", false) {
                self.set_big(ui.ctx(), true);
            }
            if menu_row(ui, "Settings", false) {
                self.nav.root(Page::Settings);
            }
            if menu_row(ui, "Refresh", false) {
                self.store.refresh();
            }
            if menu_row(ui, "Sign out", false) {
                self.sign_out();
            }
        });
    }

    // ----- Things on top -----

    fn show_toast(&mut self, ui: &Ui) {
        let Some((s, at)) = &self.toast else { return };
        let t = at.elapsed().as_secs_f32();
        if t > 4.0 {
            self.toast = None;
            return;
        }
        let a = (t / 0.12).min(1.0) * ((4.0 - t) / 0.3).min(1.0);
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("toast")));
        let w = text_width(&p, s, 14.0, Weight::Medium).min(700.0);
        let c = ui.ctx().content_rect();
        let r = Rect::from_center_size(pos2(c.center().x, c.bottom() - self.bottom - 56.0), vec2(w + 40.0, 40.0));
        p.rect_filled(r, 20.0, Color32::from_rgb(0x36, 0x38, 0x3b).gamma_multiply(a));
        text(&p, r.center(), Align2::CENTER_CENTER, s, 14.0, Weight::Medium, white(a), 700.0);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(if !(0.2..=3.6).contains(&t) { 16 } else { 100 }));
    }

    fn show_dialog(&mut self, ui: &mut Ui) {
        let Some(mut d) = self.dialog.take() else { return };
        let ctx = ui.ctx().clone();
        let mut keep = true;
        let frame = egui::Frame::new().fill(Color32::from_rgb(0x27, 0x29, 0x2b)).corner_radius(12).inner_margin(28).stroke(Stroke::new(1.0, white(0.08)));
        let shown = egui::Modal::new(egui::Id::unique("dialog")).backdrop_color(Color32::from_black_alpha(150)).frame(frame).show(&ctx, |ui| {
            ui.set_width(560.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
            match &mut d {
                Dialog::Error(s) => {
                    let r = ui.available_rect_before_wrap();
                    let g = layout(ui.painter(), s, 16.0, Weight::Regular, TEXT, 560.0, 8, 24.0);
                    ui.painter().galley(r.min, g.clone(), TEXT);
                    ui.allocate_space(vec2(560.0, g.size().y + 12.0));
                    keep = !dialog_buttons(ui, "OK", false).0;
                }
                Dialog::Edit { id, name, original, year, genres, overview } => {
                    heading(ui, "Edit details");
                    for (label, v) in [("Title", name), ("Original title", original), ("Year", year), ("Genres, with commas between", genres)] {
                        labelled(ui, label, v);
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(560.0, 18.0), egui::Sense::hover());
                    text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, "Summary", 13.0, Weight::Regular, DIM, 500.0);
                    ui.add(
                        egui::TextEdit::multiline(overview)
                            .desired_rows(6)
                            .desired_width(560.0)
                            .font(font(14.0, Weight::Regular))
                            .background_color(white(0.06)),
                    );
                    let (ok, cancel) = dialog_buttons(ui, "Save", true);
                    if ok {
                        let split: Vec<String> = genres_list(&d);
                        let Dialog::Edit { id, name, original, year, overview, .. } = &d else { return };
                        let year = year.trim().parse::<i64>().ok();
                        let fields = vec![
                            ("Name", name.trim().into()),
                            ("OriginalTitle", original.trim().into()),
                            ("ProductionYear", year.into()),
                            ("Genres", split.into()),
                            ("Overview", overview.trim().into()),
                        ];
                        let id = id.clone();
                        self.change("Saved", move |a| a.edit_item(&id, fields));
                    } else {
                        let _ = id;
                    }
                    keep = !ok && !cancel;
                }
            }
        });
        if keep && !shown.should_close() && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }
}

fn genres_list(d: &Dialog) -> Vec<String> {
    let Dialog::Edit { genres, .. } = d else { return vec![] };
    genres.split(',').map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).collect()
}

fn heading(ui: &mut Ui, s: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(560.0, 30.0), egui::Sense::hover());
    text(ui.painter(), r.left_top(), Align2::LEFT_TOP, s, 20.0, Weight::Medium, TEXT, 560.0);
}

pub fn labelled(ui: &mut Ui, label: &str, v: &mut String) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), egui::Sense::hover());
    text(ui.painter(), r.left_top(), Align2::LEFT_TOP, label, 13.0, Weight::Regular, DIM, 500.0);
    field(ui, r.with_min_y(r.top() + 20.0), v, "", egui::Id::unique(("field", label)), false, 12.0, false);
}

/// (chosen, cancelled)
fn dialog_buttons(ui: &mut Ui, ok: &str, cancel: bool) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(vec2(560.0, 44.0), egui::Sense::hover());
    let at = |i: f32| Rect::from_min_size(pos2(r.right() - 120.0 - i * 128.0, r.bottom() - 36.0), vec2(120.0, 36.0));
    let yes = button(ui, at(0.0), ok, true).clicked();
    (yes, cancel && button(ui, at(1.0), "Cancel", false).clicked())
}

/// Two lines in a menu that do nothing when clicked.
pub fn plain_row(ui: &mut Ui, a: &str, b: &str) {
    let h = if b.is_empty() { 34.0 } else { 50.0 };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
    let y = if b.is_empty() { r.center().y } else { r.top() + 16.0 };
    text(ui.painter(), pos2(r.left() + 12.0, y), Align2::LEFT_CENTER, a, 14.0, Weight::Medium, TEXT, r.width() - 24.0);
    text(ui.painter(), pos2(r.left() + 12.0, r.top() + 35.0), Align2::LEFT_CENTER, b, 13.0, Weight::Regular, DIM, r.width() - 24.0);
}

pub fn initial(p: &egui::Painter, r: Rect, name: &str) {
    p.circle_filled(r.center(), r.width() / 2.0, Color32::from_rgb(0x5a, 0x5e, 0x63));
    let c = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    text(p, r.center(), Align2::CENTER_CENTER, &c, r.width() * 0.5, Weight::Medium, TEXT, r.width());
}

/// How large to draw the 1920-wide design in a window `width` wide (in the system's own units):
/// all of it down to about 1400, then fewer posters in a row instead of smaller text.
pub fn canvas_scale(width: f32) -> f32 {
    (width / CANVAS).clamp(0.72, 1.334)
}

impl Config {
    pub fn api(&self) -> Api {
        let mut a = Api::new(&self.server, &self.device_id);
        a.user_id = self.user_id.clone();
        a.token = Some(self.token.clone()).filter(|t| !t.is_empty());
        a
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(m) = self.store.rx.try_recv() {
            // A sign-in that no longer counts (password changed, device removed) asks again.
            if let Msg::Answer(_, Query::Me, Err(crate::api::Error::SignedOut), _) = &m
                && self.signin.is_none()
            {
                self.sign_out();
                self.say("Your sign-in has expired. Sign in again.");
                continue;
            }
            if let Some(f) = self.store.take(m) {
                f(self);
            }
        }
        self.playback(ctx);
    }

    fn ui(&mut self, root: &mut Ui, _: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        #[cfg(feature = "bigpicture")]
        if self.config.big {
            return self.big_picture(root);
        } else {
            self.watch_for_controller(&ctx);
        }
        self.scale(&ctx);
        self.images.begin_frame(&ctx);
        self.keys(&ctx);
        // Coming back to the window after a while: what changed elsewhere shows.
        if ctx.input(|i| i.focused) {
            if self.focus_lost.take().is_some_and(|t| t.elapsed().as_secs() > 60) {
                self.store.refresh();
            }
        } else {
            self.focus_lost.get_or_insert_with(Instant::now);
        }
        let full = ctx.content_rect();
        let mut ui = root.new_child(egui::UiBuilder::new().max_rect(full).id_salt("app"));
        let ui = &mut ui;
        if self.player.covers_window() {
            self.video(ui);
            self.show_toast(ui);
            window::frame(ui, !self.player.raised);
            return;
        }
        ui.painter().rect_filled(full, 0.0, BG);
        window::top(ui);
        if self.signin.is_some() {
            self.sign_in_page(ui);
        } else {
            self.bottom = if self.player.active() { 80.0 } else { 0.0 };
            self.page(ui);
            self.sidebar(ui);
            if self.player.active() {
                self.music_bar(ui);
            }
            self.show_dialog(ui);
            // Who's watching stays current while the window is open.
            ctx.request_repaint_after(std::time::Duration::from_secs(20));
        }
        self.show_toast(ui);
        window::frame(ui, false);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.close_player();
        self.config.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Item {
        Item { id: id.into(), name: id.into(), ..Default::default() }
    }

    #[test]
    fn the_path_grows_and_goes_back() {
        let mut n = Nav::default();
        assert_eq!(n.path(), [Page::Home]);
        n.root(Page::Library(item("Anime")));
        n.open(Page::Detail(item("Hell Girl")));
        n.open(Page::Detail(item("Fourth Twilight")));
        let names = |n: &Nav| n.path().iter().map(|p| p.title().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(&n), ["Anime", "Hell Girl", "Fourth Twilight"]);
        n.up_to(0);
        assert_eq!(names(&n), ["Anime"]);
        n.back();
        assert_eq!(names(&n), ["Anime", "Hell Girl", "Fourth Twilight"]);
        n.back();
        n.back();
        n.back();
        assert_eq!(names(&n), ["Home"]);
        assert!(!n.back(), "Home is as far back as it goes");
        assert_eq!(names(&n), ["Home"]);
    }

    #[test]
    fn opening_where_you_are_does_nothing() {
        let mut n = Nav::default();
        n.root(Page::Library(item("a")));
        n.root(Page::Library(Item { played: true, ..item("a") }));
        n.open(Page::Library(item("a")));
        assert_eq!(n.stack.len(), 1);
    }

    #[test]
    fn the_design_fills_the_window() {
        assert_eq!(canvas_scale(1920.0), 1.0);
        assert!((canvas_scale(2560.0) - 4.0 / 3.0).abs() < 0.001);
        assert_eq!(canvas_scale(800.0), 0.72);
        assert_eq!(canvas_scale(5120.0), 1.334);
    }

    #[test]
    fn the_sidebar_stays_readable_in_a_1600_wide_window() {
        let s = canvas_scale(1600.0);
        assert!(MENU_TEXT * s >= 14.0 && SEARCH * s >= 32.0 && ROW * s >= 39.9);
    }
}
