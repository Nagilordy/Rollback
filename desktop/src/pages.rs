//! The pages: Home, libraries, films, shows, seasons, people, search.

use crate::{
    api::{Browse, Filter, PAGE, Query, Sort},
    app::{App, Dialog, EDGE, GAP, LEFT, Page, plain_row},
    images::Pic,
    model::{Item, Kind, continue_watching, count, duration},
    ui::*,
};
use egui::{Align2, Color32, Id, Rect, Stroke, StrokeKind, Ui, pos2, text::LayoutJob, vec2};

const POSTER: f32 = 224.0;

/// How cards sit in a page `width` wide: (how many in a row, how wide each). At the design's size
/// that's six of 224; other widths get as many as fit, stretched to fill the row.
pub fn columns(width: f32, wish: f32) -> (usize, f32) {
    let n = (((width + GAP) / (wish + GAP)) + 0.02).floor().max(2.0);
    (n as usize, (width - GAP * (n - 1.0)) / n)
}

/// A poster's height: the design's 338 for 224. Music is square, stills are wide.
fn card_height(w: f32, k: Kind) -> f32 {
    match k {
        Kind::Album | Kind::Audio | Kind::Artist => w,
        _ => (w * 338.0 / 224.0).round(),
    }
}

impl App {
    pub fn page(&mut self, ui: &mut Ui) {
        let path = self.nav.path();
        let page = path.last().cloned().unwrap_or(Page::Home);
        // The page's background: the title's own colours, over the whole window.
        if let Page::Detail(i) = &page {
            let full = self.store.first(&Query::Item(i.id.clone())).unwrap_or_else(|| i.clone());
            let pic = Pic::backdrop(&full).or_else(|| Pic::poster(&full));
            if let Some(s) = pic.and_then(|p| self.images.blurred(ui.ctx(), &p)) {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(s.tex, ui.max_rect(), uv, white(s.alpha));
            }
        }
        self.header(ui, &path);
        match &page {
            Page::Home => self.home(ui),
            Page::Library(v) => self.library(ui, v),
            Page::Detail(i) => self.detail(ui, i),
            Page::Person(id, _) => self.person(ui, id),
            Page::Search => self.search_page(ui),
            Page::Settings => self.settings(ui),
        }
    }

    /// The path at the top (each part goes back to it) and the two buttons on the right.
    fn header(&mut self, ui: &mut Ui, path: &[Page]) {
        let p = ui.painter().clone();
        let right = ui.max_rect().right();
        let mut x = LEFT;
        for (i, part) in path.iter().enumerate() {
            let last = i + 1 == path.len();
            let max = if last { right - 130.0 - x } else { 360.0 };
            let r = text(&p, pos2(x, 44.0), Align2::LEFT_CENTER, part.title(), 16.0, Weight::Medium, TEXT, max);
            if !last {
                if click(ui, r.expand2(vec2(4.0, 6.0)), ("path", i)).clicked() {
                    self.nav.up_to(i);
                }
                icon(&p, pos2(r.right() + 16.0, 44.5), 12.0, Icon::Chevron, white(0.55));
                x = r.right() + 32.0;
            }
        }
        let list = self.config.list_view;
        let tip = if list { "Show posters" } else { "Show as a list" };
        if icon_button(ui, pos2(right - 84.0, 44.0), vec2(36.0, 36.0), 15.0, if list { Icon::List } else { Icon::Grid }, tip, false).clicked() {
            self.config.list_view = !list;
            self.config.save();
        }
        let full = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        let (ic, tip) = if full { (Icon::Shrink, "Leave full screen (F11)") } else { (Icon::Expand, "Full screen (F11)") };
        if icon_button(ui, pos2(right - 45.0, 44.0), vec2(36.0, 36.0), 15.0, ic, tip, false).clicked() {
            self.toggle_fullscreen(ui.ctx());
        }
    }

