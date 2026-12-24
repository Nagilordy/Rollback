//! The video engine: libmpv, loaded when the first video plays (so the app starts without it),
//! drawing straight into the window's own OpenGL picture.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    sync::Arc,
};

type Handle = *mut c_void;

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *mut c_void,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}
#[repr(C)]
struct LogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}
#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct GlInit {
    get: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
    // (mpv before 0.36 had one more field here; it reads as empty.)
    extra: *const c_char,
}
#[repr(C)]
struct Fbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    format: c_int,
}

macro_rules! functions {
    ($($name:ident: fn($($t:ty),*) $(-> $r:ty)?;)*) => {
        struct Lib { $($name: unsafe extern "C" fn($($t),*) $(-> $r)?,)* _lib: libloading::Library }
        impl Lib {
            unsafe fn load(lib: libloading::Library) -> Result<Lib, libloading::Error> {
                unsafe { Ok(Lib { $($name: *lib.get(concat!("mpv_", stringify!($name)).as_bytes())?,)* _lib: lib }) }
            }
        }
    };
}
functions! {
    create: fn() -> Handle;
    initialize: fn(Handle) -> c_int;
    terminate_destroy: fn(Handle);
    set_option_string: fn(Handle, *const c_char, *const c_char) -> c_int;
    set_property_string: fn(Handle, *const c_char, *const c_char) -> c_int;
    get_property_string: fn(Handle, *const c_char) -> *mut c_char;
    command_async: fn(Handle, u64, *const *const c_char) -> c_int;
    free: fn(*mut c_void);
    wait_event: fn(Handle, f64) -> *mut Event;
    set_wakeup_callback: fn(Handle, Option<extern "C" fn(*mut c_void)>, *mut c_void);
    request_log_messages: fn(Handle, *const c_char) -> c_int;
    error_string: fn(c_int) -> *const c_char;
    render_context_create: fn(*mut *mut c_void, Handle, *mut Param) -> c_int;
    render_context_set_update_callback: fn(*mut c_void, Option<extern "C" fn(*mut c_void)>, *mut c_void);
    render_context_update: fn(*mut c_void) -> u64;
    render_context_render: fn(*mut c_void, *mut Param) -> c_int;
    render_context_report_swap: fn(*mut c_void);
    render_context_free: fn(*mut c_void);
}

pub enum Happened {
    Loaded,
    /// The end was reached.
    Finished,
    Failed(String),
    Log(String, String, String), // level, where, text
}

/// The window system's display, for GPU decoding without copies on Linux.
#[derive(Clone, Copy)]
pub enum Display {
    None,
    X11(usize),
    Wayland(usize),
}

pub type GetProc = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

pub struct Mpv {
    lib: Arc<Lib>,
    h: Handle,
    render: *mut c_void,
    /// This window can't show video at all.
    pub no_picture: bool,
    wake: *mut egui::Context,
    get_proc: GetProc,
    display: Display,
}
// mpv's functions may be called from any thread; the render ones are only called while drawing.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

extern "C" fn wake(ctx: *mut c_void) {
    unsafe { (*(ctx as *const egui::Context)).request_repaint() }
}
extern "C" fn get_proc(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { (*(ctx as *const GetProc))(CStr::from_ptr(name)) as *mut c_void }
}
fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

fn open_library() -> Result<Lib, String> {
    let names: &[&str] = if cfg!(windows) { &["libmpv-2.dll", "mpv-2.dll"] } else { &["libmpv.so.2", "libmpv.so"] };
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_owned())).unwrap_or_default();
    let mut why = String::new();
    for n in names {
        // Rollback's own copy (next to the program) before the system's.
        for path in [beside.join(n), beside.join("lib").join(n), beside.join("../lib").join(n), std::path::PathBuf::from(n)] {
            if path.is_absolute() && !path.exists() {
                continue;
            }
            match unsafe { libloading::Library::new(&path).and_then(|l| Lib::load(l)) } {
                Ok(l) => return Ok(l),
                Err(e) => why = e.to_string(),
            }
        }
    }
    Err(format!("The video engine (libmpv) couldn't be loaded. {why}"))
}

