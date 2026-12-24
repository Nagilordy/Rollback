//! Signing in: which server, who, and a password or Quick Connect.

#[cfg(feature = "bigpicture")]
#[path = "big/signin.rs"]
mod big;

use crate::{
    api::{Api, SignedIn, discover, tidy_address},
    app::{App, initial},
    model::Json,
    store::{Config, Then},
    ui::*,
};
use egui::{Align2, Id, Rect, Ui, pos2, vec2};
use std::{sync::mpsc, time::Instant};

struct User {
    id: String,
    name: String,
    picture: Option<String>,
    password: bool,
}

pub struct SignIn {
    address: String,
    found: Vec<(String, String)>,
    server: Option<(String, Vec<User>)>, // name, who may sign in
    name: String,
    password: String,
    picked: bool,
    code: Option<(String, String)>,
    asked: Instant,
    busy: bool,
    error: String,
    looking: Option<mpsc::Receiver<Vec<(String, String)>>>,
    api: Option<Api>,
}

impl SignIn {
    pub fn new(c: &Config) -> SignIn {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(discover()));
        SignIn {
            address: c.server.clone(),
            found: vec![],
            server: None,
            name: c.user_name.clone(),
            password: String::new(),
            picked: false,
            code: None,
            asked: Instant::now(),
            busy: false,
            error: String::new(),
            looking: Some(rx),
            api: None,
        }
    }
}

impl App {
    fn connect(&mut self) {
        let Some(s) = &mut self.signin else { return };
        let address = tidy_address(&s.address);
        if address.is_empty() || s.busy {
            return;
        }
        (s.busy, s.error) = (true, String::new());
        let api = Api::new(&address, &self.config.device_id);
        self.store.run(move |_| {
            let r = api.public_info().map(|i| (i.s("ServerName"), api.public_users().unwrap_or_default()));
            Box::new(move |app: &mut App| {
                let Some(s) = &mut app.signin else { return };
                s.busy = false;
                match r {
                    Err(e) => s.error = e.to_string(),
                    Ok((name, users)) => {
                        let users = users.as_array().cloned().unwrap_or_default();
                        let users = users.iter().map(|u| User {
                            id: u.s("Id"),
                            name: u.s("Name"),
                            picture: Some(u.s("PrimaryImageTag")).filter(|t| !t.is_empty()),
                            password: u.b("HasPassword").unwrap_or(true),
                        });
                        s.server = Some((name, users.collect()));
                        app.images.clear(std::sync::Arc::new(api.clone()));
                        s.api = Some(api);
                    }
                }
            }) as Then
        });
    }

    fn finish_sign_in(&mut self, r: SignedIn) {
        let Some(s) = &self.signin else { return };
        let Some(api) = &s.api else { return };
        self.config.server = api.server.clone();
        self.config.server_name = s.server.as_ref().map(|s| s.0.clone()).unwrap_or_default();
        (self.config.token, self.config.user_id, self.config.user_name) = (r.token, r.user_id, r.user_name);
        self.config.save();
        self.signed_in();
    }

    fn try_password(&mut self) {
        let Some(s) = &mut self.signin else { return };
        let Some(api) = s.api.clone() else { return };
        if s.name.trim().is_empty() {
            s.error = "Type your username first.".into();
        }
        if s.busy || s.name.trim().is_empty() {
            return;
        }
        (s.busy, s.error) = (true, String::new());
        let (name, password) = (s.name.trim().to_owned(), s.password.clone());
        self.store.run(move |_| {
            let r = api.sign_in(&name, &password);
            Box::new(move |app: &mut App| match r {
                Ok(r) => app.finish_sign_in(r),
                Err(e) => {
                    if let Some(s) = &mut app.signin {
                        (s.busy, s.error) = (false, e.to_string());
                    }
                }
            })
        });
    }

    fn quick_connect(&mut self) {
        let Some(s) = &mut self.signin else { return };
        let Some(api) = s.api.clone() else { return };
        (s.busy, s.error) = (true, String::new());
        self.store.run(move |_| {
            let r = api.quick_connect_start();
            Box::new(move |app: &mut App| {
                let Some(s) = &mut app.signin else { return };
                s.busy = false;
                match r {
                    Ok(c) => s.code = Some(c),
                    Err(e) => s.error = e.to_string(),
                }
            })
        });
    }

    fn poll_quick_connect(&mut self) {
        let Some(s) = &mut self.signin else { return };
        let (Some(api), Some((_, secret))) = (s.api.clone(), s.code.clone()) else { return };
        if s.busy || s.asked.elapsed().as_secs() < 2 {
            return;
        }
        (s.busy, s.asked) = (true, Instant::now());
        self.store.run(move |_| {
            let r = api.quick_connect_poll(&secret);
            Box::new(move |app: &mut App| {
                let Some(s) = &mut app.signin else { return };
                s.busy = false;
                match r {
                    Ok(Some(r)) if s.code.is_some() => app.finish_sign_in(r),
                    Ok(_) => {}
                    Err(_) => (s.code, s.error) = (None, "That code has run out. Ask for a new one.".into()),
                }
            })
        });
    }

