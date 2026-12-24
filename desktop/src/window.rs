//! The window without the system's title bar: Rollback moves, resizes and closes itself.

use std::sync::{Arc, Mutex};

use eframe::glow::{self, HasContext};
use egui::{Context, CursorIcon, Id, PointerButton, Pos2, Rect, ResizeDirection, Sense, Ui, ViewportCommand, pos2, vec2};

use crate::ui::{Icon, icon_button};

/// How round the window's corners are, in the system's own units.
const ROUND: f32 = 12.0;

/// How far down the empty top of a page moves the window.
const STRIP: f32 = 66.0;

/// Which edge or corner of the window the mouse is on. Corners reach further, to be easy to grab.
pub fn edge_at(window: Rect, at: Pos2, grip: f32) -> Option<ResizeDirection> {
    if !window.contains(at) {
        return None;
    }
    let near = |d: f32, reach: f32| d <= reach;
    let [l, r, t, b] = [at.x - window.left(), window.right() - at.x, at.y - window.top(), window.bottom() - at.y];
    if !near(l.min(r).min(t).min(b), grip) {
        return None;
    }
    let corner = grip * 3.0;
    Some(match (near(t, corner), near(b, corner), near(l, corner), near(r, corner)) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        _ if near(t, grip) => ResizeDirection::North,
        _ if near(b, grip) => ResizeDirection::South,
        _ if near(l, grip) => ResizeDirection::West,
        _ => ResizeDirection::East,
    })
}

/// Round while it floats; square where it fills the screen, or the desktop would show through.
pub fn corner_radius(fullscreen: bool, maximized: bool) -> f32 {
    if fullscreen || maximized { 0.0 } else { ROUND }
}

/// Rounds the corners of all that's drawn, films included: the last thing painted in a frame.
fn corners(ctx: &Context, radius: f32) {
    // Tells the system when nothing is see-through, which lets it show a full screen film directly.
    let id = Id::unique("window-round");
    if ctx.data(|d| d.get_temp::<f32>(id)) != Some(radius) {
        ctx.data_mut(|d| d.insert_temp(id, radius));
        ctx.send_viewport_cmd(ViewportCommand::Transparent(radius > 0.0));
    }
    let px = radius / ctx.zoom_factor() * ctx.pixels_per_point();
    let cut = egui_glow::CallbackFn::new(move |info, painter| cut_corners(painter.gl(), info.screen_size_px, px));
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, Id::unique("window-corners")));
    painter.add(egui::Shape::Callback(egui::PaintCallback { rect: ctx.content_rect(), callback: Arc::new(cut) }));
}

struct Cutter {
    program: glow::Program,
    vao: glow::VertexArray,
}

/// (None once it failed: the corners are square then, and all else works.)
static CUTTER: Mutex<Option<Option<Cutter>>> = Mutex::new(None);

fn cutter(gl: &glow::Context) -> Option<Cutter> {
    let version = egui_glow::ShaderVersion::get(gl);
    let vertex = "void main() { gl_Position = vec4(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0, 0.0, 1.0); }";
    let fragment = "precision highp float; uniform vec2 size; uniform float radius; out vec4 color; void main() {
        vec2 d = abs(gl_FragCoord.xy - size * 0.5) - size * 0.5 + radius;
        color = vec4(clamp(radius + 0.5 - length(max(d, 0.0)), 0.0, 1.0)); }";
    unsafe {
        let program = gl.create_program().ok()?;
        for (kind, text) in [(glow::VERTEX_SHADER, vertex), (glow::FRAGMENT_SHADER, fragment)] {
            let s = gl.create_shader(kind).ok()?;
            gl.shader_source(s, &format!("{}\n{text}", version.version_declaration()));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                eprintln!("Round corners: {}", gl.get_shader_info_log(s));
                return None;
            }
            gl.attach_shader(program, s);
        }
        gl.link_program(program);
        gl.get_program_link_status(program).then_some(())?;
        Some(Cutter { program, vao: gl.create_vertex_array().ok()? })
    }
}