/// `rollback --check-engine`: starts the video engine and asks it for what a build must have.
/// The packaging runs it on the files that ship.
pub fn check_engine() -> bool {
    let engine = match Mpv::new(&egui::Context::default(), Arc::new(|_| std::ptr::null()), Display::None, &[("vo", "null"), ("ao", "null")]) {
        Ok(m) => m,
        Err(e) => {
            println!("FAILED  {e}");
            return false;
        }
    };
    println!("Engine: {}, FFmpeg {}", engine.get("mpv-version").unwrap_or_default(), engine.get("ffmpeg-version").unwrap_or_default());
    let decoders = engine.get("decoder-list").unwrap_or_default();
    let mut good = true;
    let mut check = |what: &str, ok: bool| {
        println!("{}  {what}", if ok { "    ok" } else { "FAILED" });
        good &= ok;
    };
    for (codec, name) in [("h264", "H.264"), ("hevc", "HEVC"), ("av1", "AV1"), ("truehd", "Dolby TrueHD"), ("dts", "DTS")] {
        check(name, decoders.contains(&format!("\"{codec}\"")));
    }
    // mpv refuses a filter its FFmpeg doesn't have.
    check("Dolby Vision conversion step (libplacebo filter)", engine.set("vf", "libplacebo=apply_dolbyvision=1") && !engine.set("vf", "no_such_filter=a=1"));
    good
}

unsafe extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
}

impl Mpv {
    pub fn new(ctx: &egui::Context, get_proc: GetProc, display: Display, options: &[(&str, &str)]) -> Result<Mpv, String> {
        let lib = Arc::new(open_library()?);
        unsafe {
            // mpv reads numbers with a point; it refuses to start under a locale that uses a comma.
            setlocale(if cfg!(windows) { 4 } else { 1 }, c"C".as_ptr());
            let h = (lib.create)();
            if h.is_null() {
                return Err("The video engine didn't start.".into());
            }
            for (k, v) in options {
                if (lib.set_option_string)(h, c(k).as_ptr(), c(v).as_ptr()) < 0 {
                    eprintln!("mpv: option {k}={v} not taken");
                }
            }
            // ROLLBACK_LOG=v (or debug) tells more, for a bug report.
            let level = c(&std::env::var("ROLLBACK_LOG").unwrap_or("warn".into()));
            (lib.request_log_messages)(h, level.as_ptr());
            let e = (lib.initialize)(h);
            if e < 0 {
                let why = CStr::from_ptr((lib.error_string)(e)).to_string_lossy().into_owned();
                (lib.terminate_destroy)(h);
                return Err(format!("The video engine didn't start: {why}"));
            }
            let wake_ctx = Box::into_raw(Box::new(ctx.clone()));
            (lib.set_wakeup_callback)(h, Some(wake), wake_ctx as *mut c_void);
            Ok(Mpv { lib, h, render: std::ptr::null_mut(), no_picture: false, wake: wake_ctx, get_proc, display })
        }
    }

    pub fn set(&self, name: &str, value: &str) -> bool {
        unsafe { (self.lib.set_property_string)(self.h, c(name).as_ptr(), c(value).as_ptr()) >= 0 }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        unsafe {
            let p = (self.lib.get_property_string)(self.h, c(name).as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.lib.free)(p as *mut c_void);
            Some(s)
        }
    }

    pub fn num(&self, name: &str) -> f64 {
        self.get(name).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }

    pub fn is(&self, name: &str) -> bool {
        self.get(name).as_deref() == Some("yes")
    }

