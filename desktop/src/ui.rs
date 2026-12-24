//! The look: colours, text, icons and the few controls every page is made of.
//!
//! All sizes are the design's own: a 1920-wide canvas, a 320 sidebar at 32 from the edge, posters
//! of 224 with 32 between them. The window scales that canvas (see `App::scale`).

use crate::images::{Images, Pic};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    epaint::RectShape, pos2, text::LayoutJob, vec2,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub const BG: Color32 = Color32::from_rgb(0x1d, 0x1f, 0x20);
pub const TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const DIM: Color32 = Color32::from_rgba_premultiplied(0x78, 0x78, 0x78, 0x78); // white 47 %
pub const AMBER: Color32 = Color32::from_rgb(0xe5, 0xa0, 0x0d);
pub const RADIUS: f32 = 8.0;

/// White at a strength: buttons and tiles are this over whatever is behind them.
pub fn white(a: f32) -> Color32 {
    let v = (a * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(v, v, v, v)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Medium,
    Bold,
}

pub fn font(size: f32, w: Weight) -> FontId {
    let name = match w {
        Weight::Regular => return FontId::new(size, FontFamily::Proportional),
        Weight::Medium => "medium",
        Weight::Bold => "bold",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

static EXTRA_FONTS: AtomicBool = AtomicBool::new(false);

/// Inter is built in. Japanese, Chinese, Korean and so on come from the system's own fonts, read
/// in the background the first time such a title shows (they are tens of megabytes).
pub fn set_fonts(ctx: &egui::Context, extra: Vec<(Vec<u8>, u32)>) {
    let mut f = egui::FontDefinitions::empty();
    let mut fallback = vec![];
    for (i, (bytes, index)) in extra.into_iter().enumerate() {
        let mut d = egui::FontData::from_owned(bytes);
        d.index = index;
        f.font_data.insert(format!("extra{i}"), Arc::new(d));
        fallback.push(format!("extra{i}"));
    }
    for (name, bytes) in [
        ("regular", &include_bytes!("../assets/Inter-Regular.ttf")[..]),
        ("medium", &include_bytes!("../assets/Inter-Medium.ttf")[..]),
        ("bold", &include_bytes!("../assets/Inter-SemiBold.ttf")[..]),
    ] {
        f.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        let mut list = vec![name.to_owned()];
        list.extend(fallback.clone());
        f.families.insert(FontFamily::Name(name.into()), list.clone());
        if name == "regular" {
            f.families.insert(FontFamily::Proportional, list.clone());
            f.families.insert(FontFamily::Monospace, list);
        }
    }
    ctx.set_fonts(f);
}

fn needs_extra(s: &str) -> bool {
    // Beyond Latin, Greek and Cyrillic (the built-in font): everything from U+0590 up, except
    // the punctuation block.
    s.bytes().any(|b| b >= 0xd6) && s.chars().any(|c| matches!(c as u32, 0x0590..=0x1cff | 0x2e80..=0xd7ff | 0xf900..=0x3ffff))
}

fn load_extra(ctx: &egui::Context) {
    if EXTRA_FONTS.swap(true, Ordering::Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let mut files: Vec<(String, u32)> = vec![];
        if cfg!(windows) {
            let d = format!("{}\\Fonts\\", std::env::var("WINDIR").unwrap_or("C:\\Windows".into()));
            for set in [
                &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"][..],
                &["malgun.ttf"],
                &["msyh.ttc", "simsun.ttc"],
                &["segoeui.ttf"],
                &["LeelawUI.ttf"],
                &["Nirmala.ttc", "Nirmala.ttf"],
            ] {
                files.extend(set.iter().map(|f| format!("{d}{f}")).find(|p| std::path::Path::new(p).exists()).map(|p| (p, 0)));
            }
        } else {
            for lang in ["ja", "ko", "zh-cn", "ar", "he", "th", "hi"] {
                let out = std::process::Command::new("fc-match").args(["-f", "%{file}|%{index}", &format!("sans:lang={lang}")]).output();
                if let Ok(o) = out
                    && let Some((f, i)) = String::from_utf8_lossy(&o.stdout).split_once('|')
                {
                    // (The upper half of the number is a named style of a variable font.)
                    let f = (f.to_owned(), i.parse::<u32>().unwrap_or(0) & 0xffff);
                    if !files.contains(&f) {
                        files.push(f);
                    }
                }
            }
        }
        let fonts: Vec<_> = files.into_iter().filter_map(|(p, i)| Some((std::fs::read(p).ok()?, i))).collect();
        if !fonts.is_empty() {
            set_fonts(&ctx, fonts);
            ctx.request_repaint();
        }
    });
}

// ----- Text -----

/// One line of text, cut with … at `max` wide. Returns where it went.
#[allow(clippy::too_many_arguments)]
pub fn text(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, w: Weight, color: Color32, max: f32) -> Rect {
    let g = layout(p, s, size, w, color, max, 1, size * 1.4);
    let r = align.anchor_size(at, g.size());
    p.galley(r.min, g, color);
    r
}

pub fn text_width(p: &Painter, s: &str, size: f32, w: Weight) -> f32 {
    layout(p, s, size, w, TEXT, f32::INFINITY, 1, size * 1.4).size().x
}

#[allow(clippy::too_many_arguments)]
pub fn layout(p: &Painter, s: &str, size: f32, w: Weight, color: Color32, max: f32, rows: usize, line: f32) -> Arc<egui::Galley> {
    if needs_extra(s) {
        load_extra(p.ctx());
    }
    let mut format = egui::TextFormat::simple(font(size, w), color);
    format.line_height = Some(line);
    // Measured against the design: Inter runs as wide as its typeface at 16, wider below and above.
    format.extra_letter_spacing = letter_spacing(size);
    let text = if rows == 1 { s.replace('\n', " ") } else { s.to_owned() };
    let mut job = LayoutJob::single_section(text, format);
    job.wrap.max_width = max;
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    p.layout_job(job)
}

pub fn letter_spacing(size: f32) -> f32 {
    match size {
        s if s > 20.0 => -0.012 * s,
        s if s > 15.0 => 0.01 * s,
        s => -0.012 * s,
    }
}

// ----- Icons -----

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    Search,
    Home,
    Play,
    Pause,
    Shuffle,
    Queue,
    More,
    Grid,
    List,
    Expand,
    Shrink,
    Check,
    Pencil,
    Star,
    StarEmpty,
    StarHalf,
    Chevron,
    Down,
    Pulse,
    Next,
    Previous,
    Back10,
    Forward10,
    Volume,
    Muted,
    Subtitles,
    Sound,
    Gear,
    Close,
    Back,
    Music,
    Person,
    Tick,
    Minimize,
    Maximize,
    Restore,
    #[cfg(feature = "bigpicture")]
    Film,
    #[cfg(feature = "bigpicture")]
    Tv,
    #[cfg(feature = "bigpicture")]
    Heart,
    #[cfg(feature = "bigpicture")]
    HeartFull,
}

fn svg(i: Icon) -> &'static str {
    match i {
        Icon::Search => {
            r##"<g fill="none" stroke="#fff" stroke-width="1.7" stroke-linecap="round"><circle cx="10.5" cy="10.5" r="6.8"/><path d="M15.6 15.6 21 21"/></g>"##
        }
        Icon::Home => {
            r##"<path fill="#fff" d="M12 2.6 1.9 11.4c-.5.5-.2 1.3.5 1.3H4.6v7.5c0 .8.6 1.4 1.4 1.4h4v-6.3h4v6.3h4c.8 0 1.4-.6 1.4-1.4v-7.5h2.2c.7 0 1-.8.5-1.3l-2.7-2.4V4.2h-2.8v2.4z"/>"##
        }
        Icon::Play => r##"<path fill="#fff" d="M5 3.6v16.8c0 1 1.1 1.6 1.9 1.1l13.6-8.4c.8-.5.8-1.7 0-2.2L6.900 2.500C6.100 2 5 2.600 5 3.600z"/>"##,
        Icon::Pause => {
            r##"<path fill="#fff" d="M6 3h3.600a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM14.400 3H18a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1h-3.600a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/>"##
        }
        Icon::Shuffle => {
            r##"<g fill="none" stroke="#fff" stroke-width="2.300"><path d="M1.500 6.800h3.700c1.700 0 3 .8 4 2.200l4 6c1 1.400 2.300 2.200 4 2.200h2"/><path d="M1.500 17.200h3.700c1.700 0 3-.8 4-2.200l.5-.8M12.700 9.800l.5-.8c1-1.400 2.300-2.200 4-2.200h2"/></g><path fill="#fff" d="m18 2.600 5.300 4.200L18 11zM18 13l5.300 4.200L18 21.400z"/>"##
        }
        Icon::Queue => r##"<g fill="none" stroke="#fff" stroke-width="2.300"><path d="M8.500 4.500H23M11.500 12H23M8.500 19.500H23M5 7.500v9M.5 12h9"/></g>"##,
        Icon::More => {
            r##"<g fill="#fff"><circle cx="3.600" cy="12" r="2.500"/><circle cx="12" cy="12" r="2.500"/><circle cx="20.400" cy="12" r="2.500"/></g>"##
        }
        Icon::Grid => {
            r##"<g fill="#fff"><rect x="2" y="2" width="9" height="9" rx="1.800"/><rect x="13" y="2" width="9" height="9" rx="1.800"/><rect x="2" y="13" width="9" height="9" rx="1.800"/><rect x="13" y="13" width="9" height="9" rx="1.800"/></g>"##
        }
        Icon::List => {
            r##"<g fill="#fff"><rect x="2" y="3" width="5" height="5" rx="1.300"/><rect x="2" y="9.500" width="5" height="5" rx="1.300"/><rect x="2" y="16" width="5" height="5" rx="1.300"/><rect x="9.500" y="4.300" width="12.500" height="2.400" rx="1.200"/><rect x="9.500" y="10.800" width="12.500" height="2.400" rx="1.200"/><rect x="9.500" y="17.300" width="12.500" height="2.400" rx="1.200"/></g>"##
        }
        Icon::Expand => {
            r##"<g fill="none" stroke="#fff" stroke-width="2.700"><path d="M3.400 9V3.400H9M15 3.400h5.600V9M20.600 15v5.600H15M9 20.600H3.400V15"/></g>"##
        }
        Icon::Shrink => {
            r##"<g fill="none" stroke="#fff" stroke-width="2.700"><path d="M9 2.500V9H2.500M21.500 9H15V2.500M15 21.500V15h6.500M2.500 15H9v6.500"/></g>"##
        }
        Icon::Check => {
            r##"<path fill="#fff" fill-rule="evenodd" d="M12 1.500a10.500 10.500 0 1 0 0 21 10.500 10.500 0 0 0 0-21zm5.900 7.900-6.900 7.200c-.4.4-1 .4-1.400 0l-3.500-3.500 1.700-1.700 2.500 2.500 5.900-6.200z"/>"##
        }
        Icon::Pencil => {
            r##"<path fill="#fff" d="m16.200 2.900-1.900 1.900 4.900 4.900 1.900-1.900c.8-.8.8-2 0-2.800l-2.100-2.100c-.8-.8-2-.8-2.800 0zM12.900 6.200 3.300 15.800 1.900 21c-.1.700.4 1.200 1.100 1.100l5.200-1.400 9.600-9.600z"/>"##
        }
        Icon::Star => {
            r##"<path fill="#fff" d="m12 1.300 3.200 7 7.600.8-5.700 5.100 1.600 7.500-6.700-3.800-6.700 3.800 1.600-7.500L1.200 9.100l7.600-.8z"/>"##
        }
        Icon::StarEmpty => {
            r##"<path fill="none" stroke="#fff" stroke-width="1.700" stroke-linejoin="round" d="m12 2.800 2.800 6 6.500.7-4.900 4.400 1.400 6.400-5.800-3.200-5.800 3.200 1.400-6.400-4.900-4.400 6.500-.7z"/>"##
        }
        Icon::StarHalf => {
            r##"<path fill="none" stroke="#fff" stroke-width="1.700" stroke-linejoin="round" d="m12 2.800 2.800 6 6.500.7-4.900 4.400 1.400 6.400-5.800-3.200-5.800 3.200 1.400-6.400-4.900-4.400 6.500-.7z"/><path fill="#fff" d="m12 1.300-3.200 7-7.600.8 5.700 5.100-1.600 7.500 6.700-3.800z"/>"##
        }
        Icon::Chevron => {
            r##"<path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m8 3.500 8.500 8.500L8 20.500"/>"##
        }
        Icon::Back => {
            r##"<path fill="none" stroke="#fff" stroke-width="2.400" stroke-linecap="round" stroke-linejoin="round" d="M15.500 3.500 7 12l8.500 8.500"/>"##
        }
        Icon::Down => {
            r##"<path fill="#fff" d="M3.500 7h17c1 0 1.400 1.100.8 1.800l-8.400 9.300c-.5.5-1.300.5-1.800 0L2.700 8.800C2.100 8.100 2.500 7 3.500 7z"/>"##
        }
        Icon::Pulse => {
            r##"<path fill="none" stroke="#fff" stroke-width="2.300" stroke-linecap="round" stroke-linejoin="round" d="M1.500 14h4L9 4l3.500 17 4-14 2 7h4"/>"##
        }
        Icon::Next => {
            r##"<path fill="#fff" d="M4 4.200v15.600c0 1 1 1.500 1.800 1L16.500 13v6.500c0 .6.500 1 1 1h1.500c.6 0 1-.4 1-1v-15c0-.6-.4-1-1-1h-1.500c-.5 0-1 .4-1 1V11L5.800 3.200c-.8-.5-1.800 0-1.800 1z"/>"##
        }
        Icon::Previous => {
            r##"<path fill="#fff" d="M20 4.200v15.600c0 1-1 1.500-1.800 1L7.500 13v6.500c0 .6-.5 1-1 1H5c-.6 0-1-.4-1-1v-15c0-.6.4-1 1-1h1.500c.5 0 1 .4 1 1V11l10.700-7.800c.8-.5 1.800 0 1.800 1z"/>"##
        }
        Icon::Back10 => {
            r##"<path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M5.200 6.600A9.300 9.300 0 1 1 2.900 14"/><path fill="#fff" d="M8.900.8v8.800L2.800 5.500z" transform="translate(-.6 1.200)"/><path fill="none" stroke="#fff" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round" d="M8 11.700l1.700-1v6.600M13 12.700c0-2.700 4-2.700 4 0v2.600c0 2.700-4 2.700-4 0z"/>"##
        }
        Icon::Forward10 => {
            r##"<g transform="matrix(-1 0 0 1 24 0)"><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M5.200 6.600A9.300 9.300 0 1 1 2.900 14"/><path fill="#fff" d="M8.900.8v8.800L2.800 5.500z" transform="translate(-.6 1.200)"/></g><path fill="none" stroke="#fff" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round" d="M7.300 11.700l1.700-1v6.600M12.300 12.700c0-2.700 4-2.700 4 0v2.600c0 2.700-4 2.700-4 0z"/>"##
        }
        Icon::Volume => {
            r##"<path fill="#fff" d="M11.500 4v16c0 .8-.9 1.200-1.500.7L5 16.500H2.500c-.6 0-1-.4-1-1v-7c0-.6.4-1 1-1H5l5-4.200c.6-.5 1.500-.1 1.500.7z"/><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M15.200 8.500c1.900 1.900 1.900 5.100 0 7M18.200 5.500c3.600 3.600 3.600 9.400 0 13"/>"##
        }
        Icon::Muted => {
            r##"<path fill="#fff" d="M11.500 4v16c0 .8-.9 1.200-1.500.7L5 16.500H2.500c-.6 0-1-.4-1-1v-7c0-.6.4-1 1-1H5l5-4.200c.6-.5 1.500-.1 1.500.7z"/><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="m15.500 9 6 6M21.500 9l-6 6"/>"##
        }
        Icon::Subtitles => {
            r##"<rect x="1.900" y="4" width="20.200" height="16" rx="2.800" fill="none" stroke="#fff" stroke-width="2"/><path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M6 12h4.500M14 12h4M6 15.800h2.500M12 15.800h6"/>"##
        }
        Icon::Sound => {
            r##"<g fill="none" stroke="#fff" stroke-width="2.300" stroke-linecap="round"><path d="M3 10v4M7.500 6v12M12 2.500v19M16.500 7v10M21 10v4"/></g>"##
        }
        Icon::Gear => {
            r##"<path fill="#fff" fill-rule="evenodd" d="m9.700 1.500-.5 2.800-1.800 1-2.700-1-2.300 4 2.200 1.800v2.100l-2.200 1.800 2.300 4 2.700-1 1.800 1 .5 2.800h4.600l.5-2.800 1.800-1 2.700 1 2.300-4-2.200-1.800v-2.100l2.200-1.800-2.300-4-2.700 1-1.800-1-.5-2.800zM12 7.800a3.600 3.600 0 1 1 0 7.200 3.600 3.600 0 0 1 0-7.200z" transform="translate(0 .7)"/>"##
        }
        Icon::Close => r##"<path fill="none" stroke="#fff" stroke-width="2.200" stroke-linecap="round" d="M5 5l14 14M19 5 5 19"/>"##,
        Icon::Minimize => r##"<path fill="none" stroke="#fff" stroke-width="2.200" stroke-linecap="round" d="M4 12h16"/>"##,
        Icon::Maximize => r##"<rect x="4" y="4" width="16" height="16" rx="2.500" fill="none" stroke="#fff" stroke-width="2.200"/>"##,
        Icon::Restore => {
            r##"<g fill="none" stroke="#fff" stroke-width="2.200" stroke-linejoin="round"><rect x="3" y="8" width="13" height="13" rx="2"/><path d="M8 4.500V4a1 1 0 0 1 1-1h11a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-.5"/></g>"##
        }
        #[cfg(feature = "bigpicture")]
        Icon::Film => {
            r##"<g fill="none" stroke="#fff" stroke-width="2"><rect x="2.500" y="4" width="19" height="16" rx="2.500"/><path d="M7.500 4v16M16.500 4v16M2.500 12h19M2.500 8h5M2.500 16h5M16.500 8h5M16.500 16h5"/></g>"##
        }
        #[cfg(feature = "bigpicture")]
        Icon::Tv => {
            r##"<g fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="13" rx="2.500"/><path d="M8 21h8"/></g>"##
        }
        #[cfg(feature = "bigpicture")]
        Icon::Heart => {
            r##"<path fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round" d="M12 20.6 3.700 12.300a5.200 5.200 0 0 1 7.400-7.300l.9.9.9-.9a5.200 5.200 0 0 1 7.400 7.300z"/>"##
        }
        #[cfg(feature = "bigpicture")]
        Icon::HeartFull => r##"<path fill="#fff" d="M12 20.6 3.700 12.300a5.200 5.200 0 0 1 7.400-7.300l.9.9.9-.9a5.200 5.200 0 0 1 7.400 7.300z"/>"##,
        Icon::Music => {
            r##"<path fill="#fff" d="M9 4.500v10.800a4 4 0 1 0 2.300 3.600V8.700l8-1.800v6.400a4 4 0 1 0 2.200 3.600V3c0-.7-.6-1.200-1.300-1L10 4.300c-.6.1-1 .1-1 .2z" transform="scale(.95)"/>"##
        }
        Icon::Person => {
            r##"<g fill="#fff"><circle cx="12" cy="7.500" r="4.700"/><path d="M2.800 21.500c0-4.600 4-7.300 9.200-7.300s9.200 2.700 9.200 7.300z"/></g>"##
        }
        Icon::Tick => {
            r##"<path fill="none" stroke="#fff" stroke-width="2.600" stroke-linecap="round" stroke-linejoin="round" d="m4 12.500 5.500 5.500L20 6.500"/>"##
        }
    }
}