fn cut_corners(gl: &glow::Context, [w, h]: [u32; 2], radius: f32) {
    let (w, h) = (w as i32, h as i32);
    unsafe {
        // The window is solid, whatever a film left in its alpha.
        gl.disable(glow::SCISSOR_TEST);
        gl.color_mask(false, false, false, true);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.color_mask(true, true, true, true);
        if radius <= 0.0 {
            return;
        }
        let Ok(mut cut) = CUTTER.lock() else { return };
        let Some(c) = cut.get_or_insert_with(|| cutter(gl)) else { return };
        gl.viewport(0, 0, w, h);
        gl.use_program(Some(c.program));
        gl.bind_vertex_array(Some(c.vao));
        gl.uniform_2_f32(gl.get_uniform_location(c.program, "size").as_ref(), w as f32, h as f32);
        gl.uniform_1_f32(gl.get_uniform_location(c.program, "radius").as_ref(), radius);
        // What's there, times how much of the pixel is inside.
        gl.enable(glow::BLEND);
        gl.blend_equation(glow::FUNC_ADD);
        gl.blend_func(glow::ZERO, glow::SRC_ALPHA);
        gl.enable(glow::SCISSOR_TEST);
        let side = radius.ceil() as i32 + 1;
        for (x, y) in [(0, 0), (w - side, 0), (0, h - side), (w - side, h - side)] {
            gl.scissor(x, y, side, side);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

fn state(ctx: &Context) -> (bool, bool) {
    ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().maximized.unwrap_or(false)))
}

/// The top of the window: drag to move it, double-click to maximize. Goes before whatever is
/// clickable there, so that comes first.
pub fn top(ui: &Ui) {
    let ctx = ui.ctx();
    let (fullscreen, maximized) = state(ctx);
    if fullscreen {
        return;
    }
    let r = ui.interact(ui.max_rect().with_max_y(STRIP), Id::unique("window-top"), Sense::click_and_drag());
    if r.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if r.drag_started_by(PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Minimize, maximize and close, always there, and the edges that resize the window. Goes last,
/// over everything. `quiet`: a film is playing with its controls hidden, so these hide too.
pub fn frame(ui: &mut Ui, quiet: bool) {
    let ctx = ui.ctx().clone();
    let (fullscreen, maximized) = state(&ctx);
    corners(&ctx, corner_radius(fullscreen, maximized));
    if fullscreen {
        return;
    }
    let full = ui.max_rect();
    let mouse = ctx.input(|i| i.pointer.hover_pos());
    let a = ctx.animate_bool_with_time(Id::unique("window-buttons"), !quiet, 0.15);
    if a > 0.0 {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full).id_salt("window-buttons"));
        ui.set_opacity(a);
        let size = vec2(34.0, 24.0);
        let at = |n: f32| pos2(full.right() - 22.0 - n * 34.0, 14.0);
        let middle = if maximized { (Icon::Restore, "Restore") } else { (Icon::Maximize, "Maximize") };
        if icon_button(&ui, at(2.0), size, 11.0, Icon::Minimize, "Minimize", false).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if icon_button(&ui, at(1.0), size, 11.0, middle.0, middle.1, false).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if icon_button(&ui, at(0.0), size, 11.0, Icon::Close, "Close", false).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    if maximized {
        return;
    }
    // The grip is the same on screen however large the design is drawn.
    let grip = 5.0 / ctx.zoom_factor();
    // These take the press, so nothing under an edge (the scroll bar!) is moved too.
    let strips = [full.with_max_x(grip), full.with_min_x(full.right() - grip), full.with_max_y(grip), full.with_min_y(full.bottom() - grip)];
    for (i, r) in strips.into_iter().enumerate() {
        ui.interact(r, Id::unique(("window-edge", i)), Sense::click_and_drag());
    }
    if let Some(m) = mouse
        && let Some(edge) = edge_at(full, m, grip)
        && !ctx.input(|i| i.pointer.primary_down() && !i.pointer.primary_pressed())
    {
        ctx.set_cursor_icon(match edge {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
        });
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(edge));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_floating_window_is_round() {
        assert_eq!(corner_radius(false, false), ROUND);
        assert_eq!(corner_radius(false, true), 0.0);
        assert_eq!(corner_radius(true, false), 0.0);
        assert_eq!(corner_radius(true, true), 0.0);
    }

    #[test]
    fn every_edge_resizes_and_the_middle_does_not() {
        let w = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0));
        let at = |x, y| edge_at(w, pos2(x, y), 5.0);
        assert_eq!(at(500.0, 300.0), None);
        assert_eq!(at(12.0, 12.0), None, "the corner's reach is along the edges only");
        assert_eq!(at(500.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(at(500.0, 598.0), Some(ResizeDirection::South));
        assert_eq!(at(2.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(at(998.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(at(2.0, 12.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(990.0, 1.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(1.0, 590.0), Some(ResizeDirection::SouthWest));
        assert_eq!(at(999.0, 599.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(1200.0, 300.0), None);
    }
}