    /// A scrolling page from `top` down. `add` gets the page's x, y (scrolled) and width, and
    /// returns where its content ends.
    fn scroll(&mut self, ui: &mut Ui, top: f32, key: String, add: impl FnOnce(&mut App, &mut Ui, f32, f32, f32) -> f32) {
        let full = ui.max_rect();
        let area = Rect::from_min_max(pos2(LEFT - 10.0, top), pos2(full.right(), full.bottom() - self.bottom));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("page"));
        inner.set_clip_rect(area);
        egui::ScrollArea::vertical().id_salt(key).auto_shrink(false).show(&mut inner, |ui| {
            let y = ui.cursor().top();
            let end = add(self, ui, LEFT, y, full.right() - EDGE - LEFT);
            ui.allocate_space(vec2(1.0, (end - y).max(1.0)));
        });
    }

    /// Waiting, or what went wrong with a way to try again.
    fn nothing_yet(&mut self, ui: &mut Ui, q: &Query) {
        let c = pos2((LEFT + ui.max_rect().right()) / 2.0, ui.max_rect().center().y);
        if let Some(e) = self.store.error(q).map(|e| e.to_string()) {
            text(ui.painter(), c, Align2::CENTER_CENTER, &e, 16.0, Weight::Medium, TEXT, 900.0);
            if button(ui, Rect::from_center_size(c + vec2(0.0, 48.0), vec2(140.0, 36.0)), "Try again", true).clicked() {
                self.store.refresh();
            }
        } else {
            // Nothing for the first moment: most answers are there before a spinner would help.
            let id = Id::unique(("waiting", q));
            let now = ui.input(|i| i.time);
            let pass = ui.ctx().cumulative_pass_nr();
            let (since, last) = ui.data(|d| d.get_temp(id)).unwrap_or((now, pass));
            let since = if pass > last + 2 { now } else { since };
            ui.data_mut(|d| d.insert_temp(id, (since, pass)));
            if now - since > 0.4 {
                spinner(ui.painter(), c, 16.0);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    // ----- Cards -----

    /// One card: the picture, the title, and the grey line. Clicks open it; its play button plays.
    pub fn card(&mut self, ui: &mut Ui, r: Rect, i: &Item, wide: bool) {
        let below = 56.0;
        let all = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() + below));
        if !ui.is_rect_visible(all) {
            return;
        }
        let resp = click(ui, all, ("card", &i.id, r.min.x as i32));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &i.name));
        let p = ui.painter().clone();
        let h = hover(ui, &resp);
        let pic = if wide { Pic::still(i) } else { Pic::poster(i) };
        picture(&p, &mut self.images, r, pic.as_ref(), RADIUS, 0.5);
        if pic.is_none() {
            let g = layout(&p, &i.name, 16.0, Weight::Medium, white(0.7), r.width() - 24.0, 4, 22.0);
            p.galley(r.center() - g.size() / 2.0, g, TEXT);
        }
        if let Some(part) = i.progress() {
            progress(&p, r, part);
        }
        if h > 0.0 {
            p.rect_filled(r, RADIUS, Color32::from_black_alpha((110.0 * h) as u8));
            p.rect_stroke(r, RADIUS, Stroke::new(2.0, AMBER.gamma_multiply(h)), StrokeKind::Inside);
            let c = r.center();
            let play = ui
                .interact(Rect::from_center_size(c, vec2(56.0, 56.0)), resp.id.with("play"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = ui.ctx().animate_bool_with_time(play.id, play.hovered(), 0.08);
            p.circle_filled(c, 26.0 + 2.0 * on, AMBER.gamma_multiply(h));
            icon(&p, c + vec2(1.5, 0.0), 20.0, Icon::Play, Color32::from_rgb(0x1a, 0x14, 0x05).gamma_multiply(h));
            let more = Rect::from_center_size(r.right_bottom() - vec2(22.0, 22.0), vec2(32.0, 32.0));
            let more = ui.interact(more, resp.id.with("more"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            icon(&p, more.rect.center(), 16.0, Icon::More, white(h * if more.hovered() { 1.0 } else { 0.75 }));
            menu(&more, 240.0, |ui| self.item_menu(ui, i));
            if play.clicked() {
                self.play(i, false);
            }
        }
        let (title, sub) = card_lines(i, wide);
        text(&p, pos2(r.left(), r.bottom() + 20.0), Align2::LEFT_CENTER, &title, 16.0, Weight::Medium, TEXT, r.width());
        text(&p, pos2(r.left(), r.bottom() + 42.0), Align2::LEFT_CENTER, &sub, 14.0, Weight::Regular, DIM, r.width());
        if resp.clicked() {
            if i.kind == Kind::Audio { self.play(i, false) } else { self.nav.open(Page::of(i)) }
        }
        resp.context_menu(|ui| {
            ui.set_width(240.0);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            self.item_menu(ui, i)
        });
    }

    /// The same as one line of a list.
    fn line(&mut self, ui: &mut Ui, r: Rect, i: &Item) {
        if !ui.is_rect_visible(r) {
            return;
        }
        let resp = click(ui, r, ("line", &i.id));
        let p = ui.painter().clone();
        p.rect_filled(r.expand2(vec2(8.0, 0.0)), RADIUS, white(0.07 * hover(ui, &resp)));
        let square = card_height(1.0, i.kind) == 1.0;
        let pic = Rect::from_min_size(r.min + vec2(0.0, 6.0), vec2(if square { 52.0 } else { 36.0 }, 52.0));
        picture(&p, &mut self.images, pic, Pic::poster(i).as_ref(), 4.0, 0.5);
        let (title, sub) = card_lines(i, false);
        let y = r.center().y;
        text(&p, pos2(r.left() + 76.0, y - 10.0), Align2::LEFT_CENTER, &title, 16.0, Weight::Medium, TEXT, r.width() * 0.5);
        text(&p, pos2(r.left() + 76.0, y + 12.0), Align2::LEFT_CENTER, &sub, 14.0, Weight::Regular, DIM, r.width() * 0.5);
        let x = r.right();
        text(
            &p,
            pos2(x - 120.0, y),
            Align2::RIGHT_CENTER,
            &if i.kind == Kind::Series { i.years() } else { duration(i.runtime) },
            14.0,
            Weight::Regular,
            DIM,
            160.0,
        );
        if i.played {
            icon(&p, pos2(x - 92.0, y), 14.0, Icon::Check, white(0.5));
        }
        if icon_button(ui, pos2(x - 56.0, y), vec2(32.0, 32.0), 14.0, Icon::Play, "Play", false).clicked() {
            self.play(i, false);
        }
        let more = icon_button(ui, pos2(x - 20.0, y), vec2(32.0, 32.0), 14.0, Icon::More, "More", false);
        menu(&more, 240.0, |ui| self.item_menu(ui, i));
        if resp.clicked() {
            if i.kind == Kind::Audio { self.play(i, false) } else { self.nav.open(Page::of(i)) }
        }
        resp.context_menu(|ui| {
            ui.set_width(240.0);
            self.item_menu(ui, i)
        });
    }

    /// Cards in rows from (x, y), or lines when shown as a list; only those in sight are drawn or
    /// even asked for, so a library of ten thousand scrolls like one of ten. Returns its end.
    #[allow(clippy::too_many_arguments)]
    fn grid(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, total: usize, kind: Kind, get: impl Fn(&mut App, usize) -> Option<Item>) -> f32 {
        let seen = ui.clip_rect();
        let list = self.config.list_view;
        let (n, w) = if list { (1, width) } else { columns(width, POSTER) };
        let h = card_height(w, kind);
        let pitch = if list { 64.0 } else { h + 84.0 };
        let rows = total.div_ceil(n);
        // One row more than fits, each way: its pictures are ready when it scrolls in.
        let from = (((seen.top() - y) / pitch).floor() - 1.0).max(0.0) as usize;
        let to = (((seen.bottom() - y) / pitch).ceil() + 1.0).max(0.0) as usize;
        for row in from..to.min(rows) {
            for col in 0..n {
                let k = row * n + col;
                if k >= total {
                    break;
                }
                let r = Rect::from_min_size(pos2(x + col as f32 * (w + GAP), y + row as f32 * pitch), vec2(w, if list { 64.0 } else { h }));
                match get(self, k) {
                    Some(i) if list => self.line(ui, r, &i),
                    Some(i) => {
                        if ui.is_rect_visible(r) {
                            self.card(ui, r, &i, false);
                        } else if let Some(p) = Pic::poster(&i) {
                            self.images.get(ui.ctx(), &p, r.size());
                        }
                    }
                    None => {
                        ui.painter().rect_filled(if list { r.shrink(6.0) } else { r }, RADIUS, white(0.05));
                    }
                }
            }
        }
        y + rows as f32 * pitch
    }

    fn grid_of(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, items: &[Item]) -> f32 {
        let kind = items.first().map(|i| i.kind).unwrap_or_default();
        let kind = if items.iter().all(|i| card_height(1.0, i.kind) == 1.0) { kind } else { Kind::Movie };
        self.grid(ui, x, y, width, items.len(), kind, |_, k| items.get(k).cloned())
    }

    // ----- Home -----

    fn home(&mut self, ui: &mut Ui) {
        let resume = self.store.get(&Query::Resume);
        let next = self.store.get(&Query::NextUp);
        let views = self.views();
        if resume.is_none() && views.is_empty() {
            let q = if self.store.error(&Query::Views).is_some() { Query::Views } else { Query::Resume };
            return self.nothing_yet(ui, &q);
        }
        self.scroll(ui, 72.0, "home".into(), |app, ui, x, y0, width| {
            let mut y = y0 + 32.0;
            let empty = vec![];
            let watching = continue_watching(resume.as_ref().map(|a| &a.items).unwrap_or(&empty), next.as_ref().map(|a| &a.items).unwrap_or(&empty));
            if !watching.is_empty() {
                y = app.row(ui, x, y, width, "Continue Watching", None, &watching, true);
            }
            for v in views {
                let Some(a) = app.store.get(&Query::Latest(v.id.clone())) else { continue };
                if !a.items.is_empty() {
                    let label = format!("Recently Added in {}", v.name);
                    y = app.row(ui, x, y, width, &label, Some(Page::Library(v)), &a.items, false);
                }
            }
            y + 8.0
        });
    }

    /// One row of cards with arrows to page through it. Returns where the next row starts.
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, label: &str, open: Option<Page>, items: &[Item], wide: bool) -> f32 {
        let (n, w) = columns(width, if wide { 352.0 } else { POSTER });
        let kind = items.first().map(|i| i.kind).unwrap_or_default();
        let h = if wide { (w * 9.0 / 16.0).round() } else { card_height(w, kind) };
        let end = y + 28.0 + h + 84.0 + 12.0;
        if !ui.is_rect_visible(Rect::from_min_max(pos2(x, y - 20.0), pos2(x + width, end))) {
            return end;
        }
        let r = text(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, label, 16.0, Weight::Medium, TEXT, width - 120.0);
        if let Some(page) = open
            && click(ui, r.expand2(vec2(4.0, 6.0)), ("row", label)).clicked()
        {
            self.nav.root(page);
        }
        let id = Id::unique(("row", label));
        let pages = items.len().div_ceil(n);
        let mut at: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0).min(pages - 1);
        if pages > 1 {
            for (dx, i, tip, ok) in [(56.0, Icon::Back, "Back", at > 0), (16.0, Icon::Chevron, "More", at + 1 < pages)] {
                let c = pos2(x + width - dx, y);
                if !ok {
                    icon(ui.painter(), c, 14.0, i, white(0.2));
                } else if icon_button(ui, c, vec2(34.0, 34.0), 14.0, i, tip, false).clicked() {
                    at = if i == Icon::Back { at - 1 } else { at + 1 };
                }
            }
            ui.data_mut(|d| d.insert_temp(id, at));
        }
        // The last page stays full: it ends with the last card.
        let first = (at * n).min(items.len().saturating_sub(n));
        let shift = ui.ctx().animate_value_with_time(id.with("shift"), first as f32, 0.18);
        let clip = Rect::from_min_max(pos2(x - 3.0, y), pos2(x + width + 3.0, end)).intersect(ui.clip_rect());
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).id_salt(id));
        inner.set_clip_rect(clip);
        let from = shift.floor() as usize;
        for k in from..(from + n + 1).min(items.len()) {
            let r = Rect::from_min_size(pos2(x + (k as f32 - shift) * (w + GAP), y + 28.0), vec2(w, h));
            if r.right() > x + 1.0 && r.left() < x + width - 1.0 {
                self.card(&mut inner, r, &items[k], wide);
            }
        }
        end
    }

    // ----- Libraries -----

    /// The bar over a grid: what's in it, its order, and what to do with all of it.
    fn library(&mut self, ui: &mut Ui, v: &Item) {
        let key = Id::unique(("filter", &v.id));
        let mut filter: Filter = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        let (mut sort, mut reversed) = self.config.sorts.get(&v.id).copied().unwrap_or_default();
        let before = (filter.clone(), sort, reversed);

        let b = dropdown(ui, pos2(LEFT, 72.0), filter.label());
        menu(&b, 240.0, |ui| {
            let music = v.collection == "music";
            for f in [Filter::All, Filter::Unwatched, Filter::InProgress, Filter::Favorites, Filter::FourK] {
                if music && !matches!(f, Filter::All | Filter::Favorites) {
                    continue;
                }
                if menu_row(ui, f.label(), f == filter) {
                    filter = f;
                }
            }
            let genres = self.store.get(&Query::Genres(v.id.clone()));
            if let Some(g) = genres.filter(|g| !g.items.is_empty()) {
                menu_line(ui);
                for g in &g.items {
                    let f = Filter::Genre(g.name.clone());
                    if menu_row(ui, &g.name, f == filter) {
                        filter = f;
                    }
                }
            }
        });
        let b = dropdown(ui, pos2(b.rect.right() + 8.0, 72.0), sort.label());
        menu(&b, 220.0, |ui| {
            for s in Sort::ALL {
                if menu_row(ui, s.label(), s == sort) {
                    (sort, reversed) = (s, false);
                }
            }
            menu_line(ui);
            if menu_row(ui, "Reverse order", reversed) {
                reversed = !reversed;
            }
        });
        if (filter.clone(), sort, reversed) != before {
            ui.data_mut(|d| d.insert_temp(key, filter.clone()));
            self.config.sorts.insert(v.id.clone(), (sort, reversed));
            self.config.save();
        }
        let browse = Browse { parent: v.id.clone(), collection: v.collection.clone(), sort, reversed, filter };

        let what = browse.clone();
        self.bar(ui, b.rect.right() + 32.0, v, move |app, how| app.library_action(what.clone(), how));

        let first = Query::Library(browse.clone(), 0);
        let Some(a) = self.store.get(&first) else { return self.nothing_yet(ui, &first) };
        if a.total == 0 {
            let c = pos2((LEFT + ui.max_rect().right()) / 2.0, ui.max_rect().center().y);
            text(ui.painter(), c, Align2::CENTER_CENTER, "Nothing here", 16.0, Weight::Medium, DIM, 600.0);
            return;
        }
        let kind = a.items[0].kind;
        // Another order or filter is another list: it starts at its top.
        let key = format!("{browse:?}");
        self.scroll(ui, 118.0, key, |app, ui, x, y, width| {
            app.grid(ui, x, y + 14.0, width, a.total, kind, |app, k| {
                let page = app.store.get(&Query::Library(browse.clone(), k / PAGE))?;
                page.items.get(k % PAGE).cloned()
            })
        });
    }

    /// Play, shuffle, add to the queue, more.
    fn bar(&mut self, ui: &mut Ui, x: f32, v: &Item, act: impl Fn(&mut App, How)) {
        let r = Rect::from_min_size(pos2(x, 72.0), vec2(176.0, 32.0));
        ui.painter().rect_filled(r, 6.0, white(0.12));
        let at = |i: f32| pos2(x + 28.0 + i * 40.0, 88.0);
        for (i, ic, size, tip, how) in [
            (0.0, Icon::Play, 14.0, "Play all", How::Play),
            (1.0, Icon::Shuffle, 17.0, "Shuffle", How::Shuffle),
            (2.0, Icon::Queue, 18.0, "Add to queue", How::Queue),
        ] {
            if icon_button(ui, at(i), vec2(38.0, 32.0), size, ic, tip, false).clicked() {
                act(self, how);
            }
        }
        let more = icon_button(ui, at(3.0), vec2(38.0, 32.0), 18.0, Icon::More, "More", false);
        menu(&more, 250.0, |ui| self.item_menu(ui, v));
    }

    fn library_action(&mut self, b: Browse, how: How) {
        self.store.run(move |api| {
            let r = api.library_queue(&b, how == How::Shuffle);
            Box::new(move |app: &mut App| match r {
                Ok(items) if items.is_empty() => app.say("There's nothing to play here."),
                // Shows and albums hold what plays: opened up one after the other.
                Ok(items) => app.play_list(items, how),
                Err(e) => app.say(e.to_string()),
            })
        });
    }

    fn person(&mut self, ui: &mut Ui, id: &str) {
        let q = Query::Person(id.to_owned());
        let Some(a) = self.store.get(&q) else { return self.nothing_yet(ui, &q) };
        self.scroll(ui, 72.0, id.to_owned(), |app, ui, x, y, width| app.grid_of(ui, x, y + 16.0, width, &a.items));
    }

    fn search_page(&mut self, ui: &mut Ui) {
        let typed = self.search.trim().to_owned();
        let now = ui.input(|i| i.time);
        // Asks once typing pauses for a moment, not for every letter.
        if self.searched.0 != typed {
            let id = Id::unique("typed");
            let (last, at): (String, f64) = ui.data(|d| d.get_temp(id)).unwrap_or_default();
            if last != typed {
                ui.data_mut(|d| d.insert_temp(id, (typed.clone(), now)));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(130));
            } else if now - at > 0.12 {
                self.searched = (typed.clone(), now);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
        let term = self.searched.0.clone();
        if term.is_empty() {
            return;
        }
        let q = Query::Search(term.clone());
        let people = self.store.get(&Query::People(term));
        let Some(a) = self.store.get(&q) else { return self.nothing_yet(ui, &q) };
        self.scroll(ui, 72.0, "search".into(), |app, ui, x, y0, width| {
            let mut y = y0 + 32.0;
            for (label, kinds) in [
                ("Movies", &[Kind::Movie][..]),
                ("TV Shows", &[Kind::Series]),
                ("Episodes", &[Kind::Episode]),
                ("Music", &[Kind::Album, Kind::Artist, Kind::Audio]),
                ("Collections", &[Kind::BoxSet]),
            ] {
                let some: Vec<Item> = a.items.iter().filter(|i| kinds.contains(&i.kind)).cloned().collect();
                if !some.is_empty() {
                    y = app.row(ui, x, y, width, label, None, &some, label == "Episodes");
                }
            }
            let found: Vec<Item> = people.iter().flat_map(|a| a.items.iter().filter(|p| p.primary.is_some()).cloned()).collect();
            if !found.is_empty() {
                text(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, "People", 16.0, Weight::Medium, TEXT, width);
                let cast: Vec<_> = found.iter().map(|p| (p.id.clone(), p.name.clone(), String::new(), p.primary.clone())).collect();
                y = app.faces(ui, x, y + 28.0, width, &cast, false);
            }
            if a.items.is_empty() && found.is_empty() {
                text(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, "Nothing found", 16.0, Weight::Medium, DIM, width);
            }
            y + 24.0
        });
    }

    // ----- One title -----

    fn detail(&mut self, ui: &mut Ui, seed: &Item) {
        let q = Query::Item(seed.id.clone());
        // What the card already knew shows at once; the rest joins it.
        let i = self.store.first(&q).unwrap_or_else(|| seed.clone());
        let series_id = if i.kind == Kind::Series { i.id.clone() } else { i.series_id.clone() };
        let seasons = (i.kind == Kind::Series).then(|| self.store.get(&Query::Seasons(series_id.clone()))).flatten();
        let one_season = seasons.as_ref().filter(|s| s.items.len() == 1).map(|s| s.items[0].id.clone());
        let season = if i.kind == Kind::Season { Some(i.id.clone()) } else { one_season };
        let episodes = season.and_then(|s| self.store.get(&Query::Episodes(series_id, s)));
        let tracks = (i.kind == Kind::Album).then(|| self.store.get(&Query::Tracks(i.id.clone()))).flatten();
        let inside = (i.kind == Kind::BoxSet).then(|| self.store.get(&Query::CollectionItems(i.id.clone()))).flatten();

        self.scroll(ui, 72.0, seed.id.clone(), |app, ui, x, y0, width| {
            let top = y0 + 16.0;
            let p = ui.painter().clone();
            // The poster: 400 × 600 (square for music, a still for an episode).
            let wide = i.kind == Kind::Episode;
            let ph = if wide {
                225.0
            } else if i.kind == Kind::Album {
                400.0
            } else {
                600.0
            };
            let poster = Rect::from_min_size(pos2(x, top), vec2(400.0, ph));
            let pic = if wide { Pic::still(&i) } else { Pic::poster(&i) };
            picture(&p, &mut app.images, poster, pic.as_ref(), RADIUS, 0.5);
            if wide && let Some(part) = i.progress() {
                progress(&p, poster, part);
            }

            let rx = x + 464.0;
            let rw = (width - 464.0).min(800.0);
            let y = |design: f32| y0 + design - 72.0;
            text(&p, pos2(rx - 1.0, y(116.0)), Align2::LEFT_CENTER, &i.name, 33.0, Weight::Medium, TEXT, width - 464.0);
            // "2000    2h 7m"
            let mut fx = rx;
            let mut facts = vec![];
            if wide {
                facts.push(i.subtitle());
            }
            facts.push(i.years());
            if matches!(i.kind, Kind::Movie | Kind::Episode) {
                facts.push(duration(i.runtime));
            }
            if i.kind == Kind::Album {
                facts.push(i.artist.clone());
            }
            if i.position > 0.0 && i.runtime > 0.0 {
                facts.push(format!("{} left", duration(i.runtime - i.position)));
            }
            for f in facts.iter().filter(|f| !f.is_empty()) {
                fx = text(&p, pos2(fx, y(156.0)), Align2::LEFT_CENTER, f, 16.0, Weight::Medium, TEXT, 300.0).right() + 36.0;
            }
            app.buttons(ui, pos2(rx, y(200.0)), &i);

            let mut ry = y(264.0);
            if !i.overview.is_empty() {
                let long = matches!(i.kind, Kind::Series | Kind::Movie | Kind::Season | Kind::BoxSet);
                ry = read_more(ui, pos2(rx, ry), rw, &i.overview, if long { 4 } else { 12 }, &i.id);
            } else if i.kind == Kind::Album {
                ry = y(232.0);
            }
            if i.kind != Kind::Season {
                ry = facts_table(ui, rx, ry + 28.0, rw, &i);
            }
            if let Some(e) = &episodes {
                ry += if i.kind == Kind::Season { 76.0 } else { 48.0 };
                text(&p, pos2(rx, ry), Align2::LEFT_CENTER, &count(e.items.len() as i64, "episode"), 16.0, Weight::Medium, TEXT, rw);
                ry += 28.0;
                for e in &e.items {
                    ry = app.episode(ui, rx, ry, rw, e);
                }
            }
            if let Some(t) = &tracks {
                ry += 28.0;
                for (n, t) in t.items.iter().enumerate() {
                    ry = app.track(ui, rx, ry, rw, n, t, &i);
                }
            }

            // Below both columns.
            let mut end = (poster.bottom() + 76.0).max(ry + 48.0);
            if episodes.is_none()
                && let Some(s) = seasons.as_ref().filter(|s| !s.items.is_empty())
            {
                text(&p, pos2(x, end), Align2::LEFT_CENTER, &count(s.items.len() as i64, "Season"), 16.0, Weight::Medium, TEXT, width);
                end = app.grid_of(ui, x, end + 28.0, width, &s.items);
            }
            if let Some(a) = inside.as_ref().filter(|a| !a.items.is_empty()) {
                end = app.grid_of(ui, x, end, width, &a.items);
            }
            if !i.people.is_empty() && i.kind != Kind::Album {
                text(&p, pos2(x, end), Align2::LEFT_CENTER, "Cast & Crew", 16.0, Weight::Medium, TEXT, width);
                let cast: Vec<_> = i
                    .credits()
                    .into_iter()
                    .map(|p| (p.id.clone(), p.name.clone(), if p.role.is_empty() { p.kind.clone() } else { p.role.clone() }, p.image.clone()))
                    .collect();
                end = app.faces(ui, x, end + 28.0, width, &cast, true);
            }
            end + 16.0
        });
    }

    /// Play, watched, edit, more, and the stars.
    fn buttons(&mut self, ui: &mut Ui, at: egui::Pos2, i: &Item) {
        let p = ui.painter().clone();
        let r = Rect::from_min_size(at, vec2(56.0, 32.0));
        let resp = click(ui, r, "play").on_hover_text(if i.position > 0.0 { "Resume" } else { "Play" });
        p.rect_filled(r, 6.0, lerp(Color32::from_rgb(0xe3, 0x9b, 0x0b), Color32::from_rgb(0xf5, 0xb5, 0x2a), hover(ui, &resp)));
        icon(&p, r.center() + vec2(1.0, 0.0), 15.0, Icon::Play, TEXT);
        if resp.clicked() {
            self.play(i, false);
        }
        let g = Rect::from_min_size(at + vec2(64.0, 0.0), vec2(136.0, 32.0));
        p.rect_filled(g, 6.0, white(0.12));
        let c = |n: f32| pos2(g.left() + 28.0 + 40.0 * n, g.center().y);
        let tip = if i.played { "Mark as not watched" } else { "Mark as watched" };
        if icon_button(ui, c(0.0), vec2(38.0, 32.0), 17.0, Icon::Check, tip, i.played).clicked() {
            self.set_played(i, !i.played);
        }
        if self.admin {
            if icon_button(ui, c(1.0), vec2(38.0, 32.0), 15.0, Icon::Pencil, "Edit details", false).clicked() {
                self.edit(i);
            }
        } else {
            icon(&p, c(1.0), 15.0, Icon::Pencil, white(0.3));
            ui.interact(Rect::from_center_size(c(1.0), vec2(38.0, 32.0)), ui.scope_id().with("no-edit"), egui::Sense::hover())
                .on_hover_text("Only administrators of the server can edit details");
        }
        let more = icon_button(ui, c(2.0), vec2(38.0, 32.0), 17.0, Icon::More, "More", false);
        menu(&more, 240.0, |ui| self.item_menu(ui, i));

        if i.kind == Kind::Album {
            return;
        }
        let area = Rect::from_min_size(pos2(g.right() + 32.0, at.y), vec2(120.0, 32.0));
        let resp = click(ui, area, "stars");
        let over = resp.hover_pos().map(|m| (((m.x - area.left()) / 24.0).floor() + 1.0).clamp(1.0, 5.0));
        let (stars, mine) = i.stars();
        let show = over.unwrap_or((stars * 2.0).round() / 2.0);
        for n in 0..5 {
            let left = show - n as f32;
            let ic = if left >= 1.0 {
                Icon::Star
            } else if left >= 0.5 {
                Icon::StarHalf
            } else {
                Icon::StarEmpty
            };
            icon(&p, pos2(area.left() + 12.0 + 24.0 * n as f32, area.center().y), 16.0, ic, if over.is_some() { AMBER } else { TEXT });
        }
        if let (true, Some(s)) = (resp.clicked(), over) {
            let (id, r) = (i.id.clone(), s as f64 * 2.0);
            self.store.patch(&id, |x| x.my_rating = Some(r));
            self.change("", move |a| a.set_rating(&id, r));
        }
        let tip = match (mine, i.community_rating) {
            (true, _) => "Your rating".to_owned(),
            (false, Some(c)) => format!("Rated {c:.1} by everyone · click to give yours"),
            _ => "Rate it".to_owned(),
        };
        resp.on_hover_text(tip);
    }

    fn episode(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, e: &Item) -> f32 {
        let still = Rect::from_min_size(pos2(x, y), vec2(224.0, 126.0));
        let row = Rect::from_min_size(still.min, vec2(width, 126.0));
        if ui.is_rect_visible(row) {
            let resp = click(ui, row, ("episode", &e.id));
            let play = ui.interact(still, resp.id.with("play"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let p = ui.painter().clone();
            picture(&p, &mut self.images, still, Pic::still(e).as_ref(), RADIUS, 0.5);
            if let Some(part) = e.progress() {
                progress(&p, still, part);
            }
            let h = ui.ctx().animate_bool_with_time(play.id, play.hovered(), 0.08);
            if h > 0.0 {
                p.rect_filled(still, RADIUS, Color32::from_black_alpha((110.0 * h) as u8));
                p.circle_filled(still.center(), 24.0, AMBER.gamma_multiply(h));
                icon(&p, still.center() + vec2(1.5, 0.0), 18.0, Icon::Play, Color32::from_rgb(0x1a, 0x14, 0x05).gamma_multiply(h));
            }
            let tx = x + 248.0;
            let w = width - 248.0;
            let title = text(&p, pos2(tx, y + 12.0), Align2::LEFT_CENTER, &e.name, 16.0, Weight::Medium, TEXT, w - 60.0);
            if resp.hovered() && !play.hovered() {
                p.hline(title.x_range(), title.bottom() - 1.0, Stroke::new(1.0, white(0.5)));
            }
            let number = e.index.map(|n| format!("E{n}")).unwrap_or_default();
            let r = text(&p, pos2(tx, y + 35.0), Align2::LEFT_CENTER, &number, 14.0, Weight::Regular, DIM, 80.0);
            let r = text(&p, pos2(r.right() + 14.0, y + 35.0), Align2::LEFT_CENTER, &duration(e.runtime), 14.0, Weight::Regular, DIM, 100.0);
            if e.played {
                icon(&p, pos2(r.right() + 20.0, y + 35.0), 13.0, Icon::Check, DIM);
            }
            let g = layout(&p, &e.overview, 14.0, Weight::Regular, DIM, w, 4, 20.0);
            p.galley(pos2(tx, y + 46.0), g, DIM);
            let more = icon_button(ui, pos2(x + width - 16.0, y + 14.0), vec2(32.0, 28.0), 15.0, Icon::More, "More", false);
            menu(&more, 240.0, |ui| self.item_menu(ui, e));
            resp.context_menu(|ui| {
                ui.set_width(240.0);
                self.item_menu(ui, e)
            });
            if play.clicked() {
                self.play(e, false);
            } else if resp.clicked() {
                self.nav.open(Page::of(e));
            }
        }
        y + 150.0
    }

    #[allow(clippy::too_many_arguments)]
    fn track(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, n: usize, t: &Item, album: &Item) -> f32 {
        let r = Rect::from_min_size(pos2(x, y), vec2(width, 44.0));
        if ui.is_rect_visible(r) {
            let resp = click(ui, r, ("track", &t.id));
            let p = ui.painter().clone();
            let on = self.player.is_playing(&t.id);
            p.rect_filled(r.expand2(vec2(8.0, 0.0)), 6.0, white(0.07 * hover(ui, &resp)));
            let number = t.index.unwrap_or(n as i64 + 1).to_string();
            let c = pos2(x + 12.0, r.center().y);
            if resp.hovered() || on {
                icon(&p, c, 12.0, Icon::Play, if on { AMBER } else { TEXT });
            } else {
                text(&p, c, Align2::CENTER_CENTER, &number, 14.0, Weight::Regular, DIM, 40.0);
            }
            text(&p, pos2(x + 44.0, c.y), Align2::LEFT_CENTER, &t.name, 16.0, Weight::Medium, if on { AMBER } else { TEXT }, width - 140.0);
            text(&p, pos2(r.right(), c.y), Align2::RIGHT_CENTER, &crate::model::clock(t.runtime), 14.0, Weight::Regular, DIM, 90.0);
            if resp.clicked() {
                self.play_album(album, n);
            }
            resp.context_menu(|ui| {
                ui.set_width(240.0);
                self.item_menu(ui, t)
            });
        }
        y + 44.0
    }

    /// Round portraits with a name and a role: 128 across, every 160.
    fn faces(&mut self, ui: &mut Ui, x: f32, y: f32, width: f32, cast: &[(String, String, String, Option<String>)], fold: bool) -> f32 {
        let n = (((width + 32.0) / 160.0).floor() as usize).max(1);
        let id = Id::unique(("faces", cast.first().map(|c| &c.0), cast.len()));
        let mut open: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
        let shown = if fold && !open { n } else { cast.len() };
        if fold && cast.len() > n {
            let label = if open { "Show less" } else { "Show all" };
            let r = text(ui.painter(), pos2(x + width, y - 28.0), Align2::RIGHT_CENTER, label, 14.0, Weight::Medium, DIM, 120.0);
            if click(ui, r.expand(6.0), "show-all").clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
        }
        for (k, (pid, name, role, image)) in cast.iter().take(shown).enumerate() {
            let r = Rect::from_min_size(pos2(x + (k % n) as f32 * 160.0, y + (k / n) as f32 * 214.0), vec2(128.0, 128.0));
            let all = r.with_max_y(r.bottom() + 56.0);
            if !ui.is_rect_visible(all) {
                continue;
            }
            let resp = click(ui, all, ("face", pid, k));
            let p = ui.painter().clone();
            let pic = Pic::person(pid, image);
            picture(&p, &mut self.images, r, pic.as_ref(), 64.0, 0.2);
            if pic.is_none() {
                icon(&p, r.center(), 48.0, Icon::Person, white(0.25));
            }
            p.circle_stroke(r.center(), 63.0, Stroke::new(2.0, AMBER.gamma_multiply(hover(ui, &resp))));
            text(&p, pos2(r.center().x, r.bottom() + 26.0), Align2::CENTER_CENTER, name, 14.0, Weight::Medium, TEXT, 144.0);
            text(&p, pos2(r.center().x, r.bottom() + 46.0), Align2::CENTER_CENTER, role, 14.0, Weight::Regular, DIM, 144.0);
            if resp.clicked() {
                self.nav.open(Page::Person(pid.clone(), name.clone()));
            }
        }
        y + shown.min(cast.len()).div_ceil(n) as f32 * 214.0
    }

    // ----- What can be done with one -----

    pub fn edit(&mut self, i: &Item) {
        self.dialog = Some(Dialog::Edit {
            id: i.id.clone(),
            name: i.name.clone(),
            original: i.original_name.clone(),
            year: i.year.map(|y| y.to_string()).unwrap_or_default(),
            genres: i.genres.join(", "),
            overview: i.overview.clone(),
        });
    }

    pub fn item_menu(&mut self, ui: &mut Ui, i: &Item) {
        let library = !i.collection.is_empty();
        if library {
            if self.admin && menu_row(ui, "Scan for new files", false) {
                let id = i.id.clone();
                self.change("Scanning…", move |a| a.post(&format!("/Items/{id}/Refresh?metadataRefreshMode=Default&imageRefreshMode=Default"), None));
            }
            if self.config.covers.contains_key(&i.id) {
                if menu_row(ui, "Automatic sidebar picture", false) {
                    self.config.covers.remove(&i.id);
                    self.config.save();
                }
            } else {
                plain_row(ui, "Sidebar picture: best rated title", "Right-click a title to choose another");
            }
            return;
        }
        let watchable = matches!(i.kind, Kind::Movie | Kind::Episode | Kind::Series | Kind::Season);
        if i.position > 0.0 && i.is_playable() && menu_row(ui, "Play from the start", false) {
            self.play(&Item { position: 0.0, ..i.clone() }, false);
        }
        if !i.is_playable() && menu_row(ui, "Shuffle", false) {
            self.play(i, true);
        }
        if menu_row(ui, "Play next", false) {
            self.queue(i, true);
        }
        if menu_row(ui, "Add to queue", false) {
            self.queue(i, false);
        }
        menu_line(ui);
        if watchable {
            if menu_row(ui, if i.played { "Mark as not watched" } else { "Mark as watched" }, false) {
                self.set_played(i, !i.played);
            }
            if i.kind == Kind::Episode && !i.series_id.is_empty() && menu_row(ui, "Go to the show", false) {
                self.nav.open(Page::Detail(Item { id: i.series_id.clone(), name: i.series_name.clone(), kind: Kind::Series, ..Default::default() }));
            }
        }
        if menu_row(ui, if i.favorite { "Remove from favorites" } else { "Add to favorites" }, false) {
            self.set_favorite(i, !i.favorite);
        }
        if matches!(i.kind, Kind::Movie | Kind::Series | Kind::Album) {
            let path = self.nav.path();
            if let Some(Page::Library(v)) = path.first()
                && menu_row(ui, &format!("Use as picture for {}", v.name), false)
            {
                self.config.covers.insert(v.id.clone(), i.id.clone());
                self.config.save();
            }
        }
        if self.admin {
            menu_line(ui);
            if menu_row(ui, "Edit details…", false) {
                self.edit(i);
            }
            if menu_row(ui, "Refresh details from the internet", false) {
                let id = i.id.clone();
                self.change("Refreshing…", move |a| {
                    a.post(&format!("/Items/{id}/Refresh?metadataRefreshMode=FullRefresh&imageRefreshMode=Default&replaceAllMetadata=false"), None)
                });
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    Play,
    Shuffle,
    Queue,
}

/// A card's two lines. An episode is known by its show first.
fn card_lines(i: &Item, wide: bool) -> (String, String) {
    match i.kind {
        Kind::Episode if !i.series_name.is_empty() => (i.series_name.clone(), format!("{} · {}", i.subtitle(), i.name)),
        Kind::Movie if wide && i.position > 0.0 => (i.name.clone(), format!("{} left", duration(i.runtime - i.position))),
        Kind::Audio => (i.name.clone(), i.artist.clone()),
        _ => (i.name.clone(), i.subtitle()),
    }
}

/// A summary cut after `rows` lines with "… Read more" at its end; a click shows all of it.
fn read_more(ui: &mut Ui, at: egui::Pos2, width: f32, s: &str, rows: usize, id: &str) -> f32 {
    let p = ui.painter().clone();
    let id = Id::unique(("more", id));
    let open: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    let all = layout(&p, s, 16.0, Weight::Regular, TEXT, width, 1000, 24.0);
    if open || all.rows.len() <= rows {
        let r = Rect::from_min_size(at, all.size());
        p.galley(at, all, TEXT);
        if open && click(ui, r, "read-less").clicked() {
            ui.data_mut(|d| d.insert_temp(id, false));
        }
        return r.bottom();
    }
    let cut = |chars: usize| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let format = |c| egui::TextFormat {
            line_height: Some(24.0),
            extra_letter_spacing: letter_spacing(16.0),
            ..egui::TextFormat::simple(font(16.0, Weight::Regular), c)
        };
        let start: String = s.chars().take(chars).collect();
        job.append(&format!("{}… ", start.trim_end()), 0.0, format(TEXT));
        job.append("Read\u{a0}more", 0.0, format(DIM));
        p.layout_job(job)
    };
    // The most that fits. Remembered: it only changes with the text or the width.
    let key = id.with((width as i32, s.len(), p.ctx().pixels_per_point().to_bits()));
    let fit: usize = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| {
        let (mut lo, mut hi) = (0, s.chars().count());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if cut(mid).rows.len() <= rows { lo = mid } else { hi = mid }
        }
        // Back to the end of a word.
        let kept: String = s.chars().take(lo).collect();
        let fit = kept.rfind(char::is_whitespace).map(|b| kept[..b].chars().count()).unwrap_or(lo);
        ui.data_mut(|d| d.insert_temp(key, fit));
        fit
    });
    let g = cut(fit);
    let r = Rect::from_min_size(at, g.size());
    p.galley(at, g, TEXT);
    if click(ui, r, "read-more").clicked() {
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    r.bottom()
}

/// "Directed by  Hideaki Anno" and so on, in two groups. Returns its end.
fn facts_table(ui: &mut Ui, x: f32, y: f32, width: f32, i: &Item) -> f32 {
    let original = if i.original_name != i.name { i.original_name.clone() } else { String::new() };
    let studios = i.studios.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let genres = i.genres.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    let first = if i.kind == Kind::Series {
        vec![("Original name", original), ("Studio", studios), ("Genre", genres)]
    } else {
        vec![("Original name", original), ("Directed by", i.people_of(&["Director"])), ("Written by", i.people_of(&["Writer"])), ("Genre", genres)]
    };
    let second = vec![("Video", i.video_line()), ("Audio", i.audio_line()), ("Subtitles", i.subtitle_line())];
    let p = ui.painter().clone();
    let groups: Vec<Vec<_>> =
        [first, second].into_iter().map(|g| g.into_iter().filter(|f| !f.1.is_empty()).collect()).filter(|g: &Vec<_>| !g.is_empty()).collect();
    let label = groups.iter().flatten().map(|f| text_width(&p, f.0, 14.0, Weight::Regular)).fold(0.0, f32::max) + 64.0;
    let mut y = y;
    for (n, g) in groups.iter().enumerate() {
        if n > 0 {
            y += 24.0;
        }
        for (name, value) in g {
            text(&p, pos2(x, y + 14.0), Align2::LEFT_CENTER, name, 14.0, Weight::Regular, DIM, label);
            text(&p, pos2(x + label, y + 14.0), Align2::LEFT_CENTER, value, 14.0, Weight::Medium, TEXT, width - label);
            y += 28.0;
        }
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_has_six_posters_of_224() {
        assert_eq!(columns(1920.0 - LEFT - EDGE, POSTER), (6, 224.0));
        // Any width: whole cards, filling the row to its edge.
        for w in 600..3000 {
            let (n, c) = columns(w as f32, POSTER);
            assert!((n as f32 * (c + GAP) - GAP - w as f32).abs() < 0.1);
            assert!(c >= 220.0, "{w}: {n} × {c}");
        }
    }

    #[test]
    fn cards_say_what_matters() {
        let e = Item {
            kind: Kind::Episode,
            name: "Bury Me Deep".into(),
            series_name: "Hell Girl".into(),
            parent_index: Some(4),
            index: Some(4),
            ..Default::default()
        };
        assert_eq!(card_lines(&e, true), ("Hell Girl".into(), "S4 · E4 · Bury Me Deep".into()));
        let m = Item { kind: Kind::Movie, name: "Raw".into(), year: Some(2017), runtime: 6000.0, position: 3000.0, ..Default::default() };
        assert_eq!(card_lines(&m, false).1, "2017");
        assert_eq!(card_lines(&m, true).1, "50m left");
    }
}
