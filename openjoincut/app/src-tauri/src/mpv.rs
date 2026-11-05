//! libmpv 预览封装（运行时动态加载，不产生链接期依赖）
//!
//! 设计要点：
//! - 用 `libloading` 在运行时加载 `libmpv-2.dll`，缺失时优雅降级（不崩、只报"预览不可用"）
//! - Windows 走 `--wid` 子窗口嵌入（`preview-spike` 已验证该路径可用）
//! - 所有命令都走 `mpv_command` 的字符串数组形式，避免手写大量 setter

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;

use libloading::Library;

/* ----------------------------- 常量 ----------------------------- */

const MPV_FORMAT_STRING: c_int = 1;
/// mpv 的布尔属性（pause / mute …）必须用 FLAG 读，普通属性用 INT64。
/// 用 INT64 读 FLAG 属性会返回错误，导致「永远读到默认值」。
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

/* ----------------------------- FFI ----------------------------- */

type MpvHandle = *mut c_void;

#[repr(C)]
struct MpvEvent {
    id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

struct Api {
    create: unsafe extern "C" fn() -> MpvHandle,
    initialize: unsafe extern "C" fn(MpvHandle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(MpvHandle),
    set_option_string: unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(MpvHandle, *const *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(MpvHandle, f64) -> *const MpvEvent,
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {
        *$lib.get($name).map_err(|e| {
            format!(
                "libmpv 缺少符号 {}: {e}",
                String::from_utf8_lossy(&$name[..$name.len() - 1])
            )
        })?
    };
}

impl Api {
    unsafe fn load(lib: &Library) -> Result<Self, String> {
        Ok(Self {
            create: sym!(lib, b"mpv_create\0"),
            initialize: sym!(lib, b"mpv_initialize\0"),
            terminate_destroy: sym!(lib, b"mpv_terminate_destroy\0"),
            set_option_string: sym!(lib, b"mpv_set_option_string\0"),
            command: sym!(lib, b"mpv_command\0"),
            get_property: sym!(lib, b"mpv_get_property\0"),
            error_string: sym!(lib, b"mpv_error_string\0"),
            free: sym!(lib, b"mpv_free\0"),
            wait_event: sym!(lib, b"mpv_wait_event\0"),
        })
    }
}

/* --------------------------- DLL 查找 --------------------------- */

fn dll_candidates() -> Vec<String> {
    crate::dependencies::mpv_candidates()
}

/* --------------------------- 错误类型 --------------------------- */

#[derive(Debug)]
pub enum MpvError {
    Load(String),
    Api(String),
    #[allow(dead_code)] // 仅非 Windows 平台构造
    Unsupported(String),
}

impl std::fmt::Display for MpvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MpvError::Load(e) => write!(f, "加载 libmpv 失败: {e}"),
            MpvError::Api(e) => write!(f, "mpv 调用失败: {e}"),
            MpvError::Unsupported(e) => write!(f, "当前平台不支持: {e}"),
        }
    }
}

impl std::error::Error for MpvError {}

/* ---------------------------- Player ---------------------------- */

pub struct Player {
    api: Api,
    ctx: MpvHandle,
    child: Option<ChildWindow>,
    _lib: Library,
    #[cfg(target_os = "macos")]
    native_view: Option<isize>,
}

// libmpv 的公共 API 是线程安全的（mpv_command / mpv_get_property 均可在其他线程调用），
// 原生子窗口句柄也只在创建线程使用（resize 由命令线程调用，Win32 允许跨线程 SetWindowPos）。
unsafe impl Send for Player {}
unsafe impl Sync for Player {}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            #[cfg(target_os = "macos")]
            if let Some(view) = self.native_view.take() {
                macos::ob_preview_stop(view as *mut c_void);
            }
            if !self.ctx.is_null() {
                (self.api.terminate_destroy)(self.ctx);
                self.ctx = ptr::null_mut();
            }
        }
        self.child.take(); // Drop 里销毁子窗口
    }
}