/// Draws an icon `size` points large, sharp at any scale: each is drawn once per pixel size.
pub fn icon(p: &Painter, center: Pos2, size: f32, i: Icon, color: Color32) {
    let ctx = p.ctx();
    let px = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
    let id = Id::unique(("icon", i, px));
    let tex: Option<egui::TextureHandle> = ctx.data(|d| d.get_temp(id));
    let tex = tex.unwrap_or_else(|| {
        let doc = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{}</svg>"#, svg(i));
        let mut map = resvg::tiny_skia::Pixmap::new(px, px).unwrap();
        if let Ok(tree) = resvg::usvg::Tree::from_str(&doc, &Default::default()) {
            let k = px as f32 / 24.0;
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
        }
        let img = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], map.data());
        let t = ctx.load_texture("icon", img, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    let side = px as f32 / ctx.pixels_per_point();
    let snap = |v: f32| (v * ctx.pixels_per_point()).round() / ctx.pixels_per_point();
    let r = Rect::from_min_size(pos2(snap(center.x - side / 2.0), snap(center.y - side / 2.0)), Vec2::splat(side));
    p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
}

// ----- Controls -----

/// An area to click. Everything clickable goes through here: hand cursor, keyboard focus ring.
pub fn click(ui: &Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(3.0), RADIUS + 3.0, Stroke::new(2.0, AMBER), StrokeKind::Outside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A quick fade between resting and hovered, 0 to 1. (Also hovered under its own small buttons.)
pub fn hover(ui: &Ui, r: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(r.id.with("hover"), r.contains_pointer() || r.has_focus(), 0.08)
}

pub fn icon_button(ui: &Ui, center: Pos2, area: Vec2, size: f32, i: Icon, tip: &str, on: bool) -> Response {
    let r = Rect::from_center_size(center, area);
    let resp = click(ui, r, (i as u32, tip));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let h = hover(ui, &resp);
    ui.painter().rect_filled(r.shrink(3.0), 6.0, white(0.10 * h));
    let squeeze = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    icon(ui.painter(), center, size * squeeze, i, if on { AMBER } else { TEXT });
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

/// "By Year ▾": returns the button; pass it to `menu`.
pub fn dropdown(ui: &Ui, at: Pos2, label: &str) -> Response {
    let w = text_width(ui.painter(), label, 14.0, Weight::Medium);
    let r = Rect::from_min_size(at, vec2(w + 48.0, 32.0));
    let resp = click(ui, r, ("dropdown", at.x as i32));
    let p = ui.painter();
    p.rect_filled(r, 6.0, white(0.12 + 0.05 * hover(ui, &resp)));
    text(p, pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, label, 14.0, Weight::Medium, TEXT, 400.0);
    icon(p, pos2(r.right() - 20.0, r.center().y + 0.5), 10.0, Icon::Down, white(0.55));
    resp
}

/// A plain button with a word on it. `strong`: the amber one.
pub fn button(ui: &Ui, r: Rect, label: &str, strong: bool) -> Response {
    let resp = click(ui, r, ("button", label));
    let h = hover(ui, &resp);
    let fill = if strong { lerp(AMBER, Color32::from_rgb(0xf5, 0xb5, 0x2a), h) } else { white(0.12 + 0.06 * h) };
    ui.painter().rect_filled(r, 6.0, fill);
    let color = if strong { Color32::from_rgb(0x1a, 0x14, 0x05) } else { TEXT };
    text(ui.painter(), r.center(), Align2::CENTER_CENTER, label, 14.0, Weight::Medium, color, r.width() - 12.0);
    resp
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// A menu under `button`, open while it was clicked last. `add` draws `menu_row`s.
pub fn menu(button: &Response, width: f32, add: impl FnOnce(&mut Ui)) {
    egui::Popup::menu(button)
        .gap(6.0)
        .frame(
            egui::Frame::new()
                .fill(Color32::from_rgb(0x2b, 0x2d, 0x2f))
                .corner_radius(10)
                .inner_margin(6)
                .stroke(Stroke::new(1.0, white(0.08)))
                .shadow(egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(130) }),
        )
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            egui::ScrollArea::vertical().max_height(480.0).show(ui, add);
        });
}

/// One line of a menu; ticked when `on`. True when chosen (the menu then closes by itself).
pub fn menu_row(ui: &mut Ui, label: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 6.0, white(0.09));
    }
    text(ui.painter(), pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, 14.0, Weight::Medium, if on { AMBER } else { TEXT }, r.width() - 40.0);
    if on {
        icon(ui.painter(), pos2(r.right() - 16.0, r.center().y), 13.0, Icon::Tick, AMBER);
    }
    resp.clicked()
}

