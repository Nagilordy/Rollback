//! Typing with a controller: letters to walk over. A real keyboard works at any time too.

use super::{Act, App, INK, focus::Row};
use crate::ui::*;
use egui::{Align2, Rect, Ui, pos2, vec2};

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz0123456789.-_";
const SIGNS: &str = ":/@!?#$%&*+=~";
const COLUMNS: usize = 13;
pub const PITCH: f32 = 72.0;
pub const WIDTH: f32 = COLUMNS as f32 * PITCH - 8.0;

#[derive(Default)]
pub struct Keyboard {
    pub upper: bool,
    /// A real keyboard typed last: Enter means done, not the letter selected here.
    pub real: bool,
    /// Signing in: the name is there, now the password.
    pub named: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wide {
    Shift,
    Space,
    Delete,
    Clear,
    Done,
}

impl Keyboard {
    fn letters(&self, signs: bool) -> Vec<char> {
        let all = LETTERS.chars().chain(if signs { SIGNS } else { "" }.chars());
        all.map(|c| if self.upper { c.to_ascii_uppercase() } else { c }).collect()
    }

    fn wide(signs: bool) -> &'static [Wide] {
        if signs { &[Wide::Shift, Wide::Space, Wide::Delete, Wide::Done] } else { &[Wide::Space, Wide::Delete, Wide::Clear] }
    }

    /// Its rows on a page. `signs`: for addresses and passwords.
    pub fn rows(&self, signs: bool) -> [Row; 2] {
        [Row::block("letters", self.letters(signs).len(), COLUMNS), Row::line("wide", Self::wide(signs).len()).starting(1)]
    }

    pub fn height(&self, signs: bool) -> f32 {
        (self.letters(signs).len() / COLUMNS + 1) as f32 * PITCH - 8.0
    }

    /// Presses key `at` (row, key in it). True for Done.
    pub fn press(&mut self, value: &mut String, at: (usize, usize), signs: bool) -> bool {
        if at.0 == 0 {
            value.extend(self.letters(signs).get(at.1));
            return false;
        }
        match Self::wide(signs)[at.1] {
            Wide::Shift => self.upper = !self.upper,
            Wide::Space => value.push(' '),
            Wide::Delete => _ = value.pop(),
            Wide::Clear => value.clear(),
            Wide::Done => return true,
        }
        false
    }
}

/// What was typed on a real keyboard.
pub fn typed(ui: &Ui, value: &mut String, acts: &[Act]) {
    for _ in acts.iter().filter(|a| **a == Act::Erase) {
        value.pop();
    }
    ui.input(|i| {
        for e in &i.events {
            if let egui::Event::Text(t) | egui::Event::Paste(t) = e {
                value.extend(t.chars().filter(|c| !c.is_control()));
            }
        }
    });
}

impl App {
    /// Draws the keys; returns the one the mouse is on and whether it was clicked.
    pub fn draw_keyboard(&mut self, ui: &mut Ui, x: f32, y: f32, signs: bool, at: Option<(usize, usize)>) -> Option<((usize, usize), bool)> {
        let mut touched = None;
        let letters = self.big.keys.letters(signs);
        let mut keys: Vec<(Rect, String, (usize, usize))> = vec![];
        for (n, c) in letters.iter().enumerate() {
            let at = pos2(x + (n % COLUMNS) as f32 * PITCH, y + (n / COLUMNS) as f32 * PITCH);
            keys.push((Rect::from_min_size(at, vec2(PITCH - 8.0, PITCH - 8.0)), c.to_string(), (0, n)));
        }
        let wide = Keyboard::wide(signs);
        let w = (WIDTH + 8.0) / wide.len() as f32;
        let y = y + (letters.len() / COLUMNS) as f32 * PITCH;
        for (n, k) in wide.iter().enumerate() {
            let label = match k {
                Wide::Shift if self.big.keys.upper => "abc",
                Wide::Shift => "ABC",
                Wide::Space => "Space",
                Wide::Delete => "Delete",
                Wide::Clear => "Clear",
                Wide::Done => "Done",
            };
            keys.push((Rect::from_min_size(pos2(x + n as f32 * w, y), vec2(w - 8.0, PITCH - 8.0)), label.into(), (1, n)));
        }
        for (r, label, key) in keys {
            let on = at == Some(key);
            ui.painter().rect_filled(r, 12.0, if on { AMBER } else { white(0.09) });
            text(ui.painter(), r.center(), Align2::CENTER_CENTER, &label, 26.0, Weight::Medium, if on { INK } else { TEXT }, r.width());
            let (over, clicked) = self.big.touch(ui, r, ("key", key));
            if over || clicked {
                touched = Some((key, clicked));
            }
        }
        touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_types_what_it_says() {
        let (mut k, mut s) = (Keyboard::default(), String::new());
        assert_eq!(k.letters(false).len() % COLUMNS, 0);
        assert_eq!(k.letters(true).len() % COLUMNS, 0);
        for i in [0, 13, 26] {
            k.press(&mut s, (0, i), true);
        }
        assert_eq!(s, "an0");
        k.press(&mut s, (1, 0), true); // shift
        k.press(&mut s, (0, 1), true);
        k.press(&mut s, (1, 1), true); // space
        assert_eq!(s, "an0B ");
        k.press(&mut s, (1, 2), true); // delete
        assert_eq!(s, "an0B");
        assert!(k.press(&mut s, (1, 3), true), "done");
        k.press(&mut s, (1, 2), false); // clear
        assert_eq!(s, "");
    }
}
