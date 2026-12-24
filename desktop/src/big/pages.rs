//! The pages of big picture.

use super::{Act, App, Page, Sheet, X, art, edge, focus::*, glide, keyboard, lift, pill, pill_width};
use crate::{
    api::{Browse, Filter, PAGE, Query, Sort},
    app::initial,
    images::Pic,
    model::{Item, Kind, count, duration},
    rules::Quality,
    ui::*,
};
use egui::{Align2, Color32, Id, Rect, Shape as Paint, Stroke, StrokeKind, Ui, epaint::RectShape, pos2, vec2};

/// How things in a line look.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// The large cards at the top of Home.
    Hero,
    /// An episode's picture, with its name below.
    Still,
    Poster,
    Square,
    Face,
}

impl Shape {
    fn size(self) -> egui::Vec2 {
        match self {
            Shape::Hero => vec2(800.0, 446.0),
            Shape::Still => vec2(408.0, 230.0),
            Shape::Poster => vec2(192.0, 288.0),
            Shape::Square => vec2(230.0, 230.0),
            Shape::Face => vec2(150.0, 150.0),
        }
    }
    fn gap(self) -> f32 {
        match self {
            Shape::Face => 44.0,
            Shape::Poster => 22.0,
            _ => 26.0,
        }
    }
    /// What's written below a card.
    fn text(self) -> f32 {
        match self {
            Shape::Hero => 0.0,
            Shape::Still | Shape::Square | Shape::Face => 72.0,
            Shape::Poster => 44.0,
        }
    }
    fn of(items: &[Item]) -> Shape {
        match items.first().map(|i| i.kind) {
            Some(Kind::Album | Kind::Artist | Kind::Audio) => Shape::Square,
            _ => Shape::Poster,
        }
    }
}

const LABEL: f32 = 56.0;

/// One stop on a page: its name, what's in it, and where it is.
struct Block {
    key: String,
    label: String,
    items: Vec<Item>,
    shape: Shape,
    y: f32,
    /// A collection: a large picture first, then what's in it.
    whole: Option<Item>,
}

impl Block {
    fn row(&self) -> Row {
        Row::line(self.key.clone(), self.items.len() + self.whole.is_some() as usize)
    }
    fn height(&self) -> f32 {
        if self.whole.is_some() {
            return 446.0 + 44.0;
        }
        (if self.label.is_empty() { 0.0 } else { LABEL }) + self.shape.size().y + self.shape.text()
    }
}

pub fn key_of(p: &Page) -> String {
    match p {
        Page::Library(i) | Page::Detail(i) => format!("{}-{}", p.title().len(), i.id),
        Page::Person(id, _) => id.clone(),
        _ => p.title().to_owned(),
    }
}

/// Home's first two lines. The large cards are what was left part-way; when that's nothing, what's
/// next in the shows being watched. Below them the next episodes, without those already above.
pub fn first_lines(part: &[Item], next: &[Item]) -> (Vec<Item>, Vec<Item>) {
    if part.is_empty() {
        return (next.to_vec(), vec![]);
    }
    let above = |n: &&Item| !part.iter().any(|p| p.id == n.id || (!p.series_id.is_empty() && p.series_id == n.series_id));
    (part.to_vec(), next.iter().filter(above).cloned().collect())
}

/// The season a show opens on: the first with something left to see, past the specials.
pub fn season_to_open(seasons: &[Item]) -> usize {
    let left = |s: &Item| s.unplayed > 0 && !s.played;
    let real = |s: &Item| s.index != Some(0);
    seasons.iter().position(|s| real(s) && left(s)).or_else(|| seasons.iter().position(real)).unwrap_or(0)
}

/// The episode selected first: the one part-way, else the first not seen.
pub fn episode_to_select(episodes: &[Item]) -> usize {
    episodes.iter().position(|e| e.position > 0.0).or_else(|| episodes.iter().position(|e| !e.played)).unwrap_or(0)
}

/// A line on a title's page: (its row, name, label, cards, shape, how far down).
type Shown<'a> = (usize, &'a str, String, &'a [Item], Shape, f32);
type Walked = (Option<(usize, usize)>, Vec<Act>, bool);

impl App {
    /// Draws the page. True when Left was pressed at its left edge: the rail opens.
    pub fn big_page(&mut self, ui: &mut Ui, page: &Page, acts: Vec<Act>) -> bool {
        let key = key_of(page);
        match page {
            Page::Home => self.big_home(ui, &key, acts),
            Page::Library(v) => self.big_library(ui, &key, v, acts),
            Page::Detail(i) => self.big_detail(ui, &key, i, acts),
            Page::Person(id, name) => {
                let q = Query::Person(id.clone());
                let all = self.store.get(&q).map(|a| a.items.clone());
                self.big_list(ui, &key, name, all, &q, acts)
            }
            Page::Search => self.big_search(ui, &key, acts),
            Page::Settings => self.big_settings(ui, &key, acts),
        }
    }

    /// Moves the page's selection. Returns where it is now, what else was pressed, and whether it
    /// ran into the left edge.
    pub fn walk(&mut self, key: &str, rows: &[Row], acts: Vec<Act>) -> Walked {
        let f = self.big.places.entry(key.to_owned()).or_default();
        let (mut rest, mut left) = (vec![], false);
        for a in acts {
            if a.is_direction() {
                left |= f.go(rows, a) == Moved::Edge && a == Act::Left;
            } else {
                rest.push(a);
            }
        }
        (f.at(rows), rest, left)
    }

