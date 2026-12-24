//! Controllers and the remote-like keys, both turned into the same few actions.

use gilrs::{Axis, Button, EventType, Gilrs};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Act {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    /// Backspace: a letter where text is typed, else back.
    Erase,
    /// Y / Triangle: more about what's selected.
    Menu,
    Pause,
    SkipBack,
    SkipForward,
    Previous,
    Next,
}

impl Act {
    pub fn is_direction(self) -> bool {
        matches!(self, Act::Up | Act::Down | Act::Left | Act::Right)
    }
}

/// Where a press came from: the keyboard, or one of the controllers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum From {
    Keys,
    Pad(usize),
}

/// Steam shows a controller twice (the real one and its own copy), and its desktop layout also
/// types arrow keys and Enter for it. The same action from somewhere else right after is that echo.
#[derive(Default)]
pub struct Echo(HashMap<Act, (Option<From>, f64)>);

impl Echo {
    const WITHIN: f64 = 0.25;
    pub fn is_new(&mut self, a: Act, from: From, now: f64) -> bool {
        let last = self.0.entry(a).or_insert((None, f64::MIN));
        if last.0.is_some_and(|f| f != from) && now - last.1 < Self::WITHIN {
            return false;
        }
        *last = (Some(from), now);
        true
    }
}

/// The direction a stick points at: it counts past 60 %, lets go below 35 %, and held diagonally it
/// only changes to the other axis when that one clearly leads, so it never flickers between two.
pub fn stick(x: f32, y: f32, now: Option<Act>) -> Option<Act> {
    let (ax, ay) = (x.abs(), y.abs());
    if ax < 0.35 && ay < 0.35 {
        return None;
    }
    if ax <= 0.6 && ay <= 0.6 {
        return now;
    }
    let sideways = |a: Act| matches!(a, Act::Left | Act::Right);
    let to = match (ax > ay, x > 0.0, y > 0.0) {
        (true, true, _) => Act::Right,
        (true, false, _) => Act::Left,
        (_, _, true) => Act::Up,
        _ => Act::Down,
    };
    match now {
        Some(n) if sideways(n) != sideways(to) && ax.max(ay) < 1.5 * ax.min(ay) => now,
        _ => Some(to),
    }
}

/// How long until a held direction moves again: a pause first, then steadily, then faster. A
/// release that never came (Steam's menu took the controller) doesn't scroll for ever.
pub fn repeat_after(held: Duration) -> Option<Duration> {
    match held.as_millis() {
        0..380 => Some(Duration::from_millis(380)),
        380..1800 => Some(Duration::from_millis(110)),
        1800..20_000 => Some(Duration::from_millis(60)),
        _ => None,
    }
}

/// The direction that's held down, and on which controller.
#[derive(Clone, Copy)]
struct Held {
    act: Act,
    pad: usize,
    since: Instant,
    next: Instant,
}

impl Held {
    fn new(act: Act, pad: usize, now: Instant) -> Held {
        Held { act, pad, since: now, next: now + repeat_after(Duration::ZERO).unwrap_or_default() }
    }

    /// Whether it moves again now, and how it goes on (None: held for too long). Only the clock says
    /// so: the controller also "wakes up" without news, right after each press for example.
    fn repeat(self, now: Instant) -> (bool, Option<Held>) {
        if now < self.next {
            return (false, Some(self));
        }
        match repeat_after(now - self.since) {
            Some(d) => (true, Some(Held { next: now + d, ..self })),
            None => (false, None),
        }
    }
}

fn action(b: Button) -> Option<Act> {
    Some(match b {
        Button::DPadUp => Act::Up,
        Button::DPadDown => Act::Down,
        Button::DPadLeft => Act::Left,
        Button::DPadRight => Act::Right,
        Button::South => Act::Ok,
        Button::East => Act::Back,
        Button::North => Act::Menu,
        Button::West => Act::Erase,
        Button::Start => Act::Pause,
        Button::LeftTrigger => Act::SkipBack,
        Button::RightTrigger => Act::SkipForward,
        Button::LeftTrigger2 => Act::Previous,
        Button::RightTrigger2 => Act::Next,
        _ => return None,
    })
}

/// Listens to every controller on a thread of its own and wakes the window when something happens.
pub struct Pads {
    pub rx: mpsc::Receiver<(Act, From)>,
    /// The last one used is a PlayStation controller: its symbols are shown.
    pub shapes: Arc<AtomicBool>,
}

impl Pads {
    pub fn new(ctx: &egui::Context) -> Pads {
        let (tx, rx) = mpsc::channel();
        let shapes = Arc::new(AtomicBool::new(false));
        let (ctx, s) = (ctx.clone(), shapes.clone());
        let _ = std::thread::Builder::new().name("controllers".into()).spawn(move || match Gilrs::new() {
            Ok(g) => listen(g, tx, ctx, s),
            Err(e) => eprintln!("Controllers can't be read here: {e}"),
        });
        Pads { rx, shapes }
    }
}

