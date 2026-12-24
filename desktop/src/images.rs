//! Pictures: asked from Jellyfin at the size they're shown, decoded on worker threads, kept on
//! disk, and faded in. Newest request first, so what's on screen comes before what was scrolled past.

use crate::{
    api::{Api, enc},
    model::{Item, Kind},
    store::{Pool, cache_file},
};
use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc},
    time::Instant,
};

/// Which picture: (item, type, version).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Pic(pub String, pub &'static str, pub String);

impl Pic {
    /// The upright picture of a card (square for music).
    pub fn poster(i: &Item) -> Option<Pic> {
        if let (Kind::Episode, Some(t)) = (i.kind, &i.series_primary) {
            return Some(Pic(i.series_id.clone(), "Primary", t.clone()));
        }
        if let (Kind::Audio, Some(t)) = (i.kind, &i.album_primary) {
            return Some(Pic(i.album_id.clone(), "Primary", t.clone()));
        }
        let own = i.primary.clone().map(|t| Pic(i.id.clone(), "Primary", t));
        own.or_else(|| Some(Pic(i.series_id.clone(), "Primary", i.series_primary.clone()?)))
    }

    /// The wide picture: an episode's still, else the thumb, else the backdrop.
    pub fn still(i: &Item) -> Option<Pic> {
        let own = |t: &'static str, v: &Option<String>| Some(Pic(i.id.clone(), t, v.clone()?));
        if i.kind == Kind::Episode {
            return own("Primary", &i.primary).or_else(|| Pic::backdrop(i));
        }
        own("Thumb", &i.thumb).or_else(|| Pic::backdrop(i)).or_else(|| Pic::poster(i))
    }

    pub fn backdrop(i: &Item) -> Option<Pic> {
        i.backdrop.as_ref().map(|(id, t)| Pic(id.clone(), "Backdrop", t.clone()))
    }

    pub fn person(id: &str, tag: &Option<String>) -> Option<Pic> {
        Some(Pic(id.to_owned(), "Primary", tag.clone()?))
    }

    fn path(&self, w: u32, h: u32) -> String {
        if self.1 == "User" {
            return format!("/UserImage?userId={}&tag={}", self.0, enc(&self.2));
        }
        format!("/Items/{}/Images/{}?fillWidth={w}&fillHeight={h}&quality=90&format=Jpg&tag={}", self.0, self.1, enc(&self.2))
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    pic: Pic,
    w: u32,
    h: u32,
    blur: bool,
}

enum State {
    Waiting,
    Failed,
    Ready { tex: TextureHandle, since: Instant, instant: bool },
}

struct Slot {
    state: State,
    used: u64,
    asked: Instant,
}

pub struct Shown {
    pub tex: egui::TextureId,
    pub size: egui::Vec2,
    pub alpha: f32,
}

pub struct Images {
    slots: HashMap<Key, Slot>,
    pool: Pool,
    tx: mpsc::Sender<(Key, Option<ColorImage>)>,
    rx: mpsc::Receiver<(Key, Option<ColorImage>)>,
    ready: Vec<(Key, Option<ColorImage>)>,
    bytes: usize,
    frame: u64,
    pub api: Arc<Api>,
}

const MAX_TEXTURES: usize = 512 << 20;

impl Images {
    pub fn new(api: Arc<Api>) -> Images {
        let (tx, rx) = mpsc::channel();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 12);
        Images { slots: HashMap::new(), pool: Pool::new("pictures", threads, true), tx, rx, ready: vec![], bytes: 0, frame: 0, api }
    }

    pub fn clear(&mut self, api: Arc<Api>) {
        self.api = api;
        self.slots.clear();
        self.bytes = 0;
    }

    /// Takes in decoded pictures, a few per frame so scrolling never hitches, and lets go of ones
    /// not seen for the longest time when there are too many.
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        self.ready.extend(self.rx.try_iter());
        let start = Instant::now();
        while let Some((k, img)) = self.ready.pop() {
            if let Some(slot) = self.slots.get_mut(&k) {
                slot.state = match img {
                    None => State::Failed,
                    Some(img) => {
                        self.bytes += img.pixels().len() * 4;
                        // Almost at once (from the disk): no fade, it was simply there.
                        let instant = slot.asked.elapsed().as_millis() < 60;
                        let tex = ctx.load_texture("pic", img, TextureOptions::LINEAR);
                        State::Ready { tex, since: Instant::now(), instant }
                    }
                };
            }
            if start.elapsed().as_micros() > 2500 {
                break;
            }
        }
        if !self.ready.is_empty() {
            ctx.request_repaint();
        }
        if self.bytes > MAX_TEXTURES {
            let mut old: Vec<_> = self.slots.iter().map(|(k, s)| (s.used, k.clone())).filter(|s| s.0 + 2 < self.frame).collect();
            old.sort_by_key(|s| s.0);
            for (_, k) in old {
                if self.bytes < MAX_TEXTURES / 4 * 3 {
                    break;
                }
                if let Some(Slot { state: State::Ready { tex, .. }, .. }) = self.slots.remove(&k) {
                    self.bytes = self.bytes.saturating_sub(tex.resolution()[0] * tex.resolution()[1] * 4);
                }
            }
        }
        if self.pool.trim(150) > 0 {
            // Dropped requests are asked again if they come back into view.
            let recent = self.frame.saturating_sub(30);
            self.slots.retain(|_, s| !matches!(s.state, State::Waiting) || s.used >= recent);
        }
    }

    /// The picture for an area of `size` points, or nothing yet.
    pub fn get(&mut self, ctx: &egui::Context, pic: &Pic, size: egui::Vec2) -> Option<Shown> {
        let ppp = ctx.pixels_per_point();
        // Sizes in steps, so resizing the window a little doesn't fetch everything again.
        let step = |v: f32| (((v * ppp) / 32.0).ceil() as u32 * 32).clamp(32, 2560);
        self.fetch(ctx, Key { pic: pic.clone(), w: step(size.x), h: step(size.y), blur: false })
    }

    /// The same picture blurred beyond recognition, for the background of a page.
    pub fn blurred(&mut self, ctx: &egui::Context, pic: &Pic) -> Option<Shown> {
        self.fetch(ctx, Key { pic: pic.clone(), w: 320, h: 180, blur: true })
    }

    fn fetch(&mut self, ctx: &egui::Context, key: Key) -> Option<Shown> {
        let frame = self.frame;
        if let Some(s) = self.slots.get_mut(&key) {
            s.used = frame;
            let State::Ready { tex, since, instant } = &s.state else { return None };
            let t = since.elapsed().as_secs_f32() / if key.blur { 0.3 } else { 0.14 };
            let alpha = if *instant { 1.0 } else { t.min(1.0) };
            if alpha < 1.0 {
                ctx.request_repaint();
            }
            return Some(Shown { tex: tex.id(), size: tex.resolution_vec2(), alpha });
        }
        self.slots.insert(key.clone(), Slot { state: State::Waiting, used: frame, asked: Instant::now() });
        let (api, tx, ctx) = (self.api.clone(), self.tx.clone(), ctx.clone());
        self.pool.run(move || {
            let img = load(&api, &key);
            let _ = tx.send((key, img));
            ctx.request_repaint();
        });
        None
    }
}