pub fn menu_line(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range().shrink(6.0), r.center().y, Stroke::new(1.0, white(0.08)));
}

/// A text field in the design's style, with room for an icon on the left when `inset` is large.
pub fn field(ui: &mut Ui, r: Rect, value: &mut String, hint: &str, id: Id, round: bool, inset: f32, secret: bool) -> Response {
    let focused = ui.memory(|m| m.has_focus(id));
    let radius = if round { r.height() / 2.0 } else { 6.0 };
    let line = if focused { white(0.4) } else { white(0.13) };
    ui.painter().rect_stroke(r, radius, Stroke::new(1.0, line), StrokeKind::Inside);
    let inner = Rect::from_min_max(pos2(r.left() + inset, r.top()), pos2(r.right() - 14.0, r.bottom()));
    let size = if round { 17.0 } else { 14.0 }; // (the round one is the search)
    let hint = egui::RichText::new(hint).font(font(size, Weight::Regular)).color(DIM);
    let edit = egui::TextEdit::singleline(value)
        .id(id)
        .password(secret)
        .hint_text(hint)
        .font(font(size, Weight::Regular))
        .text_color(TEXT)
        .frame(egui::Frame::NONE)
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(inner.width());
    ui.put(inner, edit)
}

pub fn toggle(ui: &Ui, right: Pos2, on: bool, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    let r = Rect::from_min_size(pos2(right.x - 40.0, right.y - 12.0), vec2(40.0, 24.0));
    let resp = click(ui, r, id);
    let t = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.12);
    ui.painter().rect_filled(r, 12.0, lerp(Color32::from_rgb(0x4a, 0x4c, 0x4e), AMBER, t));
    ui.painter().circle_filled(pos2(r.left() + 12.0 + 16.0 * t, r.center().y), 9.0, TEXT);
    resp
}