impl Player {
    /// 用已创建好的子窗口句柄初始化 mpv。
    ///
    /// **注意**：这里会加载 117MB 的 libmpv、跑 `mpv_initialize`，耗时百毫秒级，
    /// 必须在后台线程调用；子窗口本体的创建才必须留在 UI 线程。
    pub fn attach(hwnd: isize) -> Result<Self, MpvError> {
        let mut last_err = String::from("未找到 libmpv");
        let mut lib = None;
        #[cfg(target_os = "macos")]
        let mut lib_path = String::new();
        for cand in dll_candidates() {
            match unsafe { Library::new(&cand) } {
                Ok(l) => {
                    lib = Some(l);
                    #[cfg(target_os = "macos")]
                    { lib_path = cand; }
                    break;
                }
                Err(e) => last_err = format!("{cand}: {e}"),
            }
        }
        let lib = lib.ok_or(MpvError::Load(last_err))?;
        let api = unsafe { Api::load(&lib) }.map_err(MpvError::Load)?;

        #[cfg(not(target_os = "macos"))]
        let wid = hwnd.to_string();

        unsafe {
            let ctx = (api.create)();
            if ctx.is_null() {
                return Err(MpvError::Api("mpv_create 返回空".into()));
            }
            let mut player = Player {
                api,
                ctx,
                child: None,
                _lib: lib,
                #[cfg(target_os = "macos")]
                native_view: None,
            };

            #[cfg(not(target_os = "macos"))]
            {
                player.opt("wid", &wid)?;
                player.opt("vo", "gpu")?;
            }
            #[cfg(target_os = "macos")]
            player.opt("vo", "libmpv")?;

            for (k, v) in [
                ("hwdec", "auto-safe"),
                ("keep-open", "yes"),
                ("hr-seek", "yes"),
                ("osc", "no"),
                ("input-default-bindings", "no"),
                ("config", "no"),
                ("pause", "yes"),
                ("msg-level", "all=warn"),
                ("volume", "100"),
            ] {
                player.opt(k, v)?;
            }

            // 诊断日志（可用 OPENJOINCUT_MPV_LOG 指定输出路径）
            let log_path = std::env::var("OPENJOINCUT_MPV_LOG").ok().or_else(|| {
                if std::env::var_os("OPENJOINCUT_MPV_DEBUG").is_some() {
                    Some(
                        std::env::temp_dir()
                            .join("openjoincut-mpv.log")
                            .to_string_lossy()
                            .into_owned(),
                    )
                } else {
                    None
                }
            });
            if let Some(lp) = log_path {
                player.opt("log-file", &lp)?;
                player.opt("msg-level", "all=debug")?;
            }

            let rc = (player.api.initialize)(player.ctx);
            if rc < 0 {
                return Err(player.err(rc));
            }
            #[cfg(target_os = "macos")]
            {
                let path = CString::new(lib_path).map_err(|e| MpvError::Load(e.to_string()))?;
                let rc = macos::ob_preview_attach(hwnd as *mut c_void, ctx, path.as_ptr());
                if rc < 0 { return Err(MpvError::Api(format!("Mac 预览渲染器初始化失败 ({rc})"))); }
                player.native_view = Some(hwnd);
            }
            Ok(player)
        }
    }

    #[allow(dead_code)]
    fn unused() {}

    fn err(&self, rc: c_int) -> MpvError {
        let s = unsafe {
            let p = (self.api.error_string)(rc);
            if p.is_null() {
                format!("错误码 {rc}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        MpvError::Api(format!("{s} ({rc})"))
    }

    fn opt(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let n = CString::new(name).map_err(|e| MpvError::Api(e.to_string()))?;
        let v = CString::new(value).map_err(|e| MpvError::Api(e.to_string()))?;
        let rc = unsafe { (self.api.set_option_string)(self.ctx, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            return Err(self.err(rc));
        }
        Ok(())
    }

    pub fn cmd(&self, args: &[&str]) -> Result<(), MpvError> {
        let cs: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).unwrap_or_else(|_| CString::new("").unwrap()))
            .collect();
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.api.command)(self.ctx, ptrs.as_ptr()) };
        if rc < 0 {
            return Err(self.err(rc));
        }
        Ok(())
    }