fn load(api: &Api, key: &Key) -> Option<ColorImage> {
    let path = key.pic.path(key.w, key.h);
    let folder = crate::store::dir("cache").join("pictures");
    let file = folder.join(cache_file(&api.server, "", &path).file_name()?);
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(_) => {
            let b = api.bytes(&path).ok()?;
            let _ = std::fs::create_dir_all(&folder);
            // Written whole or not at all: two threads or a power cut never leave half a picture.
            let tmp = file.with_extension(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
            if std::fs::write(&tmp, &b).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
            b
        }
    };
    let Ok(img) = image::load_from_memory(&bytes) else {
        let _ = std::fs::remove_file(file);
        return None;
    };
    if key.blur {
        return Some(blur(&img.to_rgb8()));
    }
    // Servers may send more than asked for: never keep more than the screen can show.
    let img = if img.width() > 2600 || img.height() > 2600 { img.thumbnail(2560, 2560) } else { img };
    let rgba = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba))
}

/// A soft wash of the picture's own colours, darkened so white text reads on it, with a little
/// noise so the gradients show no bands.
pub fn blur(img: &image::RgbImage) -> ColorImage {
    const W: usize = 64;
    const H: usize = 36;
    let small = image::imageops::thumbnail(img, W as u32, H as u32);
    let mut px: Vec<[f32; 3]> = small.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    // Three box blurs one after the other are as good as a real Gaussian.
    for _ in 0..3 {
        for (stride, len, lines, next, r) in [(1, W, H, W, 5i32), (W, H, W, 1, 4)] {
            let src = px.clone();
            for line in 0..lines {
                for i in 0..len {
                    let mut sum = [0f32; 3];
                    for d in -r..=r {
                        let j = (i as i32 + d).clamp(0, len as i32 - 1) as usize;
                        let p = src[line * next + j * stride];
                        (0..3).for_each(|c| sum[c] += p[c]);
                    }
                    px[line * next + i * stride] = sum.map(|s| s / (2 * r + 1) as f32);
                }
            }
        }
    }
    const SCALE: usize = 8;
    let (w, h) = (W * SCALE, H * SCALE);
    let base = crate::ui::BG;
    let base = [base.r() as f32, base.g() as f32, base.b() as f32];
    let mut noise = 0x2545_F491u32;
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = ((x as f32 / SCALE as f32).min(W as f32 - 1.001), (y as f32 / SCALE as f32).min(H as f32 - 1.001));
            let (ix, iy, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
            let at = |x: usize, y: usize| px[y * W + x];
            let wash: [f32; 3] = std::array::from_fn(|c| {
                let top = at(ix, iy)[c] * (1.0 - tx) + at(ix + 1, iy)[c] * tx;
                let bottom = at(ix, iy + 1)[c] * (1.0 - tx) + at(ix + 1, iy + 1)[c] * tx;
                top * (1.0 - ty) + bottom * ty
            });
            // Blurring greys colours out: this brings them back.
            let grey = wash.iter().sum::<f32>() / 3.0;
            let c: [f32; 3] = std::array::from_fn(|c| ((grey + (wash[c] - grey) * 1.6) * 0.36 + base[c] * 0.18).clamp(0.0, 254.0));
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let n = (noise & 0xffff) as f32 / 65536.0;
            out.push(Color32::from_rgb((c[0] + n) as u8, (c[1] + n) as u8, (c[2] + n) as u8));
        }
    }
    ColorImage::new([w, h], out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_text_reads_on_any_background() {
        let white = image::RgbImage::from_pixel(320, 180, image::Rgb([255, 255, 255]));
        assert!(blur(&white).pixels().iter().all(|p| p.r() < 120), "contrast of white on this is at least 4.5");
    }

    #[test]
    fn episodes_show_their_show_on_posters_and_themselves_on_stills() {
        let e = Item {
            id: "e".into(),
            kind: Kind::Episode,
            series_id: "s".into(),
            series_primary: Some("st".into()),
            primary: Some("et".into()),
            ..Default::default()
        };
        assert_eq!(Pic::poster(&e).unwrap().0, "s");
        assert_eq!(Pic::still(&e).unwrap().0, "e");
        assert!(Pic::poster(&Item::default()).is_none());
    }
}