    fn big_waiting(&mut self, ui: &Ui, q: &Query, acts: &[Act]) {
        let c = ui.max_rect().center();
        if let Some(e) = self.store.error(q).map(|e| e.to_string()) {
            text(ui.painter(), c - vec2(0.0, 40.0), Align2::CENTER_CENTER, &e, 28.0, Weight::Medium, TEXT, 1400.0);
            let b = Rect::from_center_size(c + vec2(0.0, 40.0), vec2(220.0, 64.0));
            pill(ui, b, None, "Try again", true, "again");
            if acts.contains(&Act::Ok) || self.big.touch(ui, b, "again").1 {
                self.store.refresh();
            }
        } else if ui.input(|i| i.time) - self.big.page.1 > 0.5 {
            spinner(ui.painter(), c, 26.0);
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    // ----- Cards -----

    /// One card. Returns whether the mouse selects it, and clicked it.
    fn big_card(&mut self, ui: &Ui, r: Rect, i: &Item, shape: Shape, on: bool, id: (&str, usize)) -> (bool, bool) {
        // Covers among posters stay square, standing on the same line.
        let square = shape == Shape::Poster && Shape::of(std::slice::from_ref(i)) == Shape::Square;
        let r = if square { r.with_min_y(r.bottom() - r.width()) } else { r };
        let touched = self.big.touch(ui, r, id);
        let by = if shape == Shape::Hero { 10.0 } else { 7.0 };
        let (q, t) = lift(ui, id, r, on, by);
        let p = ui.painter().clone();
        let below = pos2(r.left(), r.bottom() + 30.0 + 6.0 * t);
        if shape == Shape::Face {
            if !art(self, &p, q, r.size(), Pic::person(&i.id, &i.primary).as_ref(), 75.0, 0.2) {
                initial(&p, q, &i.name);
            }
            edge(&p, q, q.width() / 2.0, t);
            let c = pos2(r.center().x, below.y);
            text(&p, c, Align2::CENTER_CENTER, &i.name, 20.0, Weight::Medium, TEXT, r.width() + 34.0);
            text(&p, c + vec2(0.0, 26.0), Align2::CENTER_CENTER, &i.overview, 18.0, Weight::Regular, white(0.6), r.width() + 34.0);
            return touched;
        }
        let wide = matches!(shape, Shape::Hero | Shape::Still);
        let pic = if wide { Pic::still(i) } else { Pic::poster(i) };
        // The large cards show the show's own artwork: an episode's still is often too small.
        let pic = if shape == Shape::Hero { Pic::backdrop(i).or(pic) } else { pic };
        if !art(self, &p, q, r.size(), pic.as_ref(), 10.0, if wide { 0.35 } else { 0.5 }) && pic.is_none() {
            let g = layout(&p, &i.name, 22.0, Weight::Medium, white(0.8), q.width() - 32.0, 4, 30.0);
            p.galley(q.center() - g.size() / 2.0, g, TEXT);
        }
        let name = if i.series_name.is_empty() { &i.name } else { &i.series_name };
        let more = if i.series_name.is_empty() { i.subtitle() } else { [i.subtitle(), i.name.clone()].join("  ·  ") };
        if shape == Shape::Hero {
            fade(&p, q, 220.0, 10);
            let line = i.progress();
            let y = q.bottom() - if line.is_some() { 98.0 } else { 78.0 };
            let left = if i.position > 0.0 { format!("  ·  {} left", duration(i.runtime - i.position)) } else { String::new() };
            text(&p, pos2(q.left() + 32.0, y), Align2::LEFT_CENTER, name, 32.0, Weight::Medium, TEXT, q.width() - 64.0);
            text(&p, pos2(q.left() + 32.0, y + 36.0), Align2::LEFT_CENTER, &format!("{more}{left}"), 22.0, Weight::Regular, white(0.78), q.width() - 64.0);
            if let Some(part) = line {
                bar(&p, Rect::from_min_size(pos2(q.left() + 32.0, q.bottom() - 32.0), vec2(q.width() - 64.0, 6.0)), part);
            }
        } else if let Some(part) = i.progress() {
            bar(&p, Rect::from_min_size(pos2(q.left() + 14.0, q.bottom() - 20.0), vec2(q.width() - 28.0, 6.0)), part);
        }
        if i.played && shape != Shape::Hero {
            let c = pos2(q.right() - 26.0, q.top() + 26.0);
            p.circle_filled(c, 15.0, Color32::from_black_alpha(170));
            icon(&p, c, 17.0, Icon::Tick, TEXT);
        }
        edge(&p, q, 10.0, t);
        match shape {
            Shape::Still | Shape::Square => {
                text(&p, below, Align2::LEFT_CENTER, name, 22.0, Weight::Medium, TEXT, r.width());
                text(&p, below + vec2(0.0, 28.0), Align2::LEFT_CENTER, &more, 19.0, Weight::Regular, white(0.6), r.width());
            }
            // Posters carry their name themselves: only the selected one spells it out.
            Shape::Poster if t > 0.0 => {
                text(&p, below - vec2(0.0, 2.0), Align2::LEFT_CENTER, name, 20.0, Weight::Medium, white(t), r.width() + shape.gap());
            }
            _ => {}
        }
        touched
    }

    /// A line of cards from (x, y), scrolled so the selected one is in sight. Returns what the
    /// mouse did: which card, and whether it was clicked.
    fn cards(&mut self, ui: &mut Ui, id: &str, x: f32, y: f32, items: &[Item], shape: Shape, at: Option<usize>, offset: usize) -> Option<(usize, bool)> {
        let ctx = ui.ctx().clone();
        let view = ui.clip_rect().right() - x;
        let size = shape.size();
        let step = size.x + shape.gap();
        let key = Id::unique(("line", id));
        let mut to: f32 = ctx.data(|d| d.get_temp(key.with("to"))).unwrap_or(0.0);
        if let Some(at) = at {
            to = keep_in_view(to, at as f32 * step, size.x, view, if view > 1000.0 { 110.0 } else { 40.0 });
            to = to.min((items.len() as f32 * step - shape.gap() + 60.0 - view).max(0.0));
            to = self.big.scroll_to(&ctx, key, to);
        }
        let scroll = glide(&ctx, key, to, 14.0);
        let mut touched = None;
        let draw = |app: &mut App, n: usize, on: bool, touched: &mut Option<(usize, bool)>| {
            let r = Rect::from_min_size(pos2(x + n as f32 * step - scroll, y), size);
            if r.right() < ui.clip_rect().left() || r.left() > ui.clip_rect().right() + step {
                return;
            }
            let (over, clicked) = app.big_card(ui, r, &items[n], shape, on, (id, n + offset));
            if over || clicked {
                *touched = Some((n, clicked));
            }
        };
        let from = (scroll / step).floor().max(0.0) as usize;
        let last = (from + (view / step).ceil() as usize + 2).min(items.len());
        // The selected one last: it lies over its neighbours.
        for n in from.saturating_sub(1)..last {
            if Some(n) != at {
                draw(self, n, false, &mut touched);
            }
        }
        if let Some(n) = at.filter(|n| *n < items.len()) {
            draw(self, n, true, &mut touched);
        }
        touched
    }

    /// What OK does with a card.
    fn big_open(&mut self, i: &Item, play: bool) {
        if play && i.is_playable() || i.kind == Kind::Audio {
            self.big_play(i);
        } else {
            self.nav.open(Page::of(i));
        }
    }

    // ----- Home -----

    fn big_home(&mut self, ui: &mut Ui, key: &str, acts: Vec<Act>) -> bool {
        let part = self.store.get(&Query::Resume);
        let next = self.store.get(&Query::NextUp);
        let views = self.views();
        if part.is_none() && views.is_empty() {
            let q = if self.store.error(&Query::Views).is_some() { Query::Views } else { Query::Resume };
            self.big_waiting(ui, &q, &acts);
            return acts.contains(&Act::Left);
        }
        let items = |a: &Option<std::sync::Arc<crate::api::Answer>>| a.as_ref().map(|a| a.items.clone()).unwrap_or_default();
        let (hero, next) = first_lines(&items(&part), &items(&next));
        let mut blocks: Vec<Block> = vec![];
        let mut add = |key: String, label: String, items: Vec<Item>, shape: Shape, whole: Option<Item>| {
            if !items.is_empty() || whole.is_some() {
                blocks.push(Block { key, label, items, shape, y: 0.0, whole });
            }
        };
        add("hero".into(), String::new(), hero, Shape::Hero, None);
        add("next".into(), "Next up".into(), next, Shape::Still, None);
        for v in views.iter().filter(|v| v.collection != "boxsets") {
            let items = items(&self.store.get(&Query::Latest(v.id.clone())));
            let shape = Shape::of(&items);
            add(format!("latest-{}", v.id), format!("Recently added in {}", v.name), items, shape, None);
        }
        // The newest collections, each with what's in it.
        if let Some(v) = views.iter().find(|v| v.collection == "boxsets") {
            let b = Browse { parent: v.id.clone(), collection: "boxsets".into(), sort: Sort::Added, ..Default::default() };
            for c in items(&self.store.get(&Query::Library(b, 0))).into_iter().take(4) {
                let inside = items(&self.store.get(&Query::CollectionItems(c.id.clone())));
                add(format!("box-{}", c.id), c.name.clone(), inside, Shape::Poster, Some(c));
            }
        }
        let mut y = 56.0;
        for b in &mut blocks {
            b.y = y;
            y += b.height() + 24.0;
        }
        let rows: Vec<Row> = blocks.iter().map(Block::row).collect();
        let (at, rest, left) = self.walk(key, &rows, acts);
        let Some((row, col)) = at else {
            text(ui.painter(), ui.max_rect().center(), Align2::CENTER_CENTER, "Nothing here yet.", 28.0, Weight::Medium, white(0.7), 900.0);
            return left;
        };
        let b = &blocks[row];
        let chosen = if b.whole.is_some() { if col == 0 { b.whole.clone() } else { b.items.get(col - 1).cloned() } } else { b.items.get(col).cloned() };
        self.wash(ui, chosen.as_ref().and_then(|i| Pic::backdrop(i).or_else(|| Pic::poster(i))));

        // The first line stays at the top; the others come up so the one before still peeks in.
        let full = ui.max_rect();
        let to = if row == 0 { 0.0 } else { (b.y - full.height() * 0.24).min(y + 40.0 - full.height()).max(0.0) };
        let to = self.big.scroll_to(ui.ctx(), Id::unique("home-scroll"), to);
        let scroll = glide(ui.ctx(), Id::unique("home-scroll"), to, 12.0);
        ui.set_clip_rect(full.with_min_x(X - 24.0));
        let mut touched = None;
        for (n, b) in blocks.iter().enumerate() {
            let y = b.y - scroll;
            if y > full.bottom() + 300.0 || y + b.height() < -60.0 {
                continue;
            }
            let at = (n == row && self.big.rail.is_none()).then_some(col);
            if let Some(t) = self.block(ui, b, X, y, at) {
                touched = Some((n, t.0, t.1));
            }
        }
        if let Some((r, c, _)) = touched {
            self.big.select(key, &rows, r, c);
        }
        let plays = matches!(b.shape, Shape::Hero | Shape::Still);
        if let (Some(i), None) = (&chosen, touched.filter(|t| t.2)) {
            for a in rest {
                match a {
                    Act::Ok => self.big_open(i, plays),
                    Act::Menu => self.sheet_for(i),
                    Act::Pause if i.is_playable() => self.big_play(i),
                    _ => {}
                }
            }
        }
        if let Some((r, c, true)) = touched {
            let b = &blocks[r];
            let i = if b.whole.is_some() { if c == 0 { b.whole.as_ref() } else { b.items.get(c - 1) } } else { b.items.get(c) };
            if let Some(i) = i.cloned() {
                self.big_open(&i, matches!(b.shape, Shape::Hero | Shape::Still));
            }
        }
        left
    }

    fn block(&mut self, ui: &mut Ui, b: &Block, x: f32, y: f32, at: Option<usize>) -> Option<(usize, bool)> {
        let p = ui.painter().clone();
        let Some(whole) = &b.whole else {
            let mut y = y;
            if !b.label.is_empty() {
                text(&p, pos2(x, y + 16.0), Align2::LEFT_CENTER, &b.label, 26.0, Weight::Medium, TEXT, 1400.0);
                y += LABEL;
            }
            return self.cards(ui, &b.key, x, y, &b.items, b.shape, at, 0);
        };
        // A collection: its picture on the left, its films beside it.
        let r = Rect::from_min_size(pos2(x, y), vec2(627.0, 446.0));
        let mut touched = self.big.touch(ui, r, (&b.key, "whole"));
        let on = at == Some(0);
        let (q, t) = lift(ui, (&b.key, "whole"), r, on, 9.0);
        let first = b.items.iter().find_map(Pic::backdrop);
        let pic = Pic::backdrop(whole).or(first).or_else(|| Pic::poster(whole));
        art(self, &p, q, r.size(), pic.as_ref(), 10.0, 0.3);
        if t > 0.0 {
            p.rect_filled(q, 10.0, Color32::from_black_alpha((120.0 * t) as u8));
            p.circle_filled(q.center() - vec2(0.0, 24.0), 42.0, white(t));
            icon(&p, q.center() + vec2(3.0, -24.0), 30.0, Icon::Play, Color32::from_rgb(0x1d, 0x1f, 0x20).gamma_multiply(t));
            text(&p, q.center() + vec2(0.0, 56.0), Align2::CENTER_CENTER, "Open collection", 24.0, Weight::Medium, white(t), 500.0);
        }
        edge(&p, q, 10.0, t);
        let x = r.right() + 36.0;
        text(&p, pos2(x, y + 28.0), Align2::LEFT_CENTER, &b.label, 40.0, Weight::Medium, TEXT, 1000.0);
        let n = count(b.items.len() as i64, "title");
        text(&p, pos2(x, y + 78.0), Align2::LEFT_CENTER, &n, 23.0, Weight::Regular, white(0.7), 800.0);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).id_salt(&b.key));
        inner.set_clip_rect(ui.clip_rect().with_min_x(x - 14.0));
        let inside = self.cards(&mut inner, &b.key, x, y + 158.0, &b.items, Shape::Poster, at.filter(|a| *a > 0).map(|a| a - 1), 1);
        if let Some((n, c)) = inside {
            return Some((n + 1, c));
        }
        touched.0 |= touched.1;
        touched.0.then_some((0, touched.1))
    }