/// A picture filling `r` (cropped around `focus`: 0 = its top, 0.5 = its middle), with round corners.
pub fn picture(p: &Painter, images: &mut Images, r: Rect, pic: Option<&Pic>, radius: f32, focus: f32) -> bool {
    let shown = pic.and_then(|pic| images.get(p.ctx(), pic, r.size()));
    let alpha = shown.as_ref().map(|s| s.alpha).unwrap_or(0.0);
    if alpha < 1.0 {
        p.rect_filled(r, radius, white(0.06));
    }
    let Some(s) = shown else { return false };
    let (have, want) = (s.size.x / s.size.y, r.width() / r.height());
    let uv = if have > want {
        let w = want / have;
        Rect::from_min_size(pos2((1.0 - w) / 2.0, 0.0), vec2(w, 1.0))
    } else {
        let h = have / want;
        Rect::from_min_size(pos2(0.0, (1.0 - h) * focus), vec2(1.0, h))
    };
    p.add(Shape::Rect(RectShape::filled(r, CornerRadius::from(radius), white(alpha)).with_texture(s.tex, uv)));
    true
}

/// The thin line under something part-way watched.
pub fn progress(p: &Painter, r: Rect, part: f32) {
    let bar = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 12.0), pos2(r.right() - 8.0, r.bottom() - 8.0));
    p.rect_filled(bar, 2.0, Color32::from_black_alpha(150));
    p.rect_filled(bar.with_max_x(bar.left() + bar.width() * part.max(0.02)), 2.0, AMBER);
}