    pub fn load(&self, path: &str) -> Result<(), MpvError> {
        self.drain_events();
        self.cmd(&["loadfile", path, "replace"])?;
        self.wait_playback_restart()
    }

    fn drain_events(&self) {
        // All calls are serialized by AppState.preview; only one event consumer.
        unsafe { while (*(self.api.wait_event)(self.ctx, 0.0)).id != 0 {} }
    }

    fn wait_playback_restart(&self) -> Result<(), MpvError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let event = unsafe { &*(self.api.wait_event)(self.ctx, 0.05) };
            if event.id == 21 { return Ok(()); } // MPV_EVENT_PLAYBACK_RESTART: frame is displayed.
            if event.id == 7 && !event.data.is_null() { // MPV_EVENT_END_FILE
                let details = event.data as *const c_int;
                let error = unsafe { *details.add(1) };
                if error < 0 { return Err(self.err(error)); }
            }
        }
        Err(MpvError::Api("等待预览画面超时".into()))
    }

    /// `exact=false` 时按关键帧 seek（拖动时用，快）；`true` 帧精确（松手后用）
    pub fn seek(&self, seconds: f64, exact: bool) -> Result<(), MpvError> {
        let t = format!("{seconds:.6}");
        let mode = if exact { "absolute+exact" } else { "absolute+keyframes" };
        self.drain_events();
        self.cmd(&["seek", &t, mode])?;
        self.wait_playback_restart()
    }

    pub fn step(&self, frames: i32) -> Result<(), MpvError> {
        self.set_paused(true)?;
        for _ in 0..frames.unsigned_abs().min(120) {
            let before = self.get_double("time-pos").unwrap_or(0.0);
            let duration = self.get_double("duration").unwrap_or(0.0);
            let fps = self.get_double("container-fps").unwrap_or(30.0).max(1.0);
            if (frames < 0 && before < 0.5 / fps) || (frames > 0 && before >= duration - 1.0 / fps - 0.001) { break; }
            self.cmd(&[if frames > 0 { "frame-step" } else { "frame-back-step" }])?;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let now = self.get_double("time-pos").unwrap_or(before);
                if (now - before).abs() > 1e-5 && self.get_flag("pause") == Some(true) && self.get_flag("seeking") != Some(true) { break; }
                if std::time::Instant::now() >= deadline { return Err(MpvError::Api("等待逐帧定位超时".into())); }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        Ok(())
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), MpvError> {
        let v = if paused { "yes" } else { "no" };
        self.cmd(&["set", "pause", v])
    }

    pub fn set_volume(&self, volume: f64) -> Result<(), MpvError> {
        self.cmd(&["set", "volume", &format!("{volume:.1}")])
    }

    pub fn toggle_pause(&self) -> Result<bool, MpvError> {
        let now = self.get_flag("pause").unwrap_or(false);
        self.set_paused(!now)?;
        Ok(!now)
    }

    pub fn get_double(&self, name: &str) -> Option<f64> {
        let n = CString::new(name).ok()?;
        let mut v: f64 = 0.0;
        let rc = unsafe {
            (self.api.get_property)(
                self.ctx,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut v as *mut f64 as *mut c_void,
            )
        };
        (rc >= 0).then_some(v)
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let n = CString::new(name).ok()?;
        let mut v: i64 = 0;
        let rc = unsafe {
            (self.api.get_property)(
                self.ctx,
                n.as_ptr(),
                MPV_FORMAT_INT64,
                &mut v as *mut i64 as *mut c_void,
            )
        };
        (rc >= 0).then_some(v)
    }

    /// 读布尔属性。用 MPV_FORMAT_FLAG（C 里是 `int`）。
    ///
    /// 以前这里错用了 INT64，mpv 对该属性返回错误，调用方 `unwrap_or(默认值)`
    /// 就永远拿到「未暂停」，于是播放/暂停按钮只会单向设成暂停，视频播不起来。
    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let n = CString::new(name).ok()?;
        let mut v: c_int = 0;
        let rc = unsafe {
            (self.api.get_property)(
                self.ctx,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut v as *mut c_int as *mut c_void,
            )
        };
        (rc >= 0).then_some(v != 0)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = CString::new(name).ok()?;
        let mut out: *mut c_char = ptr::null_mut();
        let rc = unsafe {
            (self.api.get_property)(
                self.ctx,
                n.as_ptr(),
                MPV_FORMAT_STRING,
                &mut out as *mut *mut c_char as *mut c_void,
            )
        };
        if rc < 0 || out.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(out).to_string_lossy().into_owned() };
        unsafe { (self.api.free)(out.cast()); }
        Some(s)
    }

}