    // ----- Libraries and lists -----

    /// Cards in lines of eight. `get` knows them one by one, so a library of ten thousand is as
    /// quick as one of ten. Returns what the mouse did.
    fn grid_big(
        &mut self,
        ui: &mut Ui,
        id: &str,
        y: f32,
        n: usize,
        shape: Shape,
        at: Option<usize>,
        get: impl Fn(&mut App, usize) -> Option<Item>,
    ) -> Option<(usize, bool)> {
        let (columns, size, step) = grid_of(ui.max_rect().width(), shape);
        let seen = ui.clip_rect();
        let from = (((seen.top() - y) / step.y).floor() - 1.0).max(0.0) as usize * columns;
        let to = ((((seen.bottom() - y) / step.y).ceil() + 1.0).max(0.0) as usize * columns).min(n);
        let mut touched = None;
        let mut draw = |app: &mut App, k: usize, on: bool| {
            let r = Rect::from_min_size(pos2(X + (k % columns) as f32 * step.x, y + (k / columns) as f32 * step.y), size);
            match get(app, k) {
                Some(i) => {
                    let (over, clicked) = app.big_card(ui, r, &i, shape, on, (id, k));
                    if over || clicked {
                        touched = Some((k, clicked));
                    }
                }
                None => _ = ui.painter().rect_filled(r, 10.0, white(0.05)),
            }
        };
        for k in from..to {
            if Some(k) != at {
                draw(self, k, false);
            }
        }
        if let Some(k) = at {
            draw(self, k, true);
        }
        touched
    }

    /// Where to scroll a grid to, so the selected line is in sight.
    fn grid_scroll(&self, ui: &Ui, id: &str, top: f32, at: Option<usize>, n: usize, shape: Shape) -> f32 {
        let (columns, size, step) = grid_of(ui.max_rect().width(), shape);
        let key = Id::unique(("grid", id));
        let view = ui.max_rect().height();
        let mut to: f32 = ui.data(|d| d.get_temp(key.with("to"))).unwrap_or(0.0);
        to = match at {
            Some(k) => keep_in_view(to, top + (k / columns) as f32 * step.y, size.y + shape.text(), view, 90.0),
            None => 0.0,
        };
        to = to.min((top + n.div_ceil(columns) as f32 * step.y - view + 40.0).max(0.0));
        to = self.big.scroll_to(ui.ctx(), key, to);
        glide(ui.ctx(), key, to, 14.0)
    }