/// A slow turn of dots, for waiting longer than a moment.
pub fn spinner(p: &Painter, c: Pos2, r: f32) {
    let t = p.ctx().input(|i| i.time) as f32;
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        let phase = (i as f32 / 8.0 - t * 1.1).rem_euclid(1.0);
        p.circle_filled(c + r * vec2(a.cos(), a.sin()), r * 0.16, white(0.15 + 0.7 * (1.0 - phase).powi(2)));
    }
    p.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_something() {
        use Icon::*;
        #[cfg(feature = "bigpicture")]
        for i in [Film, Tv, Heart, HeartFull] {
            assert!(
                resvg::usvg::Tree::from_str(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{}</svg>"#, svg(i)), &Default::default())
                    .is_ok(),
                "{i:?}"
            );
        }
        for i in [
            Search, Home, Play, Pause, Shuffle, Queue, More, Grid, List, Expand, Shrink, Check, Pencil, Star, StarEmpty, StarHalf, Chevron, Down, Pulse, Next,
            Previous, Back10, Forward10, Volume, Muted, Subtitles, Sound, Gear, Close, Back, Music, Person, Tick, Minimize, Maximize, Restore,
        ] {
            let doc = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{}</svg>"#, svg(i));
            let tree = resvg::usvg::Tree::from_str(&doc, &Default::default()).unwrap_or_else(|e| panic!("{i:?}: {e}"));
            let mut map = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut map.as_mut());
            assert!(map.pixels().iter().filter(|p| p.alpha() > 100).count() > 20, "{i:?}");
        }
    }

    #[test]
    fn system_fonts_are_only_read_when_needed() {
        assert!(!needs_extra("Jigoku Shōjo · Ελληνικά, Русский… “x” ’"));
        assert!(needs_extra("日本語") && needs_extra("한국어") && needs_extra("العربية"));
    }
}