    pub fn command(&self, args: &[&str]) {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut p: Vec<*const c_char> = owned.iter().map(|a| a.as_ptr()).collect();
        p.push(std::ptr::null());
        unsafe { (self.lib.command_async)(self.h, 0, p.as_ptr()) };
    }

    pub fn events(&self) -> Vec<Happened> {
        let mut out = vec![];
        unsafe {
            loop {
                let e = &*(self.lib.wait_event)(self.h, 0.0);
                let text = |p: *const c_char| if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().trim().to_owned() };
                match e.id {
                    0 => return out,
                    2 => {
                        let m = &*(e.data as *const LogMessage);
                        out.push(Happened::Log(text(m.level), text(m.prefix), text(m.text)));
                    }
                    7 => {
                        let f = &*(e.data as *const EndFile);
                        match f.reason {
                            0 => out.push(Happened::Finished),
                            4 => out.push(Happened::Failed(text((self.lib.error_string)(f.error)))),
                            _ => {}
                        }
                    }
                    8 => out.push(Happened::Loaded),
                    _ => {}
                }
            }
        }
    }

    /// Whether a video may be opened: mpv drops the picture of one opened before `prepare`.
    pub fn ready(&self) -> bool {
        !self.render.is_null()
    }

    /// Gets ready to draw. Only while the window's OpenGL is current (a paint callback).
    pub fn prepare(&mut self) {
        if self.ready() || self.no_picture {
            return;
        }
        unsafe {
            {
                let mut init = GlInit { get: get_proc, ctx: &self.get_proc as *const GetProc as *mut c_void, extra: std::ptr::null() };
                let (kind, display) = match self.display {
                    Display::X11(p) => (8, p),
                    Display::Wayland(p) => (9, p),
                    Display::None => (0, 0),
                };
                let mut params = [
                    Param { kind: 1, data: c"opengl".as_ptr() as *mut c_void },
                    Param { kind: 2, data: &mut init as *mut _ as *mut c_void },
                    Param { kind, data: display as *mut c_void },
                    Param { kind: 0, data: std::ptr::null_mut() },
                ];
                let e = (self.lib.render_context_create)(&mut self.render, self.h, params.as_mut_ptr());
                if e < 0 {
                    eprintln!("mpv: no OpenGL picture: {}", CStr::from_ptr((self.lib.error_string)(e)).to_string_lossy());
                    self.render = std::ptr::null_mut();
                    self.no_picture = true;
                    return;
                }
                (self.lib.render_context_set_update_callback)(self.render, Some(wake), self.wake as *mut c_void);
            }
        }
    }

    /// Draws the current picture, in a paint callback too.
    pub fn draw(&mut self, fbo: i32, w: i32, h: i32) {
        self.prepare();
        if !self.ready() {
            return;
        }
        unsafe {
            (self.lib.render_context_update)(self.render);
            let mut target = Fbo { fbo, w, h, format: 0 };
            let (mut flip, mut block): (c_int, c_int) = (1, 0);
            let mut params = [
                Param { kind: 3, data: &mut target as *mut _ as *mut c_void },
                Param { kind: 4, data: &mut flip as *mut _ as *mut c_void },
                Param { kind: 12, data: &mut block as *mut _ as *mut c_void },
                Param { kind: 0, data: std::ptr::null_mut() },
            ];
            (self.lib.render_context_render)(self.render, params.as_mut_ptr());
            (self.lib.render_context_report_swap)(self.render);
        }
    }

    /// Lets go of what draws the picture. Must run while the window's OpenGL is still there.
    pub fn free_picture(&mut self) {
        if !self.render.is_null() {
            unsafe { (self.lib.render_context_free)(self.render) };
            self.render = std::ptr::null_mut();
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.free_picture();
        unsafe {
            (self.lib.set_wakeup_callback)(self.h, None, std::ptr::null_mut());
            (self.lib.terminate_destroy)(self.h);
            drop(Box::from_raw(self.wake));
        }
    }
}