    fn big_library(&mut self, ui: &mut Ui, key: &str, v: &Item, acts: Vec<Act>) -> bool {
        let filter = self.big.filters.get(&v.id).cloned().unwrap_or_default();
        let (sort, reversed) = self.config.sorts.get(&v.id).copied().unwrap_or_default();
        let b = Browse { parent: v.id.clone(), collection: v.collection.clone(), sort, reversed, filter: filter.clone() };
        let first = Query::Library(b.clone(), 0);
        let answer = self.store.get(&first);
        let n = answer.as_ref().map(|a| a.total).unwrap_or(0);
        let shape = answer.as_ref().map(|a| Shape::of(&a.items)).unwrap_or(Shape::Poster);
        let columns = grid_of(ui.max_rect().width(), shape).0;
        let rows = [Row::line("bar", 3), Row::block("all", n, columns)];
        if !self.big.places.contains_key(key) && n > 0 {
            self.big.select(key, &rows, 1, 0);
        }
        let (at, rest, left) = self.walk(key, &rows, acts);
        if answer.is_none() {
            self.big.places.remove(key); // (it starts on the first title, once there is one)
        }
        let (row, col) = at.unwrap_or((0, 0));
        let get = |app: &mut App, k: usize| app.store.get(&Query::Library(b.clone(), k / PAGE)).and_then(|a| a.items.get(k % PAGE).cloned());
        let chosen = if row == 1 { get(self, col) } else { None };
        self.wash(ui, chosen.as_ref().and_then(|i| Pic::backdrop(i).or_else(|| Pic::poster(i))));

        let full = ui.max_rect();
        ui.set_clip_rect(full.with_min_x(X - 24.0));
        let free = self.big.rail.is_none();
        let top = 148.0;
        let scroll = self.grid_scroll(ui, key, top, (row == 1).then_some(col), n, shape);
        let title = text(ui.painter(), pos2(X, 80.0 - scroll), Align2::LEFT_CENTER, &v.name, 42.0, Weight::Medium, TEXT, 700.0);
        if n > 0 {
            text(ui.painter(), pos2(title.right() + 20.0, 84.0 - scroll), Align2::LEFT_CENTER, &n.to_string(), 24.0, Weight::Regular, white(0.6), 200.0);
        }
        let labels = [(Some(Icon::Shuffle), String::new()), (None, sort.label().to_owned()), (None, filter.label().to_owned())];
        let mut x = full.right() - 56.0;
        let mut pressed = (row == 0 && rest.contains(&Act::Ok)).then_some(col);
        let mut touched = None;
        for (k, (i, l)) in labels.iter().enumerate() {
            let w = pill_width(ui.painter(), *i, l);
            let r = Rect::from_min_max(pos2(x - w, 48.0 - scroll), pos2(x, 112.0 - scroll));
            let n = 2 - k;
            pill(ui, r, *i, l, free && row == 0 && col == n, ("bar", n));
            let (over, clicked) = self.big.touch(ui, r, ("bar", n));
            if over || clicked {
                touched = Some((0, n));
            }
            if clicked {
                pressed = Some(n);
            }
            x -= w + 14.0;
        }
        if answer.is_none() {
            self.big_waiting(ui, &first, &rest);
            return left;
        }
        if n == 0 {
            text(
                ui.painter(),
                full.center(),
                Align2::CENTER_CENTER,
                if filter == Filter::All { "Nothing here yet." } else { "Nothing matches." },
                28.0,
                Weight::Medium,
                white(0.7),
                900.0,
            );
        }
        let hit = self.grid_big(ui, key, top - scroll, n, shape, (row == 1 && free).then_some(col), get);
        if let Some((k, clicked)) = hit {
            touched = Some((1, k));
            if clicked && let Some(i) = get(self, k) {
                self.big_open(&i, false);
            }
        }
        if let Some((r, c)) = touched {
            self.big.select(key, &rows, r, c);
        }
        match pressed {
            Some(0) => self.filter_sheet(v, &filter),
            Some(1) => self.sort_sheet(v, sort, reversed),
            Some(2) => {
                self.big.music_away = false;
                let b = b.clone();
                self.store.run(move |api| {
                    let r = api.library_queue(&b, true);
                    Box::new(move |app: &mut App| match r {
                        Ok(q) => app.play_list(q, crate::pages::How::Shuffle),
                        Err(e) => app.say(e.to_string()),
                    })
                });
            }
            _ => {}
        }
        if let Some(i) = chosen {
            self.card_acts(&i, &rest, false);
        }
        left
    }

    fn card_acts(&mut self, i: &Item, acts: &[Act], play: bool) {
        for a in acts {
            match a {
                Act::Ok => self.big_open(i, play),
                Act::Menu => self.sheet_for(i),
                Act::Pause => self.big_play(i),
                _ => {}
            }
        }
    }

    fn filter_sheet(&mut self, v: &Item, now: &Filter) {
        let mut s = Sheet::new("Show");
        let mut all = vec![Filter::All, Filter::Unwatched, Filter::InProgress, Filter::Favorites, Filter::FourK];
        if v.collection == "music" {
            all = vec![Filter::All, Filter::Favorites];
        }
        let genres = self.store.get(&Query::Genres(v.id.clone()));
        all.extend(genres.iter().flat_map(|g| g.items.iter().map(|g| Filter::Genre(g.name.clone()))));
        for f in all {
            let (id, on, label) = (v.id.clone(), f == *now, f.label().to_owned());
            s.add(label, on, move |app| {
                app.big.filters.insert(id.clone(), f.clone());
                app.big.places.retain(|k, _| !k.ends_with(&id));
            });
        }
        self.big.sheet = Some(s);
    }

    fn sort_sheet(&mut self, v: &Item, now: Sort, reversed: bool) {
        let mut s = Sheet::new("Sort");
        for o in Sort::ALL {
            let id = v.id.clone();
            s.add(o.label(), o == now, move |app| {
                app.config.sorts.insert(id.clone(), (o, o == now && reversed));
                app.config.save();
                app.big.places.retain(|k, _| !k.ends_with(&id));
            });
        }
        let id = v.id.clone();
        s.add("Turn the order around", false, move |app| {
            app.config.sorts.insert(id.clone(), (now, !reversed));
            app.config.save();
        });
        self.big.sheet = Some(s);
    }

    /// A page that's one list: what someone was in.
    fn big_list(&mut self, ui: &mut Ui, key: &str, title: &str, items: Option<Vec<Item>>, q: &Query, acts: Vec<Act>) -> bool {
        let Some(items) = items else {
            self.big_waiting(ui, q, &acts);
            return acts.contains(&Act::Left);
        };
        // (Films and music mixed: posters.)
        let shape = if items.iter().all(|i| Shape::of(std::slice::from_ref(i)) == Shape::Square) { Shape::Square } else { Shape::Poster };
        let columns = grid_of(ui.max_rect().width(), shape).0;
        let rows = [Row::block("all", items.len(), columns)];
        let (at, rest, left) = self.walk(key, &rows, acts);
        let at = at.unwrap_or((0, 0));
        let chosen = (at.0 == 0).then(|| items.get(at.1).cloned()).flatten();
        self.wash(ui, chosen.as_ref().or(items.first()).and_then(|i| Pic::backdrop(i).or_else(|| Pic::poster(i))));
        let full = ui.max_rect();
        ui.set_clip_rect(full.with_min_x(X - 24.0));
        let top = 148.0;
        let scroll = self.grid_scroll(ui, key, top, (at.0 == 0).then_some(at.1), items.len(), shape);
        text(ui.painter(), pos2(X, 80.0 - scroll), Align2::LEFT_CENTER, title, 42.0, Weight::Medium, TEXT, 1200.0);
        if items.is_empty() {
            text(ui.painter(), full.center(), Align2::CENTER_CENTER, "Nothing here yet.", 28.0, Weight::Medium, white(0.7), 900.0);
        }
        let sel = (at.0 == 0 && self.big.rail.is_none()).then_some(at.1);
        if let Some((k, clicked)) = self.grid_big(ui, key, top - scroll, items.len(), shape, sel, |_, k| items.get(k).cloned()) {
            self.big.select(key, &rows, 0, k);
            if clicked {
                self.big_open(&items[k], false);
            }
        }
        if let Some(i) = chosen {
            self.card_acts(&i, &rest, false);
        }
        left
    }

    // ----- One title -----

