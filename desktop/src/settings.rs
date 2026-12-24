//! Settings: this PC's, yours on Jellyfin, and for administrators the few things worth having at
//! hand. Everything else is a click away in Jellyfin's own dashboard: a copy of that here would be
//! wrong with the next Jellyfin version.

use crate::{
    api::{Query, VERSION},
    app::App,
    model::{Json, LANGUAGES},
    rules::Quality,
    ui::*,
};
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::Value;

const WIDTH: f32 = 760.0;

struct Rows<'a> {
    ui: &'a mut Ui,
    x: f32,
    y: f32,
}

impl Rows<'_> {
    fn title(&mut self, s: &str, sub: &str) {
        self.y += 28.0;
        text(self.ui.painter(), pos2(self.x, self.y), Align2::LEFT_CENTER, s, 20.0, Weight::Medium, TEXT, WIDTH);
        if !sub.is_empty() {
            self.y += 24.0;
            text(self.ui.painter(), pos2(self.x, self.y), Align2::LEFT_CENTER, sub, 14.0, Weight::Regular, DIM, WIDTH);
        }
        self.y += 24.0;
    }
    /// A line with a name (and an explanation); returns where its control goes, at the right.
    fn row(&mut self, name: &str, sub: &str) -> egui::Pos2 {
        let r = Rect::from_min_size(pos2(self.x, self.y), vec2(WIDTH, 60.0));
        let p = self.ui.painter();
        p.rect_filled(r, RADIUS, white(0.05));
        let y = r.center().y;
        text(p, pos2(self.x + 20.0, if sub.is_empty() { y } else { y - 10.0 }), Align2::LEFT_CENTER, name, 15.0, Weight::Medium, TEXT, WIDTH - 280.0);
        text(p, pos2(self.x + 20.0, y + 11.0), Align2::LEFT_CENTER, sub, 13.0, Weight::Regular, DIM, WIDTH - 280.0);
        self.y += 66.0;
        pos2(r.right() - 20.0, y)
    }
    fn toggle(&mut self, name: &str, sub: &str, on: bool) -> bool {
        let at = self.row(name, sub);
        toggle(self.ui, at, on, name).clicked()
    }
    /// A choice from a list; returns the new one.
    fn choice<T: PartialEq + Clone>(&mut self, name: &str, sub: &str, list: &[(T, String)], now: &T) -> Option<T> {
        let at = self.row(name, sub);
        let label = list.iter().find(|l| l.0 == *now).map(|l| l.1.as_str()).unwrap_or("Other");
        let w = text_width(self.ui.painter(), label, 14.0, Weight::Medium) + 48.0;
        let mut out = None;
        self.ui.push_id(name, |ui| {
            let b = dropdown(ui, pos2(at.x - w, at.y - 16.0), label);
            menu(&b, 260.0, |ui| {
                for (v, l) in list {
                    if menu_row(ui, l, v == now) {
                        out = Some(v.clone());
                    }
                }
            });
        });
        out
    }
    fn action(&mut self, name: &str, sub: &str, label: &str) -> bool {
        let at = self.row(name, sub);
        self.ui.push_id(name, |ui| button(ui, Rect::from_min_size(pos2(at.x - 130.0, at.y - 16.0), vec2(130.0, 32.0)), label, false).clicked()).inner
    }
}