    pub fn sign_in_page(&mut self, ui: &mut Ui) {
        self.poll_quick_connect();
        let full = ui.max_rect();
        let p = ui.painter().clone();
        let c = full.center().x;
        let mut y = full.center().y - 230.0;
        let w = text_width(&p, "rollback", 40.0, Weight::Bold);
        let r = text(&p, pos2(c - w / 2.0, y), Align2::LEFT_CENTER, "rollbac", 40.0, Weight::Bold, TEXT, 400.0);
        text(&p, pos2(r.right() - 1.0, y), Align2::LEFT_CENTER, "k", 40.0, Weight::Bold, AMBER, 60.0);
        y += 70.0;
        let line = |y: f32| Rect::from_min_size(pos2(c - 180.0, y), vec2(360.0, 40.0));
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let Some(s) = &mut self.signin else { return };
        if let Some(rx) = &s.looking {
            match rx.try_recv() {
                Ok(f) => (s.found, s.looking) = (f, None),
                Err(mpsc::TryRecvError::Disconnected) => s.looking = None,
                _ => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }

        if s.server.is_none() {
            text(&p, pos2(c, y), Align2::CENTER_CENTER, "Where is your Jellyfin server?", 16.0, Weight::Medium, TEXT, 600.0);
            y += 32.0;
            let id = Id::unique("address");
            let before = ui.memory(|m| m.focused());
            let f = field(ui, line(y), &mut s.address, "192.168.1.10 or https://tv.example.com", id, false, 14.0, false);
            if before.is_none() && !f.lost_focus() {
                f.request_focus();
            }
            y += 52.0;
            let go = button(ui, line(y), if s.busy { "Connecting…" } else { "Connect" }, true).clicked();
            y += 72.0;
            let found = s.found.clone();
            if !found.is_empty() {
                text(&p, pos2(c, y), Align2::CENTER_CENTER, "Found on your network", 14.0, Weight::Regular, DIM, 600.0);
                y += 22.0;
            }
            let mut chosen = None;
            for (name, address) in found.iter().take(4) {
                if button(ui, line(y), &format!("{name}   {}", address.trim_start_matches("http://")), false).clicked() {
                    chosen = Some(address.clone());
                }
                y += 48.0;
            }
            let error = s.error.clone();
            if let Some(a) = chosen {
                s.address = a;
                self.connect();
            } else if go || enter {
                self.connect();
            }
            text(&p, pos2(c, y + 10.0), Align2::CENTER_CENTER, &error, 14.0, Weight::Medium, AMBER, 700.0);
            return;
        }

        let (server, users) = s.server.as_ref().unwrap();
        text(&p, pos2(c, y), Align2::CENTER_CENTER, server, 16.0, Weight::Medium, TEXT, 600.0);
        if let Some((code, _)) = s.code.clone() {
            y += 60.0;
            text(&p, pos2(c, y), Align2::CENTER_CENTER, &code, 44.0, Weight::Bold, TEXT, 500.0);
            y += 50.0;
            text(&p, pos2(c, y), Align2::CENTER_CENTER, "In Jellyfin on your phone or in a browser, open your profile,", 14.0, Weight::Regular, DIM, 700.0);
            text(&p, pos2(c, y + 22.0), Align2::CENTER_CENTER, "choose Quick Connect, and enter this code.", 14.0, Weight::Regular, DIM, 700.0);
            if button(ui, line(y + 56.0), "Use a password instead", false).clicked() {
                s.code = None;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        y += 36.0;
        let mut go = false;
        if !s.picked && !users.is_empty() {
            // Who's watching
            let n = users.len().min(6);
            let x0 = c - (n as f32 * 128.0 - 32.0) / 2.0;
            let mut pick = None;
            for (k, u) in users.iter().take(n).enumerate() {
                let r = Rect::from_min_size(pos2(x0 + k as f32 * 128.0, y), vec2(96.0, 96.0));
                let resp = click(ui, r.with_max_y(r.bottom() + 34.0), ("user", &u.id));
                let pic = u.picture.clone().map(|t| crate::images::Pic(u.id.clone(), "User", t));
                if !picture(&p, &mut self.images, r, pic.as_ref(), 48.0, 0.3) {
                    initial(&p, r, &u.name);
                }
                p.circle_stroke(r.center(), 48.0, egui::Stroke::new(3.0, AMBER.gamma_multiply(hover(ui, &resp))));
                text(&p, pos2(r.center().x, r.bottom() + 22.0), Align2::CENTER_CENTER, &u.name, 14.0, Weight::Medium, TEXT, 120.0);
                if resp.clicked() {
                    pick = Some((u.name.clone(), u.password));
                }
            }
            y += 160.0;
            if let Some((name, password)) = pick {
                (s.name, s.picked) = (name, true);
                go = !password;
            }
            if button(ui, line(y), "Someone else", false).clicked() {
                (s.picked, s.name) = (true, String::new());
            }
            y += 48.0;
        } else {
            let before = ui.memory(|m| m.focused());
            let f = field(ui, line(y), &mut s.name, "Username", Id::unique("user"), false, 14.0, false);
            y += 48.0;
            let g = field(ui, line(y), &mut s.password, "Password", Id::unique("password"), false, 14.0, true);
            if before.is_none() && !g.lost_focus() && !f.lost_focus() {
                if s.name.is_empty() { f.request_focus() } else { g.request_focus() }
            }
            y += 52.0;
            go = button(ui, line(y), if s.busy { "Signing in…" } else { "Sign in" }, true).clicked() || enter;
            y += 48.0;
        }
        let quick = button(ui, line(y), "Quick Connect", false).clicked();
        y += 48.0;
        if button(ui, line(y), "Another server", false).clicked() {
            (s.server, s.picked, s.error) = (None, false, String::new());
        }
        let error = self.signin.as_ref().map(|s| s.error.clone()).unwrap_or_default();
        text(&p, pos2(c, y + 66.0), Align2::CENTER_CENTER, &error, 14.0, Weight::Medium, AMBER, 700.0);
        if quick {
            self.quick_connect();
        } else if go {
            self.try_password();
        }
    }
}
