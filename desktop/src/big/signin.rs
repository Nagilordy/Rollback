//! Signing in from the couch: Quick Connect first, or a password on the letters on screen.
//! (Part of signin.rs, so it shares everything but the drawing.)

use super::*;
use crate::app::big::{focus::Row, input::Act, keyboard, pill};

/// The servers to choose from: the one used before (or by the PC app), then what's on the network.
fn servers(known: &str, found: &[(String, String)]) -> Vec<(String, String)> {
    let same = |a: &str| a.trim_end_matches('/') == known.trim_end_matches('/');
    let mut all = found.to_vec();
    if !known.is_empty() && !found.iter().any(|f| same(&f.1)) {
        all.insert(0, (String::new(), known.to_owned()));
    }
    all.sort_by_key(|f| !same(&f.1));
    all.truncate(3);
    all
}

impl App {
    pub fn big_sign_in(&mut self, ui: &mut Ui, acts: &[Act]) {
        self.poll_quick_connect();
        let full = ui.max_rect();
        let p = ui.painter().clone();
        let c = full.center().x;
        let w = text_width(&p, "rollback", 64.0, Weight::Bold);
        let r = text(&p, pos2(c - w / 2.0, 120.0), Align2::LEFT_CENTER, "rollbac", 64.0, Weight::Bold, TEXT, 600.0);
        text(&p, pos2(r.right() - 1.0, 120.0), Align2::LEFT_CENTER, "k", 64.0, Weight::Bold, AMBER, 100.0);
        let Some(s) = &mut self.signin else { return };
        if let Some(rx) = &s.looking {
            match rx.try_recv() {
                Ok(f) => (s.found, s.looking) = (f, None),
                Err(mpsc::TryRecvError::Disconnected) => s.looking = None,
                _ => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }
        if s.busy {
            spinner(&p, pos2(c, full.bottom() - 130.0), 20.0);
        }
        let error = s.error.clone();
        text(&p, pos2(c, full.bottom() - 70.0), Align2::CENTER_CENTER, &error, 26.0, Weight::Medium, AMBER, 1500.0);

        if let Some((code, _)) = s.code.clone() {
            text(&p, pos2(c, 330.0), Align2::CENTER_CENTER, "Your code", 28.0, Weight::Regular, white(0.7), 900.0);
            text(&p, pos2(c, 450.0), Align2::CENTER_CENTER, &code, 130.0, Weight::Bold, TEXT, 1400.0);
            let how = "Open Jellyfin on your phone or computer, go to your profile, choose Quick Connect, and enter this code.";
            text(&p, pos2(c, 580.0), Align2::CENTER_CENTER, how, 26.0, Weight::Regular, white(0.8), 1600.0);
            if self.sign_in_buttons(ui, "code", &["Use a password instead".into()], 680.0, acts).is_some() || acts.contains(&Act::Back) {
                self.signin.as_mut().unwrap().code = None;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }

        if s.server.is_none() {
            text(&p, pos2(c, 220.0), Align2::CENTER_CENTER, "Where is your Jellyfin server?", 32.0, Weight::Medium, TEXT, 1400.0);
            let all = servers(&self.config.server, &s.found);
            let found: Vec<String> = all.iter().map(|f| format!("{}   {}", f.0, f.1.trim_start_matches("http://")).trim().to_owned()).collect();
            let mut address = std::mem::take(&mut s.address);
            let (done, chosen) = self.typing(ui, "address", &mut address, "192.168.1.10 or https://tv.example.com", false, &found, acts);
            let Some(s) = &mut self.signin else { return };
            s.address = address;
            if let Some((_, a)) = chosen.and_then(|n| all.get(n).cloned()) {
                s.address = a;
                self.connect();
            } else if done {
                self.connect();
            }
            return;
        }

        let (server, users) = s.server.as_ref().unwrap();
        let (server, picked) = (server.clone(), s.picked);
        let names: Vec<(String, bool)> = users.iter().take(6).map(|u| (u.name.clone(), u.password)).collect();
        text(&p, pos2(c, 220.0), Align2::CENTER_CENTER, &server, 32.0, Weight::Medium, TEXT, 1400.0);
        if !picked {
            // Quick Connect needs no typing, so it comes first.
            let mut all = vec!["Quick Connect".to_owned()];
            all.extend(names.iter().map(|n| n.0.clone()));
            all.extend(["Another name and password".into(), "Another server".into()]);
            let chosen = self.sign_in_buttons(ui, "who", &all, 300.0, acts);
            let Some(s) = &mut self.signin else { return };
            match chosen {
                Some(0) => self.quick_connect(),
                Some(n) if n <= names.len() => {
                    let (name, password) = names[n - 1].clone();
                    (s.name, s.picked, s.password) = (name, true, String::new());
                    if !password {
                        self.try_password();
                    }
                }
                Some(n) if n == names.len() + 1 => (s.name, s.picked, s.password) = (String::new(), true, String::new()),
                Some(_) => (s.server, s.error) = (None, String::new()),
                None if acts.contains(&Act::Back) => (s.server, s.error) = (None, String::new()),
                None => {}
            }
            return;
        }
        // First the name when it isn't known, then the password.
        let naming = !self.big.keys.named && !names.iter().any(|n| n.0 == s.name);
        let (id, title) = if naming { ("name", "Your username".to_owned()) } else { ("password", format!("Password for {}", s.name.trim())) };
        text(&p, pos2(c, 276.0), Align2::CENTER_CENTER, &title, 26.0, Weight::Regular, white(0.75), 1400.0);
        if acts.contains(&Act::Back) {
            (s.picked, s.error, self.big.keys.named) = (false, String::new(), false);
            return;
        }
        let mut value = std::mem::take(if naming { &mut s.name } else { &mut s.password });
        let (done, _) = self.typing(ui, id, &mut value, "", !naming, &[], acts);
        let Some(s) = &mut self.signin else { return };
        *(if naming { &mut s.name } else { &mut s.password }) = value;
        if done && naming {
            self.big.keys.named = !s.name.trim().is_empty();
        } else if done {
            self.big.keys.named = false;
            self.try_password();
        }
    }

    /// Buttons under each other; returns the one pressed.
    fn sign_in_buttons(&mut self, ui: &mut Ui, id: &str, all: &[String], y: f32, acts: &[Act]) -> Option<usize> {
        let rows = [Row::block(id, all.len(), 1)];
        let (at, rest, _) = self.walk(&format!("sign-in-{id}"), &rows, acts.to_vec());
        let at = at?.1;
        let mut pressed = rest.contains(&Act::Ok).then_some(at);
        for (n, label) in all.iter().enumerate() {
            let r = Rect::from_center_size(pos2(ui.max_rect().center().x, y + 34.0 + n as f32 * 82.0), vec2(620.0, 68.0));
            pill(ui, r, None, label, n == at, (id, n));
            let (over, clicked) = self.big.touch(ui, r, (id, n));
            if over {
                self.big.select(&format!("sign-in-{id}"), &rows, 0, n);
            }
            if clicked {
                pressed = Some(n);
            }
        }
        pressed
    }

    /// A line of text with letters to walk over, and `others` to choose from instead. Returns
    /// (done, one of the others).
    fn typing(&mut self, ui: &mut Ui, id: &str, value: &mut String, hint: &str, secret: bool, others: &[String], acts: &[Act]) -> (bool, Option<usize>) {
        let before = value.clone();
        keyboard::typed(ui, value, acts);
        self.big.keys.real |= *value != before;
        let key = format!("sign-in-{id}");
        let mut rows = vec![Row::block("others", others.len(), 1)];
        rows.extend(self.big.keys.rows(true));
        if acts.iter().any(|a| a.is_direction()) {
            self.big.keys.real = false;
        }
        let (at, rest, _) = self.walk(&key, &rows, acts.to_vec());
        let (row, col) = at.unwrap_or((1, 0));
        let ok = rest.contains(&Act::Ok);
        let x = ui.max_rect().center().x - keyboard::WIDTH / 2.0;
        let mut y = 310.0;
        let mut chosen = None;
        for (n, o) in others.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, y), vec2(keyboard::WIDTH, 68.0));
            pill(ui, r, None, o, (row, col) == (0, n), (id, n));
            let (over, clicked) = self.big.touch(ui, r, (id, n));
            if over {
                self.big.select(&key, &rows, 0, n);
            }
            if clicked || (ok && (row, col) == (0, n) && !self.big.keys.real) {
                chosen = Some(n);
            }
            y += 80.0;
        }
        y += 14.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(keyboard::WIDTH, 72.0));
        ui.painter().rect_stroke(r, 12.0, egui::Stroke::new(2.0, white(0.3)), egui::StrokeKind::Inside);
        let shown = if secret { "•".repeat(value.chars().count()) } else { value.clone() };
        let (shown, color) = if value.is_empty() { (hint.to_owned(), white(0.45)) } else { (shown, TEXT) };
        text(ui.painter(), pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &shown, 28.0, Weight::Medium, color, r.width() - 52.0);
        y += 92.0;
        let sel = (row > 0).then(|| (row - 1, col));
        // Typed on a real keyboard, Enter means done.
        if ok && self.big.keys.real {
            self.big.keys.real = false;
            return (true, None);
        }
        let mut press = sel.filter(|_| ok);
        if let Some((k, clicked)) = self.draw_keyboard(ui, x, y, true, sel) {
            self.big.select(&key, &rows, k.0 + 1, k.1);
            press = clicked.then_some(k).or(press);
        }
        let done = press.is_some_and(|k| self.big.keys.press(value, k, true));
        (done, chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_server_comes_first_and_once() {
        let found = [("a".to_owned(), "http://10.0.0.1:8096".to_owned()), ("b".to_owned(), "http://10.0.0.2:8096".to_owned())];
        assert_eq!(servers("", &found), found);
        assert_eq!(servers("https://tv.example.com", &found)[0].1, "https://tv.example.com");
        let all = servers("http://10.0.0.2:8096/", &found);
        assert_eq!((all.len(), all[0].0.as_str()), (2, "b"));
    }
}