impl App {
    pub fn settings(&mut self, ui: &mut Ui) {
        let me = self.store.get(&Query::Me);
        let area = Rect::from_min_max(pos2(crate::app::LEFT - 10.0, 72.0), pos2(ui.max_rect().right(), ui.max_rect().bottom() - self.bottom));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("settings"));
        inner.set_clip_rect(area);
        egui::ScrollArea::vertical().id_salt("settings").auto_shrink(false).show(&mut inner, |ui| {
            let top = ui.cursor().top();
            let mut r = Rows { ui, x: crate::app::LEFT, y: top };
            self.this_pc(&mut r);
            if let Some(m) = &me {
                self.on_jellyfin(&mut r, m.raw.get("Configuration").unwrap_or(&Value::Null));
            }
            if self.admin {
                self.server_tasks(&mut r);
            }
            self.about(&mut r);
            let end = r.y;
            ui.allocate_space(vec2(1.0, end - top + 40.0));
        });
    }

    fn this_pc(&mut self, r: &mut Rows) {
        r.title("This PC", "");
        let list = [
            (Quality::Automatic, "Automatic".to_owned()),
            (Quality::Original, "Always the original file".into()),
            (Quality::Server, "Always the server's version".into()),
        ];
        if let Some(q) = r.choice("Quality", "Automatic plays the original, untouched, unless it can't play here", &list, &self.config.quality) {
            self.config.quality = q;
            self.config.save();
        }
        if r.toggle("Skip intros by themselves", "Where the server knows them. Otherwise a button shows", self.config.skip_intros) {
            self.config.skip_intros = !self.config.skip_intros;
            self.config.save();
        }
        let sizes: Vec<_> = [70, 80, 90, 100, 110, 125, 150].iter().map(|p| (*p, format!("{p} %"))).collect();
        let now = (self.config.zoom * 100.0).round() as i32;
        if let Some(p) = r.choice("Size of everything", "Also Ctrl + and Ctrl −", &sizes, &now) {
            self.config.zoom = p as f32 / 100.0;
            self.config.save();
        }
    }

    /// Kept on the server, so every Jellyfin app follows them.
    fn on_jellyfin(&mut self, r: &mut Rows, c: &Value) {
        r.title("Your Jellyfin settings", "Saved on your server: they count in every Jellyfin app you use");
        let mut set: Option<(&'static str, Value)> = None;
        let mut languages = vec![(String::new(), "Any".to_owned())];
        languages.extend(LANGUAGES.iter().map(|l| (l.0.to_owned(), l.2.to_owned())));
        // The server may keep another of a language's codes ("deu" for "ger").
        let code = |key: &str| {
            let v = c.s(key);
            let name = crate::model::language_name(&v);
            LANGUAGES.iter().find(|l| l.2 == name).map(|l| l.0.to_owned()).unwrap_or(v)
        };
        if let Some(l) = r.choice("Audio language", "", &languages, &code("AudioLanguagePreference")) {
            set = Some(("AudioLanguagePreference", if l.is_empty() { Value::Null } else { l.into() }));
        }
        let on = |k: &str| c.b(k).unwrap_or(false);
        if r.toggle("Play the default audio track", "Whatever its language is", on("PlayDefaultAudioTrack")) {
            set = Some(("PlayDefaultAudioTrack", (!on("PlayDefaultAudioTrack")).into()));
        }
        if let Some(l) = r.choice("Subtitle language", "", &languages, &code("SubtitleLanguagePreference")) {
            set = Some(("SubtitleLanguagePreference", if l.is_empty() { Value::Null } else { l.into() }));
        }
        let modes = [
            ("Default", "As the file says"),
            ("Smart", "When the audio is in another language"),
            ("OnlyForced", "Only forced ones"),
            ("Always", "Always"),
            ("None", "Never"),
        ];
        let modes: Vec<_> = modes.iter().map(|m| (m.0.to_owned(), m.1.to_owned())).collect();
        if let Some(m) = r.choice("Show subtitles", "", &modes, &c.s("SubtitleMode")) {
            set = Some(("SubtitleMode", m.into()));
        }
        for (key, name, sub) in [
            ("RememberAudioSelections", "Remember the audio I choose", "For each title"),
            ("RememberSubtitleSelections", "Remember the subtitles I choose", "For each title"),
            ("HidePlayedInLatest", "Hide watched titles in Recently Added", ""),
            ("DisplayMissingEpisodes", "Show missing episodes in seasons", ""),
        ] {
            if r.toggle(name, sub, on(key)) {
                set = Some((key, (!on(key)).into()));
            }
        }
        if let Some((key, value)) = set {
            self.change("Saved", move |a| a.set_preference(key, value));
        }
    }

    fn server_tasks(&mut self, r: &mut Rows) {
        r.title("Server", "You're an administrator of this server");
        let tasks = self.store.get(&Query::Tasks);
        let list = tasks.as_ref().and_then(|t| t.raw.as_array().cloned()).unwrap_or_default();
        let mut busy = false;
        for t in &list {
            let state = t.s("State");
            let key = t.s("Key");
            let running = state == "Running";
            // The one everybody needs always shows; the others while they're at work.
            if key != "RefreshLibrary" && !running {
                continue;
            }
            busy |= running;
            let name = if key == "RefreshLibrary" { "Look for new films and episodes".to_owned() } else { t.s("Name") };
            let sub = match t.f("CurrentProgressPercentage") {
                Some(p) if running => format!("Running, {p:.0} %"),
                _ if running => "Running".into(),
                _ => "Scans all libraries".into(),
            };
            if r.action(&name, &sub, if running { "Stop" } else { "Scan now" }) {
                let id = t.s("Id");
                self.change("", move |a| if running { a.stop_task(&id) } else { a.post(&format!("/ScheduledTasks/Running/{id}"), None) });
            }
        }
        if busy {
            r.ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
        }
        if r.action("Everything else", "Users, libraries, plugins, transcoding: in Jellyfin's own dashboard", "Open dashboard") {
            r.ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{}/web/#/dashboard", self.config.server)));
        }
    }

    fn about(&mut self, r: &mut Rows) {
        r.title("About", "");
        let info = self.store.get(&Query::ServerInfo).map(|a| a.raw.s("Version")).unwrap_or_default();
        r.row(&format!("Rollback {VERSION}"), &format!("{} · Jellyfin {info} · {}", self.config.server_name, self.config.server));
        if r.action(&format!("Signed in as {}", self.config.user_name), "", "Sign out") {
            self.sign_out();
        }
    }
}