fn listen(mut g: Gilrs, tx: mpsc::Sender<(Act, From)>, ctx: egui::Context, shapes: Arc<AtomicBool>) {
    for (_, p) in g.gamepads() {
        eprintln!("Controller: {}", p.name());
    }
    let mut sticks: HashMap<usize, (f32, f32, Option<Act>)> = HashMap::new();
    let mut held: Option<Held> = None;
    loop {
        let wait = held.map(|h| h.next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        let mut press = None;
        match g.next_event_blocking(wait) {
            None => {
                if let Some(h) = held {
                    let (again, then) = h.repeat(Instant::now());
                    held = then;
                    if again {
                        if tx.send((h.act, From::Pad(h.pad))).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
                continue;
            }
            Some(e) => {
                let pad: usize = e.id.into();
                match e.event {
                    EventType::ButtonPressed(b, _) => press = action(b).map(|a| (a, pad)),
                    EventType::ButtonReleased(b, _) => {
                        if held.is_some_and(|h| h.pad == pad && Some(h.act) == action(b)) {
                            held = None;
                        }
                    }
                    EventType::AxisChanged(axis @ (Axis::LeftStickX | Axis::LeftStickY), v, _) => {
                        let s = sticks.entry(pad).or_default();
                        if axis == Axis::LeftStickX {
                            s.0 = v
                        } else {
                            s.1 = v
                        }
                        let to = stick(s.0, s.1, s.2);
                        if to != s.2 {
                            if held.is_some_and(|h| h.pad == pad && Some(h.act) == s.2) {
                                held = None;
                            }
                            s.2 = to;
                            press = to.map(|a| (a, pad));
                        }
                    }
                    EventType::Connected => eprintln!("Controller connected: {}", g.gamepad(e.id).name()),
                    EventType::Disconnected => {
                        sticks.remove(&pad);
                        held = held.filter(|h| h.pad != pad);
                    }
                    _ => {}
                }
                if press.is_some() {
                    shapes.store(g.gamepad(e.id).vendor_id() == Some(0x054c), Ordering::Relaxed);
                }
            }
        }
        if let Some((a, pad)) = press {
            if a.is_direction() {
                held = Some(Held::new(a, pad, Instant::now()));
            }
            if tx.send((a, From::Pad(pad))).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_copy_of_a_press_counts_once() {
        let mut e = Echo::default();
        assert!(e.is_new(Act::Down, From::Pad(0), 1.0));
        assert!(!e.is_new(Act::Down, From::Pad(1), 1.01), "Steam's own controller");
        assert!(!e.is_new(Act::Down, From::Keys, 1.02), "Steam's desktop layout");
        assert!(e.is_new(Act::Down, From::Pad(0), 1.05), "pressed twice quickly");
        assert!(e.is_new(Act::Up, From::Keys, 1.06), "something else");
        assert!(e.is_new(Act::Down, From::Keys, 2.0), "later, by hand");
    }

    #[test]
    fn a_stick_held_diagonally_doesnt_flicker() {
        assert_eq!(stick(0.2, -0.2, Some(Act::Left)), None);
        assert_eq!(stick(0.0, 0.9, None), Some(Act::Up));
        assert_eq!(stick(0.0, -0.9, None), Some(Act::Down));
        assert_eq!(stick(0.5, 0.0, None), None, "not far enough yet");
        assert_eq!(stick(0.5, 0.0, Some(Act::Right)), Some(Act::Right), "not let go yet");
        assert_eq!(stick(0.7, 0.75, Some(Act::Right)), Some(Act::Right));
        assert_eq!(stick(0.3, 0.9, Some(Act::Right)), Some(Act::Up));
        assert_eq!(stick(-0.9, 0.0, Some(Act::Right)), Some(Act::Left));
    }

    #[test]
    fn one_press_moves_once_however_often_the_controller_wakes_up() {
        let start = Instant::now();
        // Moves after the press itself, with the controller waking up every 4 ms while it's held.
        let moves = |held_for: u64| {
            let mut held = Some(Held::new(Act::Right, 0, start));
            (0..held_for)
                .step_by(4)
                .filter(|ms| {
                    held.is_some_and(|h| {
                        let (again, then) = h.repeat(start + Duration::from_millis(*ms));
                        held = then;
                        again
                    })
                })
                .count()
        };
        assert_eq!(moves(5), 0, "right after the press");
        assert_eq!(moves(200), 0, "a normal press");
        assert_eq!(moves(376), 0, "a slow press");
        assert_eq!(moves(400), 1, "held: it starts to move");
        assert!((7..=9).contains(&moves(1200)), "held: one after the other, {}", moves(1200));
        assert_eq!(moves(30_000), moves(21_000), "not for ever");
    }

    #[test]
    fn holding_repeats_but_not_for_ever() {
        let ms = |m| repeat_after(Duration::from_millis(m)).map(|d| d.as_millis());
        assert_eq!(ms(0), Some(380));
        assert!(ms(500) > ms(3000));
        assert_eq!(ms(30_000), None);
    }
}
