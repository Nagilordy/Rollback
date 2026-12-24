//! The player on a TV: the same playing as in the desktop view, with controls to walk over.
//! (Part of player.rs, so it can see all of it.)

use super::*;
use crate::app::big::{INK, Sheet, input::Act, pill, pill_width};
use egui::{Stroke, StrokeKind};

/// How far one press goes along the timeline: held down, it goes in larger steps.
pub fn seek_step(times: u32) -> f64 {
    match times {
        0..=7 => 10.0,
        8..=19 => 30.0,
        _ => 60.0,
    }
}

/// The time of day.
pub fn now_text() -> Option<String> {
    local_time_in(0.0)
}

/// How long the controls stay after the last press.
const STAY: f64 = 4.5;
/// The timeline follows at once; the film only once you stop there.
const SETTLE: f64 = 0.55;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    Subtitles,
    Audio,
    Queue,
    Previous,
    Back,
    Play,
    Forward,
    Next,
    Quality,
}

/// The buttons under the timeline, from the left.
fn buttons(video: bool, subtitles: bool, before: bool, after: bool) -> Vec<Button> {
    use Button::*;
    let mut all = vec![];
    if video && subtitles {
        all.push(Subtitles);
    }
    if video {
        all.push(Audio);
    }
    if before || after {
        all.push(Queue);
    }
    if before {
        all.push(Previous);
    }
    all.extend([Back, Play, Forward]);
    if after {
        all.push(Next);
    }
    if video {
        all.push(Quality);
    }
    all
}

/// What's offered over the picture right now.
#[derive(Clone, Debug, PartialEq)]
enum Offer {
    Skip(String, f64),
    Next,
}

impl App {
    /// Whether the player fills the screen: always for films, for music until it's put away.
    pub fn big_player_covers(&mut self) -> bool {
        if !self.player.active() {
            self.big.music_away = false;
        }
        self.player.covers_window() || (self.player.active() && !self.big.music_away)
    }

    fn offer(&self) -> Option<Offer> {
        let p = &self.player;
        if !matches!(p.stage, Stage::Playing) || !p.covers_window() {
            return None;
        }
        let part =
            |s: &&(String, f64, f64)| matches!(s.0.as_str(), "Intro" | "Recap" | "Commercial" | "Preview") && p.position >= s.1 && p.position < s.2 - 1.0;
        if let Some((name, _, to)) = p.source.segments.iter().find(part) {
            let name = if name == "Commercial" { "ads".into() } else { name.to_lowercase() };
            return Some(Offer::Skip(format!("Skip {name}"), *to));
        }
        let credits = p.source.segments.iter().find(|s| s.0 == "Outro").map(|s| s.1);
        (!p.next_dismissed && p.next().is_some() && rules::up_next_due(p.position, p.length, credits)).then_some(Offer::Next)
    }