    fn big_detail(&mut self, ui: &mut Ui, key: &str, seed: &Item, acts: Vec<Act>) -> bool {
        // A season is shown on its show's page.
        let q = if seed.kind == Kind::Season && !seed.series_id.is_empty() {
            if self.big.page.1 == ui.input(|i| i.time) {
                self.big.seasons.insert(seed.series_id.clone(), seed.id.clone()); // (just opened)
            }
            Query::Item(seed.series_id.clone())
        } else {
            Query::Item(seed.id.clone())
        };
        let i = match self.store.first(&q) {
            Some(i) => i,
            None if self.store.error(&q).is_some() => {
                self.big_waiting(ui, &q, &acts);
                return false;
            }
            None => seed.clone(),
        };
        let items = |app: &mut App, q: Query| app.store.get(&q).map(|a| a.items.clone()).unwrap_or_default();
        let seasons = if i.kind == Kind::Series { items(self, Query::Seasons(i.id.clone())) } else { vec![] };
        let season = self.big.seasons.get(&i.id).and_then(|id| seasons.iter().position(|s| s.id == *id)).unwrap_or_else(|| season_to_open(&seasons));
        let episodes = match seasons.get(season) {
            Some(s) => items(self, Query::Episodes(i.id.clone(), s.id.clone())),
            None => vec![],
        };
        let inside = match i.kind {
            Kind::Album => items(self, Query::Tracks(i.id.clone())),
            Kind::BoxSet => items(self, Query::CollectionItems(i.id.clone())),
            Kind::Artist => {
                let b = Browse { parent: i.id.clone(), collection: "music".into(), sort: Sort::Year, ..Default::default() };
                items(self, Query::Library(b, 0))
            }
            _ => vec![],
        };
        let similar = if matches!(i.kind, Kind::Movie | Kind::Series) { items(self, Query::Similar(i.id.clone())) } else { vec![] };
        let cast: Vec<Item> = if matches!(i.kind, Kind::Movie | Kind::Series | Kind::Episode) {
            let face = |p: &crate::model::Person| Item {
                id: p.id.clone(),
                name: p.name.clone(),
                overview: if p.role.is_empty() { p.kind.clone() } else { p.role.clone() },
                kind: Kind::Person,
                primary: p.image.clone(),
                ..Default::default()
            };
            i.credits().into_iter().take(30).map(face).collect()
        } else {
            vec![]
        };
        // (Play goes on where the show was left, whichever season is being looked at.)
        let left_at = if season == season_to_open(&seasons) { &episodes[..] } else { &[] };
        let buttons = buttons_of(&i, left_at);

        // What's on the panel, from the top. Heights first, so it can be walked and scrolled.
        let full = ui.max_rect();
        let width = (full.width() - 200.0).min(1600.0);
        let left_x = full.center().x - width / 2.0;
        let (px, pw) = (left_x + 60.0, width - 120.0);
        let story = layout(ui.painter(), &i.overview, 23.0, Weight::Regular, white(0.86), pw * 0.54, 5, 34.0);
        let facts_h = facts_of(&i).len() as f32 * 34.0 + 68.0;
        let mut y = 156.0 + (62.0 + story.size().y).max(facts_h) + 48.0;
        let mut rows = vec![Row::line("buttons", buttons.len())];
        let mut tops = vec![(0.0, 156.0)];
        let mut lines: Vec<Shown> = vec![];
        if seasons.len() > 1 {
            rows.push(Row::line("seasons", seasons.len()).starting(season));
            tops.push((y, 60.0));
            y += 60.0 + 30.0;
        }
        let seasons_y = tops.last().unwrap().0;
        if !episodes.is_empty() {
            let label = if seasons.len() > 1 { String::new() } else { count(episodes.len() as i64, "episode") };
            let h = if label.is_empty() { 0.0 } else { LABEL };
            // Each season has its own place in it.
            rows.push(Row::line(format!("episodes-{}", seasons[season].id), episodes.len()).starting(episode_to_select(&episodes)));
            tops.push((y, h + 230.0 + 84.0));
            lines.push((rows.len() - 1, "episodes", label, &episodes, Shape::Still, y));
            y += h + 230.0 + 84.0 + 34.0;
        }
        let tracks = i.kind == Kind::Album;
        let tracks_y = y;
        if tracks && !inside.is_empty() {
            rows.push(Row::block("tracks", inside.len(), 1));
            tops.push((y, inside.len() as f32 * 62.0));
            y += inside.len() as f32 * 62.0 + 34.0;
        } else if !inside.is_empty() {
            let shape = Shape::of(&inside);
            rows.push(Row::line("inside", inside.len()));
            tops.push((y, shape.size().y + 60.0));
            lines.push((rows.len() - 1, "inside", String::new(), &inside, shape, y));
            y += shape.size().y + shape.text() + 34.0;
        }
        for (name, label, items, shape) in [("cast", "Cast", &cast, Shape::Face), ("similar", "More like this", &similar, Shape::of(&similar))] {
            if !items.is_empty() {
                let h = LABEL + shape.size().y + shape.text();
                rows.push(Row::line(name, items.len()));
                tops.push((y, h));
                lines.push((rows.len() - 1, name, label.to_owned(), items, shape, y));
                y += h + 34.0;
            }
        }

        let (at, rest, _) = self.walk(key, &rows, acts);
        let (row, col) = at.unwrap_or((0, 0));

        // The artwork, whole and sharp; without any, its poster's colours.
        let ctx = ui.ctx().clone();
        let back = Pic::backdrop(&i);
        let pic = back.clone().or_else(|| Pic::poster(&i));
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let blurred = pic.and_then(|p| self.images.blurred(&ctx, &p));
        if let Some(s) = &blurred {
            ui.painter().image(s.tex, full, all, white(s.alpha));
        }
        if let Some(b) = &back {
            art(self, &ui.painter().clone(), full, full.size(), Some(b), 0.0, 0.2);
        }

        // The panel comes up over it, and goes on up as you go down.
        let since = (ctx.input(|i| i.time) - self.big.page.1) as f32;
        let come = egui::emath::easing::cubic_out((since / 0.38).clamp(0.0, 1.0));
        if come < 1.0 {
            ctx.request_repaint();
        }
        let rest_y = full.height() * if back.is_some() { 0.47 } else { 0.12 };
        let (t, h) = tops[row];
        let mut to = if row == 0 { 0.0 } else { (rest_y + t + h + 60.0 - full.height()).max(0.0) };
        if tracks && row > 0 {
            to = keep_in_view(0.0, rest_y + tracks_y + col as f32 * 62.0, 62.0, full.height(), 200.0);
        }
        let to = self.big.scroll_to(&ctx, Id::unique(("detail", key)), to);
        let scroll = glide(&ctx, Id::unique(("detail", key)), to, 11.0);
        let top = rest_y - scroll + (1.0 - come) * 160.0;
        let panel = Rect::from_min_max(pos2(left_x, top), pos2(left_x + width, (top + y + 30.0).max(full.bottom() + 60.0)));
        ui.set_opacity(come);
        let p = ui.painter().clone();
        p.add(egui::Shadow { offset: [0, 0], blur: 60, spread: 0, color: Color32::from_black_alpha(120) }.as_shape(panel, 24.0));
        p.rect_filled(panel, 24.0, BG);
        if let Some(s) = &blurred {
            // Frosted: the same colours that lie behind it, blurred.
            let part = |v: egui::Pos2| pos2(v.x / full.width(), v.y / full.height());
            let uv = Rect::from_min_max(part(panel.min), part(panel.max));
            p.add(Paint::Rect(RectShape::filled(panel, 24.0, white(s.alpha)).with_texture(s.tex, uv)));
        }
        p.rect_filled(panel, 24.0, white(0.045));
        p.rect_stroke(panel, 24.0, Stroke::new(1.0, white(0.1)), StrokeKind::Inside);

        // Buttons
        let mut pressed = (row == 0 && rest.contains(&Act::Ok)).then_some(col);
        let mut touched: Option<(usize, usize)> = None;
        let mut x = px;
        for (n, (ic, label, _)) in buttons.iter().enumerate() {
            let w = pill_width(&p, Some(*ic), label);
            let r = Rect::from_min_size(pos2(x, top + 44.0), vec2(w, 68.0));
            pill(ui, r, Some(*ic), label, (row, col) == (0, n), (key, "button", n));
            let (over, clicked) = self.big.touch(ui, r, (key, "button", n));
            if over {
                touched = Some((0, n));
            }
            if clicked {
                pressed = Some(n);
            }
            x += w + 16.0;
        }

        // Its name and story, and what there is to know on the right.
        let name = if i.kind == Kind::Episode { &i.series_name } else { &i.name };
        text(&p, pos2(px, top + 170.0), Align2::LEFT_CENTER, name, 40.0, Weight::Medium, TEXT, pw * 0.56);
        let mut sy = top + 206.0;
        if i.kind == Kind::Episode {
            sy = text(&p, pos2(px, top + 214.0), Align2::LEFT_CENTER, &format!("{}  ·  {}", i.subtitle(), i.name), 25.0, Weight::Medium, white(0.8), pw * 0.56)
                .bottom()
                + 8.0;
        }
        p.galley(pos2(px, sy), story, TEXT);
        let fx = px + pw * 0.61;
        let mut x = fx;
        for c in chips_of(&i) {
            let w = text_width(&p, &c, 20.0, Weight::Medium) + 28.0;
            let r = Rect::from_min_size(pos2(x, top + 150.0), vec2(w, 40.0));
            p.rect_filled(r, 9.0, Color32::from_black_alpha(110));
            text(&p, r.center(), Align2::CENTER_CENTER, &c, 20.0, Weight::Medium, TEXT, w);
            x += w + 12.0;
        }
        let mut y = top + 228.0;
        for (a, b) in facts_of(&i) {
            let r = text(&p, pos2(fx, y), Align2::LEFT_CENTER, &a, 20.0, Weight::Regular, white(0.6), 200.0);
            text(&p, pos2(r.right().max(fx + 108.0) + 14.0, y), Align2::LEFT_CENTER, &b, 20.0, Weight::Medium, TEXT, pw * 0.39 - 130.0);
            y += 34.0;
        }

        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("panel"));
        inner.set_clip_rect(panel.shrink2(vec2(1.0, 0.0)).with_max_x(panel.right() - 1.0).intersect(full));
        let ui = &mut inner;
        if seasons.len() > 1 {
            let at = rows.iter().position(|r| r.key == "seasons").unwrap();
            let view = panel.right() - px - 30.0;
            let widths: Vec<f32> = seasons.iter().map(|s| pill_width(&p, None, &s.name)).collect();
            let start = |n: usize| widths[..n].iter().map(|w| w + 12.0).sum::<f32>();
            let shown = if row == at { col } else { season };
            let to = keep_in_view(0.0, start(shown), widths[shown], view, 60.0);
            let shift = glide(&ctx, Id::unique((key, "seasons")), to, 14.0);
            let mut clicked_one = None;
            for (n, s) in seasons.iter().enumerate() {
                let r = Rect::from_min_size(pos2(px + start(n) - shift, top + seasons_y), vec2(widths[n], 60.0));
                pill(ui, r, None, &s.name, (row, col) == (at, n), (key, "season", n));
                if n == season && (row, col) != (at, n) {
                    ui.painter().rect_stroke(r, 12.0, Stroke::new(2.5, AMBER), StrokeKind::Inside);
                }
                let (over, clicked) = self.big.touch(ui, r, (key, "season", n));
                if over {
                    touched = Some((at, n));
                }
                if clicked {
                    clicked_one = Some(n);
                }
            }
            // Walking over the seasons shows each one's episodes at once.
            let to = clicked_one.or((row == at && !self.big.mouse).then_some(col));
            if let Some(n) = to.filter(|n| *n != season) {
                self.big.seasons.insert(i.id.clone(), seasons[n].id.clone());
            }
        }
        if tracks {
            let at = rows.iter().position(|r| r.key == "tracks").unwrap_or(9);
            for (n, t) in inside.iter().enumerate() {
                let r = Rect::from_min_size(pos2(px - 20.0, top + tracks_y + n as f32 * 62.0), vec2(pw + 40.0, 58.0));
                if !ui.clip_rect().intersects(r) {
                    continue;
                }
                let on = (row, col) == (at, n);
                if on {
                    ui.painter().rect_filled(r, 12.0, AMBER);
                }
                let (color, dim) = if on { (super::INK, super::INK) } else { (TEXT, white(0.6)) };
                let y = r.center().y;
                let p = ui.painter();
                text(p, pos2(px, y), Align2::LEFT_CENTER, &t.index.unwrap_or(n as i64 + 1).to_string(), 22.0, Weight::Regular, dim, 60.0);
                text(p, pos2(px + 64.0, y), Align2::LEFT_CENTER, &t.name, 24.0, Weight::Medium, color, pw - 260.0);
                text(p, pos2(px + pw, y), Align2::RIGHT_CENTER, &crate::model::clock(t.runtime), 22.0, Weight::Regular, dim, 120.0);
                let (over, clicked) = self.big.touch(ui, r, (key, "track", n));
                if over {
                    touched = Some((at, n));
                }
                if clicked || (on && rest.contains(&Act::Ok)) {
                    self.big.music_away = false;
                    self.play_album(&i, n);
                }
            }
        }
        for (r, name, label, items, shape, y) in &lines {
            let mut y = top + y;
            if y > full.bottom() + 200.0 {
                continue;
            }
            if !label.is_empty() {
                text(ui.painter(), pos2(px, y + 16.0), Align2::LEFT_CENTER, label, 26.0, Weight::Medium, TEXT, 900.0);
                y += LABEL;
            }
            let sel = (row == *r).then_some(col);
            // On its show's page an episode is called by its own name.
            let own: Vec<Item>;
            let items = if *name == "episodes" {
                own = items.iter().map(episode_card).collect();
                &own[..]
            } else {
                items
            };
            let id = format!("{key}-{}", rows[*r].key);
            if let Some((n, clicked)) = self.cards(ui, &id, px, y, items, *shape, sel, 0) {
                touched = Some((*r, n));
                if clicked {
                    self.big_open(&lines_item(&lines, *r, n), *name == "episodes");
                }
            }
            if let Some(n) = sel {
                self.card_acts(&lines_item(&lines, *r, n), &rest, *name == "episodes");
            }
        }
        ui.set_opacity(1.0);
        if row == 0 && rest.contains(&Act::Menu) {
            self.sheet_for(&i);
        }
        if row == 0 && rest.contains(&Act::Pause) {
            self.big_play(&i);
        }
        if let Some((r, c)) = touched {
            self.big.select(key, &rows, r, c);
        }
        if let Some((_, _, what)) = pressed.and_then(|n| buttons.get(n).cloned()) {
            match what {
                Press::Play => self.big_play(&i),
                Press::Restart => self.big_play(&Item { position: 0.0, ..i }),
                Press::Shuffle => {
                    self.big.music_away = false;
                    self.play(&i, true)
                }
                Press::Watched => self.set_played(&i, !i.played),
                Press::Favourite => self.set_favorite(&i, !i.favorite),
                Press::Show => self.nav.open(Page::Detail(Item { id: i.series_id, name: i.series_name, kind: Kind::Series, ..Default::default() })),
                Press::Rate => self.rate_sheet(&i),
                Press::More => self.sheet_for(&i),
            }
        }
        false
    }

    fn rate_sheet(&mut self, i: &Item) {
        let mut s = Sheet::new("Your rating");
        let mine = i.my_rating.map(|r| (r / 2.0).round() as i64);
        for n in (1..=5i64).rev() {
            let id = i.id.clone();
            s.add(count(n, "star"), mine == Some(n), move |app| {
                let (id, r) = (id.clone(), n as f64 * 2.0);
                app.store.patch(&id, |x| x.my_rating = Some(r));
                app.change("Rated", move |a| a.set_rating(&id, r));
            });
        }
        self.big.sheet = Some(s);
    }

    // ----- Search -----

    fn big_search(&mut self, ui: &mut Ui, key: &str, acts: Vec<Act>) -> bool {
        let before = self.search.clone();
        keyboard::typed(ui, &mut self.search, &acts);
        let by_hand = self.search != before;
        let now = ui.input(|i| i.time);
        if self.searched.0 != self.search {
            // Asked once typing pauses.
            if by_hand || self.searched.1 == 0.0 {
                self.searched.1 = now;
            }
            if now - self.searched.1 > 0.35 {
                self.searched = (self.search.clone(), now);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        let term = self.searched.0.trim().to_owned();
        let q = Query::Search(term.clone());
        let found = if term.is_empty() { None } else { self.store.get(&q).map(|a| a.items.clone()) };
        let items = found.clone().unwrap_or_default();
        let columns = grid_of(ui.max_rect().width(), Shape::Poster).0;
        let [a, b] = self.big.keys.rows(false);
        let rows = [a, b, Row::block("found", items.len(), columns)];
        // Typed on a real keyboard: Enter goes to what was found, not to a letter.
        if by_hand {
            self.big.keys.real = true;
        }
        let acts = if self.big.keys.real && acts.contains(&Act::Ok) {
            if !items.is_empty() {
                self.big.select(key, &rows, 2, 0);
                self.big.keys.real = false;
            }
            vec![]
        } else {
            acts
        };
        if acts.iter().any(|a| a.is_direction()) {
            self.big.keys.real = false;
        }
        let (at, rest, left) = self.walk(key, &rows, acts);
        let (row, col) = at.unwrap_or((0, 0));
        let chosen = (row == 2).then(|| items.get(col).cloned()).flatten();
        self.wash(ui, chosen.as_ref().and_then(|i| Pic::backdrop(i).or_else(|| Pic::poster(i))));

        let full = ui.max_rect();
        ui.set_clip_rect(full.with_min_x(X - 24.0));
        let keys_h = self.big.keys.height(false);
        let top = 170.0 + keys_h + 56.0;
        let scroll = self.grid_scroll(ui, key, top, (row == 2).then_some(col), items.len(), Shape::Poster);
        let p = ui.painter().clone();
        icon(&p, pos2(X + 20.0, 92.0 - scroll), 36.0, Icon::Search, white(0.7));
        let hint = if self.search.is_empty() { "Films, shows, episodes, music" } else { &self.search };
        let color = if self.search.is_empty() { white(0.45) } else { TEXT };
        let r = text(&p, pos2(X + 62.0, 92.0 - scroll), Align2::LEFT_CENTER, hint, 42.0, Weight::Medium, color, full.width() - X - 160.0);
        if (now * 1.6) as i64 % 2 == 0 {
            let x = if self.search.is_empty() { X + 58.0 } else { r.right() + 5.0 };
            p.rect_filled(Rect::from_center_size(pos2(x, 92.0 - scroll), vec2(3.0, 44.0)), 1.0, AMBER);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        let sel = (row < 2 && self.big.rail.is_none()).then_some((row, col));
        let mut press = sel.filter(|_| rest.contains(&Act::Ok));
        if let Some((k, clicked)) = self.draw_keyboard(ui, X, 160.0 - scroll, false, sel) {
            self.big.select(key, &rows, k.0, k.1);
            press = clicked.then_some(k).or(press);
        }
        if let Some(k) = press {
            self.big.keys.press(&mut self.search, k, false);
            self.searched.1 = now;
        }
        if found.is_some() && items.is_empty() {
            text(&p, pos2(X, top + 40.0), Align2::LEFT_CENTER, "Nothing found.", 28.0, Weight::Medium, white(0.7), 900.0);
        } else if !term.is_empty() && found.is_none() {
            self.big_waiting_at(ui, &q, pos2(full.center().x, top + 120.0));
        }
        let sel = (row == 2 && self.big.rail.is_none()).then_some(col);
        if let Some((k, clicked)) = self.grid_big(ui, key, top - scroll, items.len(), Shape::Poster, sel, |_, k| items.get(k).cloned()) {
            self.big.select(key, &rows, 2, k);
            if clicked {
                self.big_open(&items[k], false);
            }
        }
        if let Some(i) = chosen {
            self.card_acts(&i, &rest, false);
        }
        left
    }

    fn big_waiting_at(&self, ui: &Ui, q: &Query, c: egui::Pos2) {
        match self.store.error(q) {
            Some(e) => _ = text(ui.painter(), c, Align2::CENTER_CENTER, &e.to_string(), 26.0, Weight::Medium, TEXT, 1400.0),
            None => spinner(ui.painter(), c, 22.0),
        }
    }

    // ----- Settings -----

    fn big_settings(&mut self, ui: &mut Ui, key: &str, acts: Vec<Act>) -> bool {
        let ctx = ui.ctx().clone();
        let quality = match self.config.quality {
            Quality::Automatic => "Automatic",
            Quality::Original => "Always the original file",
            Quality::Server => "Always the server's version",
        };
        let zoom = format!("{:.0} %", self.config.zoom * 100.0);
        let who = format!("{} on {}", self.config.user_name, self.config.server_name);
        let lines: [(&str, &str, &str); 7] = [
            ("Quality", "Automatic plays the original, untouched, unless it can't play here", quality),
            ("Skip intros by themselves", "Where the server knows them. Otherwise a button shows", if self.config.skip_intros { "On" } else { "Off" }),
            ("Size of everything", "Larger for a TV further away", &zoom),
            ("Look for new titles", "Asks the server for everything again", ""),
            ("Desktop view", "For the mouse and keyboard. Press Menu on the controller to come back", ""),
            ("Sign out", &who, ""),
            ("Close Rollback", "", ""),
        ];
        let rows = [Row::block("all", lines.len(), 1)];
        let (at, rest, left) = self.walk(key, &rows, acts);
        let at = at.map(|a| a.1).unwrap_or(0);
        let p = ui.painter().clone();
        text(&p, pos2(X, 80.0), Align2::LEFT_CENTER, "Settings", 42.0, Weight::Medium, TEXT, 700.0);
        let mut pressed = rest.contains(&Act::Ok).then_some(at);
        for (n, (name, sub, value)) in lines.iter().enumerate() {
            let r = Rect::from_min_size(pos2(X, 148.0 + n as f32 * 108.0), vec2(1200.0, 96.0));
            let on = n == at && self.big.rail.is_none();
            p.rect_filled(r, 14.0, if on { AMBER } else { white(0.06) });
            let (color, dim) = if on { (super::INK, super::INK) } else { (TEXT, white(0.6)) };
            let y = r.center().y;
            text(&p, pos2(r.left() + 32.0, if sub.is_empty() { y } else { y - 16.0 }), Align2::LEFT_CENTER, name, 25.0, Weight::Medium, color, 760.0);
            text(&p, pos2(r.left() + 32.0, y + 18.0), Align2::LEFT_CENTER, sub, 20.0, Weight::Regular, dim, 780.0);
            text(&p, pos2(r.right() - 32.0, y), Align2::RIGHT_CENTER, value, 23.0, Weight::Medium, color, 380.0);
            let (over, clicked) = self.big.touch(ui, r, (key, n));
            if over {
                self.big.select(key, &rows, 0, n);
            }
            if clicked {
                pressed = Some(n);
            }
        }
        match pressed {
            Some(0) => {
                let mut s = Sheet::new("Quality");
                let all =
                    [(Quality::Automatic, "Automatic"), (Quality::Original, "Always the original file"), (Quality::Server, "Always the server's version")];
                for (q, l) in all {
                    s.add(l, q == self.config.quality, move |app| {
                        app.config.quality = q;
                        app.config.save();
                    });
                }
                self.big.sheet = Some(s);
            }
            Some(1) => {
                self.config.skip_intros = !self.config.skip_intros;
                self.config.save();
            }
            Some(2) => {
                let mut s = Sheet::new("Size of everything");
                for z in [80, 90, 100, 110, 125, 150] {
                    s.add(format!("{z} %"), (self.config.zoom * 100.0).round() as i32 == z, move |app| {
                        app.config.zoom = z as f32 / 100.0;
                        app.config.save();
                    });
                }
                self.big.sheet = Some(s);
            }
            Some(3) => {
                self.store.refresh();
                self.say("Asking the server…");
            }
            Some(4) => self.set_big(&ctx, false),
            Some(5) => {
                let mut s = Sheet::new("Sign out?");
                s.add("Stay signed in", false, |_| {});
                s.add("Sign out", false, |app| app.sign_out());
                self.big.sheet = Some(s);
            }
            Some(6) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
        left
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Press {
    Play,
    Restart,
    Shuffle,
    Watched,
    Favourite,
    Show,
    Rate,
    More,
}

/// The buttons on a title's page.
fn buttons_of(i: &Item, episodes: &[Item]) -> Vec<(Icon, String, Press)> {
    let mut all = vec![];
    if i.position > 0.0 {
        all.push((Icon::Play, format!("Resume · {} left", duration(i.runtime - i.position)), Press::Play));
        all.push((Icon::Previous, "From the start".into(), Press::Restart));
    } else {
        // A show goes on where it was left: say where that is, when it's on this page.
        let next = episodes.get(episode_to_select(episodes)).filter(|e| i.kind == Kind::Series && !e.played && (e.position > 0.0 || e.index > Some(1)));
        let label = next.map(|e| format!("Play {}", e.subtitle())).unwrap_or("Play".into());
        all.push((Icon::Play, label, Press::Play));
    }
    if matches!(i.kind, Kind::Series | Kind::Album | Kind::BoxSet | Kind::Artist) {
        all.push((Icon::Shuffle, "Shuffle".into(), Press::Shuffle));
    }
    if matches!(i.kind, Kind::Movie | Kind::Series | Kind::Episode) {
        all.push((Icon::Check, if i.played { "Watched".into() } else { "Mark as watched".into() }, Press::Watched));
    }
    if i.kind == Kind::Episode && !i.series_id.is_empty() {
        all.push((Icon::Tv, "Show".into(), Press::Show));
    }
    all.push((if i.favorite { Icon::HeartFull } else { Icon::Heart }, String::new(), Press::Favourite));
    if matches!(i.kind, Kind::Movie | Kind::Series | Kind::Episode) {
        all.push((Icon::Star, String::new(), Press::Rate));
    }
    all.push((Icon::More, String::new(), Press::More));
    all
}

/// The small dark labels: how long, for whom, how sharp.
fn chips_of(i: &Item) -> Vec<String> {
    let mut all = vec![i.years()];
    if i.runtime > 0.0 && i.kind != Kind::Series {
        all.push(duration(i.runtime));
    }
    all.push(i.official.clone());
    if i.is_playable() && i.kind != Kind::Audio {
        all.push(i.video_line());
    }
    if let Some(r) = i.community_rating {
        all.push(format!("{r:.1} / 10"));
    }
    all.retain(|c| !c.is_empty());
    all.truncate(4);
    all
}

fn facts_of(i: &Item) -> Vec<(String, String)> {
    let mut all = vec![("Genre", i.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", "))];
    if i.kind == Kind::Album {
        all.insert(0, ("Artist", i.artist.clone()));
    }
    all.push(("Director", i.people_of(&["Director"])));
    all.push(("Studio", i.studios.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    if i.is_playable() {
        all.push(("Audio", i.audio_line()));
        all.push(("Subtitles", i.subtitle_line()));
    }
    all.into_iter().filter(|f| !f.1.is_empty()).map(|f| (f.0.to_owned(), f.1)).collect()
}

/// "3. The One Where…", with what's below it.
fn episode_card(e: &Item) -> Item {
    let number = e.index.map(|n| format!("{n}. ")).unwrap_or_default();
    Item { name: format!("{number}{}", e.name), series_name: String::new(), ..e.clone() }
}

fn lines_item(lines: &[Shown], row: usize, n: usize) -> Item {
    lines.iter().find(|l| l.0 == row).and_then(|l| l.3.get(n)).cloned().unwrap_or_default()
}

/// How a grid sits on a page this wide: (cards in a line, how large, from one to the next).
fn grid_of(width: f32, shape: Shape) -> (usize, egui::Vec2, egui::Vec2) {
    let (size, gap) = (shape.size(), shape.gap());
    let room = width - X - 56.0;
    let n = ((room + gap) / (size.x + gap)).floor().max(1.0);
    // Spread out over the whole width.
    let step = if n > 1.0 { (room - size.x) / (n - 1.0) } else { size.x + gap };
    (n as usize, size, vec2(step, size.y + shape.text() + 14.0))
}

fn bar(p: &egui::Painter, r: Rect, part: f32) {
    p.rect_filled(r, 3.0, white(0.3));
    p.rect_filled(r.with_max_x(r.left() + r.width() * part.max(0.02)), 3.0, AMBER);
}

/// Dark towards the bottom, so text over a picture always reads. (Its corners stay round.)
fn fade(p: &egui::Painter, r: Rect, height: f32, radius: u8) {
    let round = radius as f32;
    let mut m = egui::Mesh::default();
    let (a, b) = (r.with_min_y(r.bottom() - height), Color32::from_black_alpha(205));
    let a = a.with_max_y(r.bottom() - round);
    for (at, c) in [(a.left_top(), Color32::TRANSPARENT), (a.right_top(), Color32::TRANSPARENT), (a.right_bottom(), b), (a.left_bottom(), b)] {
        m.colored_vertex(at, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Paint::mesh(m));
    let corners = egui::CornerRadius { nw: 0, ne: 0, sw: radius, se: radius };
    p.rect_filled(r.with_min_y(r.bottom() - round), corners, b);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(id: &str, series: &str) -> Item {
        Item { id: id.into(), series_id: series.into(), kind: Kind::Episode, ..Default::default() }
    }

    #[test]
    fn home_starts_with_what_was_left() {
        let part = [episode("1", "a"), Item { id: "film".into(), kind: Kind::Movie, ..Default::default() }];
        let next = [episode("2", "a"), episode("9", "b")];
        let (hero, below) = first_lines(&part, &next);
        assert_eq!(hero.len(), 2);
        assert_eq!(below.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["9"], "a's next one waits until this one is done");
        let (hero, below) = first_lines(&[], &next);
        assert_eq!((hero.len(), below.len()), (2, 0), "nothing twice");
    }

    #[test]
    fn a_show_opens_where_it_was_left() {
        let s = |n: i64, unplayed: i64| Item { index: Some(n), unplayed, played: unplayed == 0, ..Default::default() };
        assert_eq!(season_to_open(&[s(0, 4), s(1, 0), s(2, 3), s(3, 9)]), 2);
        assert_eq!(season_to_open(&[s(0, 4), s(1, 0)]), 1, "all seen: the first, never the specials");
        assert_eq!(season_to_open(&[s(0, 4)]), 0);
        assert_eq!(season_to_open(&[]), 0);
        let e = |played, position| Item { played, position, ..Default::default() };
        assert_eq!(episode_to_select(&[e(true, 0.0), e(false, 0.0), e(false, 60.0)]), 2);
        assert_eq!(episode_to_select(&[e(true, 0.0), e(false, 0.0)]), 1);
        assert_eq!(episode_to_select(&[e(true, 0.0)]), 0);
    }

    #[test]
    fn a_title_has_the_buttons_that_make_sense() {
        let what = |i: &Item| buttons_of(i, &[]).into_iter().map(|b| b.2).collect::<Vec<_>>();
        let film = Item { kind: Kind::Movie, runtime: 100.0, ..Default::default() };
        assert!(!what(&film).contains(&Press::Restart) && !what(&film).contains(&Press::Shuffle));
        assert!(what(&Item { position: 50.0, ..film }).contains(&Press::Restart));
        let album = what(&Item { kind: Kind::Album, ..Default::default() });
        assert!(album.contains(&Press::Shuffle) && !album.contains(&Press::Watched));
    }

    #[test]
    fn eight_posters_fill_a_tv() {
        let (n, size, step) = grid_of(1920.0, Shape::Poster);
        assert_eq!(n, 8);
        assert!((X + 7.0 * step.x + size.x - (1920.0 - 56.0)).abs() < 1.0);
    }
}