/* ------------------------- 子窗口（Win32） ------------------------- */

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    extern "C" {
        pub fn ob_preview_create(parent: *mut c_void, x: f64, y: f64, w: f64, h: f64) -> *mut c_void;
        pub fn ob_preview_attach(view: *mut c_void, mpv: *mut c_void, path: *const c_char) -> c_int;
        pub fn ob_preview_stop(view: *mut c_void);
        pub fn ob_preview_rect(view: *mut c_void, x: f64, y: f64, w: f64, h: f64);
        pub fn ob_preview_show(view: *mut c_void, visible: c_int);
        pub fn ob_preview_destroy(view: *mut c_void);
        #[cfg(feature = "qa")]
        pub fn ob_preview_snapshot(view: *mut c_void, path: *const c_char, frames: *mut u64, visible: *mut c_int) -> c_int;
    }
}

#[cfg(target_os = "macos")]
pub struct ChildWindow { view: isize }

#[cfg(target_os = "macos")]
impl ChildWindow {
    pub fn create(parent: isize, x: i32, y: i32, w: i32, h: i32) -> Result<Self, MpvError> {
        let view = unsafe { macos::ob_preview_create(parent as *mut c_void, x as f64, y as f64, w as f64, h as f64) };
        if view.is_null() { return Err(MpvError::Api("无法创建 Mac OpenGL 预览视图".into())); }
        Ok(Self { view: view as isize })
    }
    pub fn hwnd(&self) -> isize { self.view }
    pub fn show(&self, visible: bool) { unsafe { macos::ob_preview_show(self.view as *mut c_void, visible as c_int); } }
    pub fn set_rect(&self, x: i32, y: i32, w: i32, h: i32) {
        unsafe { macos::ob_preview_rect(self.view as *mut c_void, x as f64, y as f64, w as f64, h as f64); }
    }
    #[cfg(feature = "qa")]
    pub fn snapshot(&self, path: &str) -> Result<(u64, bool), String> {
        let p = CString::new(path).map_err(|e| e.to_string())?;
        let (mut frames, mut visible) = (0, 0);
        let rc = unsafe { macos::ob_preview_snapshot(self.view as *mut c_void, p.as_ptr(), &mut frames, &mut visible) };
        if rc < 0 { return Err("Native preview snapshot failed".into()); }
        Ok((frames, visible != 0))
    }
}

#[cfg(target_os = "macos")]
impl Drop for ChildWindow {
    fn drop(&mut self) { unsafe { macos::ob_preview_destroy(self.view as *mut c_void); } }
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::sync::Once;

    pub type Hwnd = isize;

    #[repr(C)]
    pub struct WndClassW {
        pub style: u32,
        pub lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        pub cb_cls_extra: i32,
        pub cb_wnd_extra: i32,
        pub h_instance: isize,
        pub h_icon: isize,
        pub h_cursor: isize,
        pub hbr_background: isize,
        pub lpsz_menu_name: *const u16,
        pub lpsz_class_name: *const u16,
    }

    extern "system" {
        pub fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: Hwnd,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        pub fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        pub fn DestroyWindow(hwnd: Hwnd) -> i32;
        pub fn RegisterClassW(cls: *const WndClassW) -> u16;
        pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize;
        pub fn SetCursor(cursor: isize) -> isize;
        pub fn LoadCursorW(instance: isize, name: *const u16) -> isize;
        pub fn GetModuleHandleW(name: *const u16) -> isize;
    }