    /// Draws the player and does what was pressed. True while its controls are hidden.
    pub fn big_player(&mut self, ui: &mut Ui, acts: &[Act]) -> bool {
        let full = ui.max_rect();
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        let Some(item) = self.player.now().cloned() else { return false };
        let video = item.kind != Kind::Audio;
        if video {
            self.draw_video(ui, &item);
        } else {
            self.album_picture(ui, &item);
        }
        let open = self.big.sheet.is_some();
        let must = !video || self.player.paused || open || matches!(self.player.stage, Stage::Opening) || self.big.osd.scrub.is_some();
        let mut visible = must || now - self.big.osd.shown < STAY;
        let offer = self.offer();
        let list = buttons(video, self.player.source.streams.iter().any(|s| s.kind == "Subtitle"), self.player.at > 0, self.player.next().is_some());
        let play = list.iter().position(|b| *b == Button::Play).unwrap_or(0);
        if !visible {
            // They always come back with Play selected.
            (self.big.osd.at, self.big.osd.timeline) = (play, false);
        }
        self.big.osd.at = self.big.osd.at.min(list.len() - 1);

        let mut pressed = None;
        for a in acts {
            let before = self.big.osd.shown;
            self.big.osd.shown = now;
            match a {
                Act::Pause => self.pause(!self.player.paused),
                Act::SkipBack => self.seek_to(self.player.position - 10.0),
                Act::SkipForward => self.seek_to(self.player.position + 10.0),
                Act::Previous if self.player.at > 0 => return self.jumped(self.player.at - 1),
                Act::Next if self.player.next().is_some() => return self.jumped(self.player.at + 1),
                Act::Menu => (self.big.osd.at, self.big.osd.timeline) = (0, false),
                Act::Back | Act::Erase => {
                    if self.big.osd.scrub.take().is_some() {
                        continue;
                    }
                    if !video {
                        self.big.music_away = true;
                        return false;
                    }
                    if !visible && offer == Some(Offer::Next) {
                        self.player.next_dismissed = true;
                        self.big.osd.shown = before;
                    } else if visible && !must {
                        self.big.osd.shown = -100.0;
                        visible = false;
                    } else {
                        self.stop_playing();
                        return false;
                    }
                }
                Act::Ok if !visible && offer.is_some() => match offer.clone().unwrap() {
                    Offer::Skip(_, to) => {
                        self.seek_to(to);
                        self.big.osd.shown = before;
                    }
                    Offer::Next => return self.jumped(self.player.at + 1),
                },
                Act::Ok if !visible => self.pause(true),
                Act::Ok if self.big.osd.scrub.is_some() => self.settle(),
                Act::Ok if self.big.osd.timeline => self.pause(!self.player.paused),
                Act::Ok => pressed = Some(list[self.big.osd.at]),
                Act::Left | Act::Right if !visible || self.big.osd.timeline => {
                    let by = if *a == Act::Left { -1.0 } else { 1.0 };
                    let (from, times) = self.big.osd.scrub.map(|s| (s.0, s.2 + 1)).unwrap_or((self.player.position, 0));
                    let to = (from + by * seek_step(times)).clamp(0.0, (self.player.length - 1.0).max(0.0));
                    self.big.osd.scrub = Some((to, now, times));
                    self.big.osd.timeline = true;
                }
                Act::Left => self.big.osd.at = self.big.osd.at.saturating_sub(1),
                Act::Right => self.big.osd.at = (self.big.osd.at + 1).min(list.len() - 1),
                Act::Up if visible => self.big.osd.timeline = true,
                Act::Down if visible => self.big.osd.timeline = false,
                _ => {}
            }
        }
        if let Some((_, at, _)) = self.big.osd.scrub {
            if now - at > SETTLE {
                self.settle();
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }

        // The mouse: moving it shows the controls, a click on the picture pauses.
        if ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            self.big.osd.shown = now;
        }
        let screen = self.big.touch(ui, full, "screen").1;

        let a = ctx.animate_bool_with_time(egui::Id::unique("big-controls"), visible, 0.18);
        if visible != self.player.raised {
            self.player.raised = visible;
            self.player.mpv(|m| m.set("sub-pos", if visible { "76" } else { "100" }));
        }
        let mut on_controls = false;
        if a > 0.0 {
            ui.set_opacity(a);
            let (hit, b) = self.big_controls(ui, &item, &list, video);
            on_controls = hit;
            pressed = b.or(pressed);
            ui.set_opacity(1.0);
        }
        if visible && !must {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if let Some(o) = offer {
            on_controls |= self.draw_offer(ui, &o, a);
        }
        if screen && !on_controls && !open {
            self.pause(!self.player.paused);
        }
        if let Some(b) = pressed {
            self.big_press(b, &item);
        }
        !visible
    }

    fn jumped(&mut self, to: usize) -> bool {
        self.big.osd.scrub = None;
        self.big.osd.shown = -100.0;
        self.jump(to);
        false
    }

    fn settle(&mut self) {
        if let Some((to, ..)) = self.big.osd.scrub.take() {
            self.seek_to(to);
        }
    }

    fn big_press(&mut self, b: Button, item: &Item) {
        match b {
            Button::Play => self.pause(!self.player.paused),
            Button::Back => self.seek_to(self.player.position - 10.0),
            Button::Forward => self.seek_to(self.player.position + 10.0),
            Button::Previous => _ = self.jumped(self.player.at.saturating_sub(1)),
            Button::Next => _ = self.jumped(self.player.at + 1),
            Button::Subtitles => self.subtitle_sheet(),
            Button::Audio => self.audio_sheet(),
            Button::Queue => self.queue_sheet(),
            Button::Quality => self.quality_sheet(item),
        }
    }

    /// (whether the mouse is on one of the controls, the button it pressed)
    fn big_controls(&mut self, ui: &mut Ui, item: &Item, list: &[Button], video: bool) -> (bool, Option<Button>) {
        let full = ui.max_rect();
        if video {
            shade(ui, Rect::from_min_size(full.min, vec2(full.width(), 260.0)), true);
            shade(ui, full.with_min_y(full.bottom() - 420.0), false);
        }
        let p = ui.painter().clone();
        let (l, r) = (full.left() + 72.0, full.right() - 72.0);
        let (title, sub) = match (item.kind, item.series_name.is_empty()) {
            (Kind::Audio, _) => (String::new(), String::new()),
            (_, true) => (item.name.clone(), item.years()),
            _ => (item.series_name.clone(), format!("{}  ·  {}", item.subtitle(), item.name)),
        };
        text(&p, pos2(l, 76.0), Align2::LEFT_CENTER, &title, 42.0, Weight::Medium, TEXT, full.width() - 460.0);
        text(&p, pos2(l, 126.0), Align2::LEFT_CENTER, &sub, 25.0, Weight::Regular, white(0.78), full.width() - 460.0);
        if let Some(t) = now_text() {
            text(&p, pos2(r, 72.0), Align2::RIGHT_CENTER, &t, 28.0, Weight::Medium, TEXT, 200.0);
        }

        // The timeline
        let y = full.bottom() - 178.0;
        let len = self.player.length.max(1.0);
        let at = self.big.osd.scrub.map(|s| s.0).unwrap_or(self.player.position);
        let on = self.big.osd.timeline;
        let t = ui.ctx().animate_bool_with_time(egui::Id::unique("big-timeline"), on, 0.12);
        let line = Rect::from_min_max(pos2(l, y - 4.0 - 2.0 * t), pos2(r, y + 4.0 + 2.0 * t));
        let x = |s: f64| l + (r - l) * (s / len).clamp(0.0, 1.0) as f32;
        p.rect_filled(line, 6.0, white(0.26));
        let loaded = self.player.mpv(|m| m.num("demuxer-cache-time")).unwrap_or(0.0);
        p.rect_filled(line.with_max_x(x(loaded.max(self.player.position))), 6.0, white(0.22));
        p.rect_filled(line.with_max_x(x(at)), 6.0, AMBER);
        p.circle_filled(pos2(x(at), y), 9.0 + 6.0 * t, if on { TEXT } else { AMBER });
        text(&p, pos2(l, y - 62.0), Align2::LEFT_CENTER, &clock(at), 25.0, Weight::Medium, TEXT, 200.0);
        text(&p, pos2(r, y - 62.0), Align2::RIGHT_CENTER, &clock(len), 25.0, Weight::Medium, TEXT, 200.0);
        if let Some(e) = local_time_in((len - at) / self.player.speed) {
            text(&p, pos2(r, y - 32.0), Align2::RIGHT_CENTER, &format!("Ends at {e}"), 20.0, Weight::Regular, white(0.65), 240.0);
        }
        if self.big.osd.scrub.is_some() {
            let c = pos2(x(at).clamp(l + 70.0, r - 70.0), y - 52.0);
            p.rect_filled(Rect::from_center_size(c, vec2(140.0, 52.0)), 12.0, TEXT);
            text(&p, c, Align2::CENTER_CENTER, &clock(at), 26.0, Weight::Medium, INK, 140.0);
        }
        let strip = Rect::from_min_max(pos2(l, y - 26.0), pos2(r, y + 26.0));
        let (over, clicked) = self.big.touch(ui, strip, "strip");
        let mouse = ui.input(|i| i.pointer.hover_pos()).filter(|m| strip.contains(*m));
        let mut hit = mouse.is_some();
        self.big.osd.timeline |= over;
        if let (true, Some(m)) = (clicked, mouse) {
            self.seek_to(((m.x - l) / (r - l)) as f64 * len);
        }

        // The buttons: choices on the left, playing in the middle, the quality on the right.
        let y = full.bottom() - 92.0;
        let c = full.center().x;
        let quality = if self.player.source.server_version {
            "Server's version".to_owned()
        } else {
            let known = Item { streams: self.player.source.streams.clone(), ..item.clone() };
            Some(known.video_line()).filter(|s| !s.is_empty()).unwrap_or("Quality".into())
        };
        let (mut left, mut pressed) = (l, None);
        for (n, b) in list.iter().enumerate() {
            let on = !self.big.osd.timeline && self.big.osd.at == n;
            let mut chip = |ui: &Ui, i: Option<Icon>, label: &str, right: bool| {
                let w = pill_width(ui.painter(), i, label);
                let r = Rect::from_min_size(pos2(if right { r - w } else { left }, y - 32.0), vec2(w, 64.0));
                if !right {
                    left += w + 14.0;
                }
                pill(ui, r, i, label, on, ("osd", *b as u8));
                r
            };
            let round = |ui: &Ui, dx: f32, size: f32, i: Icon, solid: bool| {
                let r = Rect::from_center_size(pos2(c + dx, y), egui::Vec2::splat(size));
                let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("round", *b as u8)), on, 0.1);
                let fill = if solid { TEXT } else { white(0.0) };
                ui.painter().circle_filled(r.center(), size / 2.0 + 3.0 * t, lerp(fill, AMBER, t));
                let color = if solid { INK } else { lerp(TEXT, INK, t) };
                icon(ui.painter(), r.center() + vec2(if i == Icon::Play { 2.0 } else { 0.0 }, 0.0), size * 0.43, i, color);
                r
            };
            let r = match b {
                Button::Subtitles => chip(ui, Some(Icon::Subtitles), "Subtitles", false),
                Button::Audio => chip(ui, Some(Icon::Sound), "Audio", false),
                Button::Queue => chip(ui, Some(Icon::List), if video { "" } else { "Queue" }, false),
                Button::Quality => chip(ui, None, &quality, true),
                Button::Previous => round(ui, -200.0, 70.0, Icon::Previous, false),
                Button::Back => round(ui, -108.0, 74.0, Icon::Back10, false),
                Button::Play => round(ui, 0.0, 92.0, if self.player.paused { Icon::Play } else { Icon::Pause }, true),
                Button::Forward => round(ui, 108.0, 74.0, Icon::Forward10, false),
                Button::Next => round(ui, 200.0, 70.0, Icon::Next, false),
            };
            let (over, clicked) = self.big.touch(ui, r, ("osd", n));
            hit |= ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| r.contains(m));
            if over {
                (self.big.osd.at, self.big.osd.timeline) = (n, false);
            }
            if clicked {
                pressed = Some(*b);
            }
        }
        (hit, pressed)
    }

    /// Skip intro, or what comes next. True when the mouse is on it.
    fn draw_offer(&mut self, ui: &mut Ui, o: &Offer, controls: f32) -> bool {
        use crate::app::big::glyph;
        let full = ui.max_rect();
        let bottom = full.bottom() - 72.0 - 210.0 * controls;
        let shapes = self.big.shapes();
        let ready = controls < 0.5; // then OK is for this
        match o {
            Offer::Skip(label, to) => {
                let w = text_width(ui.painter(), label, 26.0, Weight::Medium) + 126.0;
                let r = Rect::from_min_size(pos2(full.right() - 72.0 - w, bottom - 76.0), vec2(w, 76.0));
                ui.painter().rect_filled(r, 14.0, Color32::from_rgba_unmultiplied(0x24, 0x26, 0x28, 240));
                ui.painter().rect_stroke(r, 14.0, Stroke::new(if ready { 4.0 } else { 1.5 }, if ready { AMBER } else { white(0.3) }), StrokeKind::Inside);
                // (With the controls up, OK is for the button selected there.)
                glyph(ui.painter(), pos2(r.left() + 44.0, r.center().y), Act::Ok, shapes, if ready { 1.0 } else { 0.35 });
                text(ui.painter(), pos2(r.left() + 78.0, r.center().y), Align2::LEFT_CENTER, label, 26.0, Weight::Medium, TEXT, w);
                if self.big.touch(ui, r, "skip").1 {
                    self.seek_to(*to);
                }
                ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| r.contains(m))
            }
            Offer::Next => {
                let Some(n) = self.player.next().cloned() else { return false };
                let r = Rect::from_min_size(pos2(full.right() - 72.0 - 740.0, bottom - 226.0), vec2(740.0, 226.0));
                ui.painter().rect_filled(r, 20.0, Color32::from_rgba_unmultiplied(0x24, 0x26, 0x28, 245));
                ui.painter().rect_stroke(r, 20.0, Stroke::new(if ready { 4.0 } else { 1.5 }, if ready { AMBER } else { white(0.2) }), StrokeKind::Inside);
                let still = Rect::from_min_size(r.min + vec2(24.0, 24.0), vec2(316.0, 178.0));
                picture(ui.painter(), &mut self.images, still, Pic::still(&n).as_ref(), 10.0, 0.5);
                let x = still.right() + 28.0;
                let left = ((self.player.length - self.player.position) / self.player.speed).max(0.0) as i64;
                let when = if left < 60 { format!("Up next in {left} s") } else { "Up next".to_owned() };
                text(ui.painter(), pos2(x, r.top() + 48.0), Align2::LEFT_CENTER, &when, 21.0, Weight::Regular, white(0.7), 330.0);
                let name = if n.series_name.is_empty() { n.name.clone() } else { format!("{}  ·  {}", n.subtitle(), n.name) };
                let g = layout(ui.painter(), &name, 25.0, Weight::Medium, TEXT, r.right() - x - 24.0, 2, 33.0);
                ui.painter().galley(pos2(x, r.top() + 68.0), g, TEXT);
                let y = r.bottom() - 46.0;
                if ready {
                    glyph(ui.painter(), pos2(x + 17.0, y), Act::Ok, shapes, 1.0);
                    let e = text(ui.painter(), pos2(x + 46.0, y), Align2::LEFT_CENTER, "Play now", 21.0, Weight::Medium, TEXT, 200.0).right() + 46.0;
                    glyph(ui.painter(), pos2(e, y), Act::Back, shapes, 1.0);
                    text(ui.painter(), pos2(e + 29.0, y), Align2::LEFT_CENTER, "Hide", 21.0, Weight::Medium, TEXT, 100.0);
                }
                if self.big.touch(ui, r, "next-card").1 {
                    self.jumped(self.player.at + 1);
                }
                ui.input(|i| i.pointer.hover_pos()).is_some_and(|m| r.contains(m))
            }
        }
    }

    /// Music fills the screen with its cover, in the cover's own colours.
    fn album_picture(&mut self, ui: &mut Ui, i: &Item) {
        let full = ui.max_rect();
        let pic = Pic::poster(i);
        if let Some(s) = pic.as_ref().and_then(|p| self.images.blurred(ui.ctx(), p)) {
            ui.painter().image(s.tex, full, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), white(s.alpha));
        }
        let r = Rect::from_center_size(pos2(full.center().x, full.center().y - 150.0), egui::Vec2::splat(520.0));
        picture(ui.painter(), &mut self.images, r, pic.as_ref(), 16.0, 0.5);
        text(ui.painter(), pos2(full.center().x, r.bottom() + 58.0), Align2::CENTER_CENTER, &i.name, 38.0, Weight::Medium, TEXT, 1300.0);
        let who = [i.artist.as_str(), i.album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
        text(ui.painter(), pos2(full.center().x, r.bottom() + 106.0), Align2::CENTER_CENTER, &who, 25.0, Weight::Regular, white(0.75), 1300.0);
    }

    // ----- Choices -----

    fn subtitle_sheet(&mut self) {
        let mut s = Sheet::new("Subtitles");
        s.add("Off", self.player.subtitle.is_none(), |app| app.set_subtitle(None));
        for t in self.player.source.streams.iter().filter(|s| s.kind == "Subtitle") {
            let mut label = format!("{} ({})", language_name(&t.language), codec_name(&t.codec));
            if !t.title.is_empty() && t.title != language_name(&t.language) {
                label = format!("{label}  ·  {}", t.title);
            }
            let index = t.index;
            s.add(label, self.player.subtitle == Some(index), move |app| app.set_subtitle(Some(index)));
        }
        for (label, name, by) in
            [("Larger", "sub-scale", 0.1), ("Smaller", "sub-scale", -0.1), ("Earlier, by 0.1 s", "sub-delay", -0.1), ("Later, by 0.1 s", "sub-delay", 0.1)]
        {
            s.add_staying(label, move |app| _ = app.player.mpv(|m| m.command(&["add", name, &by.to_string()])));
        }
        self.big.sheet = Some(s);
    }

    fn audio_sheet(&mut self) {
        let mut s = Sheet::new("Audio");
        for t in self.player.source.streams.iter().filter(|s| s.kind == "Audio") {
            let label = if t.title.is_empty() { audio_name(t) } else { format!("{}  ·  {}", audio_name(t), t.title) };
            let index = t.index;
            s.add(label, self.player.audio == Some(index), move |app| app.set_audio(index));
        }
        self.big.sheet = Some(s);
    }

    fn quality_sheet(&mut self, _: &Item) {
        let mut s = Sheet::new("Quality and speed");
        let server = self.player.source.server_version;
        for v in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
            s.add(if v == 1.0 { "Normal speed".to_owned() } else { format!("{v}×") }, self.player.speed == v, move |app| {
                app.player.speed = v;
                app.player.mpv(|m| m.set("speed", &v.to_string()));
            });
        }
        let speeds = s.items.split_off(0);
        for (label, want) in [("Original file", false), ("Server's version (converted)", true)] {
            s.add(label, server == want, move |app| {
                if app.player.source.server_version != want {
                    app.player.start_at = app.player.position;
                    app.open(Some(want), app.player.audio, app.player.subtitle);
                }
            });
        }
        s.items.extend(speeds);
        self.big.sheet = Some(s);
    }

    fn queue_sheet(&mut self) {
        let mut s = Sheet::new("Up next");
        let from = self.player.at;
        for (n, i) in self.player.queue.iter().enumerate().skip(from).take(100) {
            let label = if i.series_name.is_empty() { i.name.clone() } else { format!("{}  ·  {}", i.subtitle(), i.name) };
            s.add(label, n == from, move |app| {
                if n != from {
                    app.jumped(n);
                }
            });
        }
        self.big.sheet = Some(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_the_timeline_goes_faster() {
        assert_eq!(seek_step(0), 10.0);
        assert!(seek_step(10) > seek_step(5) && seek_step(40) > seek_step(10));
    }

    #[test]
    fn only_buttons_that_do_something_show() {
        use Button::*;
        assert_eq!(buttons(true, false, false, false), [Audio, Back, Play, Forward, Quality]);
        assert_eq!(buttons(false, false, true, true), [Queue, Previous, Back, Play, Forward, Next]);
        assert!(buttons(true, true, false, true).contains(&Next));
    }
}