    pub const WS_CHILD: u32 = 0x4000_0000;
    pub const WS_VISIBLE: u32 = 0x1000_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    pub const SW_SHOW: i32 = 5;
    pub const SW_HIDE: i32 = 0;
    pub const HWND_TOP: Hwnd = 0;
    pub const SWP_NOZORDER: u32 = 0x0004;
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    pub const WM_SETCURSOR: u32 = 0x0020;
    /// 预定义光标 ID（MAKEINTRESOURCE）
    pub const IDC_ARROW: usize = 32512;

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 预览窗口的窗口过程。
    ///
    /// 关键：必须处理 `WM_SETCURSOR` 并**返回 TRUE**。
    /// 用内置 `STATIC` 类时它返回 FALSE，光标就不会被刷新，
    /// 一旦之前被设成 `IDC_WAIT`（转圈）就会一直卡在那里。
    unsafe extern "system" fn preview_wnd_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        if msg == WM_SETCURSOR {
            let arrow = LoadCursorW(0, IDC_ARROW as *const u16);
            SetCursor(arrow);
            return 1;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }

    /// 注册（幂等）预览窗口类，返回类名。
    pub fn ensure_class() -> Vec<u16> {
        static ONCE: Once = Once::new();
        let name = wide("OpenJoinCutPreview");
        ONCE.call_once(|| unsafe {
            let cls = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(preview_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: GetModuleHandleW(std::ptr::null()),
                h_icon: 0,
                h_cursor: LoadCursorW(0, IDC_ARROW as *const u16),
                hbr_background: 0,
                lpsz_menu_name: std::ptr::null(),
                lpsz_class_name: name.as_ptr(),
            };
            RegisterClassW(&cls);
        });
        name
    }
}

#[cfg(target_os = "windows")]
pub struct ChildWindow {
    hwnd: isize,
}

#[cfg(target_os = "windows")]
impl ChildWindow {
    pub fn create(parent: isize, x: i32, y: i32, w: i32, h: i32) -> Result<Self, MpvError> {
        use win32::*;
        let class = ensure_class();
        let title = wide("mpv-preview");
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                x,
                y,
                w.max(1),
                h.max(1),
                parent,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if hwnd == 0 {
            return Err(MpvError::Api("创建预览子窗口失败".into()));
        }
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            // 提到 Z 序最顶层：WebView2 也是子窗口，后建的才能盖在它上面
            SetWindowPos(hwnd, HWND_TOP, x, y, w.max(1), h.max(1), SWP_NOACTIVATE);
        }
        Ok(Self { hwnd })
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// 显示/隐藏。弹模态框时必须隐藏 —— 原生子窗口永远盖在 HTML 之上。
    pub fn show(&self, visible: bool) {
        use win32::*;
        unsafe { ShowWindow(self.hwnd, if visible { SW_SHOW } else { SW_HIDE }) };
    }

    pub fn set_rect(&self, x: i32, y: i32, w: i32, h: i32) {
        use win32::*;
        unsafe {
            SetWindowPos(
                self.hwnd,
                0,
                x,
                y,
                w.max(1),
                h.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }
}

#[cfg(target_os = "windows")]
impl Drop for ChildWindow {
    fn drop(&mut self) {
        unsafe {
            win32::DestroyWindow(self.hwnd);
        }
    }
}

/* --------------------------- 非 Windows --------------------------- */

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub struct ChildWindow {
    hwnd: isize,
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
impl ChildWindow {
    pub fn create(_parent: isize, _x: i32, _y: i32, _w: i32, _h: i32) -> Result<Self, MpvError> {
        Err(MpvError::Unsupported(
            "macOS 预览需把 Tauri 的 NSView 指针传给 --wid，尚未验证".into(),
        ))
    }
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }
    pub fn show(&self, _visible: bool) {}
    pub fn set_rect(&self, _x: i32, _y: i32, _w: i32, _h: i32) {}
}
