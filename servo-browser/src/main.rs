#![cfg_attr(windows, windows_subsystem = "windows")]
mod checks;
#[cfg(windows)]
mod import;
mod dnr;
mod ext;
mod ext_host;
mod input;
mod netfilter;
#[cfg(windows)]
mod sampler;
mod toolbar;
use euclid::{
    Scale,
    default::{Point2D, Rect, Size2D},
};
use serde_json::{Value, json};
use servo::{
    InputEvent, OffscreenRenderingContext, RenderingContext, Servo, ServoBuilder, WebView,
    WebViewBuilder, WebViewDelegate, WindowRenderingContext,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;
use webrender_api::units::{DeviceIntPoint, DeviceIntRect, DeviceIntSize, DevicePoint};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::{Window, WindowId},
};

#[derive(Debug)]
enum Wake {
    Servo,
}
#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>, Arc<AtomicBool>);
impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        if !self.1.swap(true, Ordering::AcqRel) {
            let _ = self.0.send_event(Wake::Servo);
        }
    }
}

struct Delegate {
    updates: RefCell<Vec<(servo::WebViewId, &'static str, Value)>>,
    window: Rc<Window>,
    popups: RefCell<Vec<(servo::WebViewId, servo::CreateNewWebViewRequest)>>,
    gesture: Cell<Option<(servo::WebViewId, Instant, bool)>>,
    closed: RefCell<Vec<servo::WebViewId>>,
    crashed: RefCell<Vec<servo::WebViewId>>,
    dirty: Cell<bool>,
    ext: Rc<ext::Extensions>,
}

/// Apps a page may open through a link after a click, as Chrome does once
/// the user allows it. Anything else (ms-msdt:, search-ms:, file:) is refused.
const EXTERNAL: &[&str] = &[
    "roblox-player", "roblox", "roblox-studio", "roblox-studio-auth", "steam", "mailto",
    "tel", "discord", "spotify", "zoommtg", "msteams", "slack",
];

fn open_external(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .spawn();
}

/// Ask before something that can't be undone, like production zro does.
pub fn confirm(window: &Window, title: &str, text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use winit::raw_window_handle::RawWindowHandle;
        let owner = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as _,
            _ => std::ptr::null_mut(),
        };
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (t, b) = (wide(title), wide(text));
        return MessageBoxW(owner, b.as_ptr(), t.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2)
            == IDYES;
    }
    #[allow(unreachable_code)]
    false
}

/// The monitor the window is on and the window's outer rectangle, in device
/// pixels, for `screen.*`, `outerWidth`, `screenX` and the like. Servo asked
/// for these on every call and blocked the page's script thread until this
/// thread answered, which zro never did, so pages saw a 0x0 screen. They are
/// published whenever they change and read by the script thread directly.
fn publish_screen_geometry(window: &Window) {
    let (Ok(position), size) = (window.outer_position(), window.outer_size()) else {
        return;
    };
    let window_rect = DeviceIntRect::from_origin_and_size(
        DeviceIntPoint::new(position.x, position.y),
        DeviceIntSize::new(size.width as i32, size.height as i32),
    );
    let Some((screen, available)) = monitor_sizes(window) else {
        return;
    };
    script::set_embedder_screen_geometry(servo::ScreenGeometry {
        size: screen,
        available_size: available,
        window_rect,
    });
}

/// Let presenting a frame return at once instead of waiting for the display's
/// next refresh. ANGLE's default swap interval of 1 held this thread in
/// `present` for most of a refresh after every frame, and this thread also
/// answers Servo (navigation, zro's own pages, the UI's requests), so pages
/// waited on it. The desktop compositor still shows whole frames in step with
/// the display, so there is no tearing; `Browser::frame` keeps the frame rate
/// at the display's.
fn present_without_waiting() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name: Vec<u16> = "libEGL.dll".encode_utf16().chain([0]).collect();
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return;
        }
        let (Some(current), Some(interval)) = (
            GetProcAddress(module, c"eglGetCurrentDisplay".as_ptr().cast()),
            GetProcAddress(module, c"eglSwapInterval".as_ptr().cast()),
        ) else {
            return;
        };
        let current: unsafe extern "system" fn() -> *mut std::ffi::c_void =
            std::mem::transmute(current);
        let interval: unsafe extern "system" fn(*mut std::ffi::c_void, i32) -> u32 =
            std::mem::transmute(interval);
        let display = current();
        if !display.is_null() {
            interval(display, 0);
        }
    }
}

/// How long one refresh of the window's display takes.
fn refresh_interval(window: &Window) -> Duration {
    let mhz = window
        .current_monitor()
        .and_then(|m| m.refresh_rate_millihertz())
        .filter(|&mhz| mhz >= 24_000)
        .unwrap_or(60_000);
    Duration::from_nanos(1_000_000_000_000 / mhz as u64)
}

/// The window's monitor and its work area (without the taskbar).
#[cfg(windows)]
fn monitor_sizes(window: &Window) -> Option<(DeviceIntSize, DeviceIntSize)> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use winit::raw_window_handle::RawWindowHandle;
    let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let size = |r: windows_sys::Win32::Foundation::RECT| {
        DeviceIntSize::new(r.right - r.left, r.bottom - r.top)
    };
    unsafe {
        let monitor = MonitorFromWindow(h.hwnd.get() as _, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        Some((size(info.rcMonitor), size(info.rcWork)))
    }
}

#[cfg(not(windows))]
fn monitor_sizes(window: &Window) -> Option<(DeviceIntSize, DeviceIntSize)> {
    let s = window.current_monitor()?.size();
    let s = DeviceIntSize::new(s.width as i32, s.height as i32);
    Some((s, s))
}

/// System memory for the tab scheduler, and this process's own use.
pub fn memory_sample() -> Value {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{ProcessStatus::*, SystemInformation::*, Threading::*};
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        let mut p: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        p.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let own = K32GetProcessMemoryInfo(GetCurrentProcess(), (&mut p as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), p.cb) != 0;
        if GlobalMemoryStatusEx(&mut m) != 0 {
            return json!({
                "total_mb": m.ullTotalPhys / 1048576,
                "available_mb": m.ullAvailPhys / 1048576,
                "process_mb": if own { p.WorkingSetSize as u64 / 1048576 } else { 0 },
                "private_mb": if own { p.PrivateUsage as u64 / 1048576 } else { 0 },
            });
        }
    }
    Value::Null
}

impl Delegate {
    /// Apply extension network rules to one request that reached this
    /// thread (most are decided on the network runtime, see netfilter.rs).
    fn filter(&self, v: &WebView, load: servo::WebResourceLoad) {
        let outcome = netfilter::decide(v.id(), load.request(), true);
        let url = load.request().url.as_url().clone();
        match outcome {
            dnr::Outcome::None => {}
            dnr::Outcome::Block => {
                let response = servo::WebResourceResponse::new(url.clone());
                load.intercept(response).cancel();
            }
            dnr::Outcome::Redirect(to) => {
                let mut response = servo::WebResourceResponse::new(url.clone());
                response.status_code = http::StatusCode::TEMPORARY_REDIRECT;
                if let Ok(h) = http::HeaderValue::from_str(&to) {
                    response.headers.insert(http::header::LOCATION, h);
                }
                load.intercept(response).finish();
            }
            dnr::Outcome::ExtensionPath(id, path) => {
                self.ext.serve_own(&id, &path, load);
            }
        }
    }
}

impl WebViewDelegate for Delegate {
    fn request_create_new(&self, parent: WebView, request: servo::CreateNewWebViewRequest) {
        // Consume one recent pointer gesture; never open a window outside zro.
        if self.gesture.get().is_some_and(|(id, time, _)| {
            id == parent.id() && time.elapsed() < Duration::from_secs(1)
        }) && self.popups.borrow().is_empty()
        {
            self.popups.borrow_mut().push((parent.id(), request));
        }
    }
    /// The link under the pointer changed: connect to its server while the user
    /// decides, so a click does not wait for the connection. No request is
    /// sent, and an unused connection closes after a few seconds.
    fn notify_status_text_changed(&self, _: WebView, status: Option<String>) {
        if let Some(url) = status.and_then(|s| Url::parse(&s).ok()) {
            net::connector::preconnect_url(&url);
        }
    }
    fn request_navigation(&self, v: WebView, r: servo::NavigationRequest) {
        let scheme = r.url.scheme();
        if matches!(scheme, "https" | "http" | "about" | "data" | "blob") {
            return;
        }
        let clicked = self.gesture.get().is_some_and(|(id, time, _)| {
            id == v.id() && time.elapsed() < Duration::from_secs(10)
        });
        if clicked && EXTERNAL.contains(&scheme) {
            open_external(r.url.as_str());
        }
        r.deny();
    }
    fn show_console_message(&self, v: WebView, level: servo::ConsoleLogLevel, message: String) {
        if let Some(rest) = message.strip_prefix("\u{1}zx\u{1}") {
            if let Ok(m) = serde_json::from_str::<Value>(rest) {
                if m["s"].as_str() == Some(self.ext.secret.as_str()) {
                    self.ext.inbox.borrow_mut().push((v, m));
                }
            }
            return;
        }
        if self.ext.console {
            eprintln!("[{level:?}] {message}");
        }
    }
    fn notify_new_frame_ready(&self, _: WebView) {
        self.dirty.set(true);
        self.window.request_redraw();
    }
    fn load_web_resource(&self, v: WebView, load: servo::WebResourceLoad) {
        let host = load.request().url.as_url().host_str().unwrap_or("");
        if host.ends_with(ext::SUFFIX) {
            self.ext.serve(&v, load);
        } else if host == "zro-new.invalid" {
            toolbar::new_tab(load);
        } else {
            self.filter(&v, load);
        }
    }
    fn notify_page_title_changed(&self, v: WebView, title: Option<String>) {
        if let Some(title) = title {
            self.updates
                .borrow_mut()
                .push((v.id(), "page-title", json!({"title":title})));
        }
    }
    fn notify_url_changed(&self, v: WebView, url: Url) {
        netfilter::set_page(v.id(), url.host_str());
        self.updates.borrow_mut().push((
            v.id(),
            "page-navigated",
            json!({"url":toolbar::external(&url)}),
        ));
    }
    fn notify_load_status_changed(&self, v: WebView, status: servo::LoadStatus) {
        let name = match status {
            servo::LoadStatus::Started => "page-loading",
            servo::LoadStatus::Complete => "page-loaded",
            servo::LoadStatus::Stopped => "page-load-failed",
            _ => return,
        };
        self.updates.borrow_mut().push((
            v.id(),
            name,
            json!({"url":v.url().as_ref().map(toolbar::external).unwrap_or("about:blank")}),
        ));
    }
    fn notify_closed(&self, v: WebView) {
        netfilter::forget(v.id());
        self.closed.borrow_mut().push(v.id());
        self.window.request_redraw();
    }
    fn notify_crashed(&self, v: WebView, reason: String, _: Option<String>) {
        eprintln!("Servo page error: {reason}");
        self.crashed.borrow_mut().push(v.id());
        self.updates
            .borrow_mut()
            .push((v.id(), "page-load-failed", json!({})));
        self.window.request_redraw();
    }
}
struct Browser {
    tabs: Vec<WebView>,
    active: usize,
    ids: Vec<String>,
    ui: WebView,
    chrome: Rc<toolbar::Shell>,
    layout: toolbar::Layout,
    ui_surface: Rc<OffscreenRenderingContext>,
    ui_focus: bool,
    over_ui: bool,
    capture: Option<bool>,
    quit: bool,
    pending_popup: Option<(WebView, bool)>,
    startup: Option<Url>,
    delegate: Rc<Delegate>,
    servo: Servo,
    surface: Rc<OffscreenRenderingContext>,
    parent: Rc<WindowRenderingContext>,
    window: Rc<Window>,
    pointer: DevicePoint,
    mods: ModifiersState,
    test: Option<checks::Check>,
    ext: Rc<ext::Extensions>,
    host: ext_host::Host,
    /// One refresh of the window's display, the shortest time between frames.
    frame_interval: Duration,
    last_frame: Instant,
    /// A frame asked for before its slot came up, drawn when it does.
    frame_due: Option<Instant>,
}
fn blank() -> Url {
    Url::parse("about:blank").unwrap()
}
fn destination(text: &str) -> Option<Url> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    if s == "about:blank" {
        return Some(blank());
    }
    // A non-web URI must not turn into a search carrying file paths or
    // application-specific payloads.
    if let Some((scheme, _)) = s.split_once(':') {
        if !scheme.is_empty()
            && !scheme.eq_ignore_ascii_case("localhost")
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-'))
        {
            return None;
        }
    }
    if s.contains("://")
        || (s.contains('.') || s.starts_with("localhost:")) && !s.contains(char::is_whitespace)
    {
        let address = if s.contains("://") {
            s.to_owned()
        } else {
            format!("https://{s}")
        };
        let url = Url::parse(&address).ok()?;
        return (matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none())
        .then_some(url);
    }
    let mut url = Url::parse("https://www.google.com/search").unwrap();
    url.query_pairs_mut().append_pair("q", s);
    Some(url)
}

/// Site data (cookies, storage, HSTS) for the Servo preview lives in its own
/// profile, apart from production zro, so sign-ins, consent choices and the
/// frontend's settings (including the search engine) survive restarts.
/// `--private` and the engine checks use throwaway storage instead.
/// `ZRO_SERVO_PROFILE` points it elsewhere, for tests.
fn profile_dir() -> Option<std::path::PathBuf> {
    let dir = profile_path()?;
    std::fs::create_dir_all(&dir).ok()?;
    wait_for_profile(&dir);
    Some(dir)
}

/// Site data is read at start and written at exit, after the window has
/// gone. A browser opened again at once would read the cookies of the one
/// still writing them, and later overwrite its sign-ins. An exiting instance
/// holds `profile/lock` while it writes (`hold_profile_for_exit`); a starting
/// one waits up to 5 seconds for that. A running instance holds nothing, so
/// a second window opens at once, as before.
fn wait_for_profile(dir: &std::path::Path) {
    // Taken and released at once: only an exiting browser keeps it.
    let _ = profile_lock(dir);
}

/// Holds `profile/lock` until the process ends; see `wait_for_profile`.
/// Another browser still writing is waited for, up to 5 seconds.
fn hold_profile_for_exit() {
    static HELD: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    if let Some(file) = profile_path().and_then(|dir| profile_lock(&dir)) {
        let _ = HELD.set(file);
    }
}

/// `profile/lock`, locked, once no other browser holds it, or `None` after
/// 5 seconds: a browser that never lets go must not stop this one.
fn profile_lock(dir: &std::path::Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("lock"))
        .ok()?;
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(20))
            },
            Err(_) => return None,
        }
    }
    None
}

fn profile_path() -> Option<std::path::PathBuf> {
    Some(match std::env::var_os("ZRO_SERVO_PROFILE") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("zro-servo")
            .join("profile"),
    })
}

/// First command-line argument that is not a `--flag`.
fn startup_target() -> Option<String> {
    std::env::args().skip(1).find(|a| !a.starts_with("--"))
}

/// Web platform features Servo 0.9 ships behind preferences. These are the
/// ones common sites feature-detect and rely on (lazy loading, web fonts,
/// constructable stylesheets, IndexedDB, modern CSS layout). APIs that need
/// embedder UI this shell does not have (notifications, clipboard prompts,
/// geolocation) stay off.
fn web_preferences(profile: Option<&std::path::Path>) -> servo::Preferences {
    servo::Preferences {
        network_local_directory_listing_enabled: false,
        // Bodies kept in RAM; the disk cache below holds the rest, so a large
        // in-memory cache would only cost memory.
        network_http_cache_size: 512,
        // Persistent HTTP cache (SQLite, LRU by size) so a repeat visit
        // reads scripts, styles and images from disk instead of the network.
        network_http_disk_cache: profile
            .map(|p| p.join("http-cache.sqlite3").to_string_lossy().into_owned())
            .unwrap_or_default(),
        network_http_disk_cache_size: 256 * 1024 * 1024,
        // Servo keeps up to 20 earlier pages per tab fully alive for Back.
        // Keep the two most recent ones, like a small back/forward cache;
        // older entries reload, mostly from the disk cache.
        session_history_max_length: 2,
        // Style and layout run on a thread pool. Servo's default of 3 leaves
        // most of a modern CPU idle; half the logical cores, up to 8, cut the
        // first layout of a large page (Wikipedia) by about 20% in our tests.
        layout_threads: std::thread::available_parallelism()
            .map(|n| (n.get() as u64 / 2).clamp(3, 8))
            .unwrap_or(3),
        // Compile external classic scripts on SpiderMonkey's helper threads
        // while the page keeps parsing, instead of on the script thread when
        // each one runs. Same execution order and errors in our tests;
        // DOMContentLoaded about 2.5x sooner on YouTube and vuejs.org.
        dom_script_asynch: true,
        // WebRender keys for a page's images come in batches, each a round
        // trip through the window thread and the page's script thread; 10 at
        // a time made image-heavy pages (YouTube) wait for several.
        image_key_batch_size: 64,
        dom_webgl2_enabled: true,
        dom_adoptedstylesheet_enabled: true,
        dom_fontface_enabled: true,
        dom_intersection_observer_enabled: true,
        dom_indexeddb_enabled: true,
        dom_composition_event_enabled: true,
        dom_exec_command_enabled: true,
        dom_visual_viewport_enabled: true,
        // Web Animations: `Element.animate()`, `getAnimations()` (zro patches:
        // servo-script dom/animations, stylo script-driven animations).
        dom_web_animations_enabled: true,
        dom_offscreen_canvas_enabled: true,
        dom_permissions_enabled: true,
        dom_storage_manager_api_enabled: true,
        layout_css_aspect_ratio_enabled: true,
        layout_css_columns_enabled: true,
        layout_css_container_queries_enabled: true,
        layout_css_backdrop_filter_enabled: true,
        layout_css_font_variations_enabled: true,
        layout_css_webkit_text_fill_color_enabled: true,
        ..Default::default()
    }
}

impl Browser {
    fn new(el: &ActiveEventLoop, waker: Waker) -> Self {
        let test = checks::Check::from_args();
        let window = Rc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title("zro  /  Servo preview")
                    .with_visible(
                        test.is_none() || std::env::var_os("ZRO_CAPTURE_VISIBLE").is_some(),
                    )
                    .with_decorations(false)
                    .with_inner_size(LogicalSize::new(1260., 800.))
                    .with_min_inner_size(LogicalSize::new(690., 360.)),
            )
            .unwrap(),
        );
        let parent = Rc::new(
            WindowRenderingContext::new(
                el.display_handle().unwrap(),
                window.window_handle().unwrap(),
                window.inner_size(),
            )
            .expect("OpenGL window"),
        );
        parent.make_current().unwrap();
        present_without_waiting();
        let frame_interval = refresh_interval(&window);
        let layout = toolbar::Layout::default();
        let surface = Rc::new(parent.offscreen_context(layout.size(&window)));
        let ui_surface = Rc::new(parent.offscreen_context(window.inner_size()));
        let mut opts = servo::Opts::default();
        let private = test.as_ref().is_some_and(|t| !t.uses_profile())
            || std::env::args().any(|a| a == "--private");
        opts.config_dir = if private { None } else { profile_dir() };
        opts.temporary_storage = opts.config_dir.is_none();
        // Diagnosis: ZRO_SERVO_TIME_PROFILE=<file> writes Servo's per-category
        // time profile (script, layout, style, painting) there, and
        // ZRO_SERVO_TIME_TRACE=<file.html> the same events as a timeline.
        if let Some(path) = std::env::var_os("ZRO_SERVO_TIME_PROFILE") {
            opts.time_profiling = Some(servo::OutputOptions::FileName(
                path.to_string_lossy().into_owned(),
            ));
            opts.time_profiler_trace_path = std::env::var("ZRO_SERVO_TIME_TRACE").ok();
        }
        // Engine checks run without extensions; captures and normal runs use
        // the ones production zro has installed.
        let ext = Rc::new(ext::Extensions::load(
            opts.config_dir.clone(),
            test.as_ref().is_none_or(|t| t.uses_profile())
                && !std::env::args().any(|a| a == "--no-extensions"),
        ));
        let mut preferences = web_preferences(opts.config_dir.as_deref());
        // Override for measuring: ZRO_LAYOUT_THREADS=<n>.
        if let Some(n) = std::env::var("ZRO_LAYOUT_THREADS").ok().and_then(|v| v.parse().ok()) {
            preferences.layout_threads = n;
        }
        // Override for measuring: ZRO_PREFS='{"pref_name": value, ...}'.
        if let Ok(json) = std::env::var("ZRO_PREFS") {
            let merged = serde_json::from_str::<serde_json::Value>(&json).and_then(|over| {
                let mut all = serde_json::to_value(&preferences)?;
                if let (Some(all), Some(over)) = (all.as_object_mut(), over.as_object()) {
                    all.extend(over.clone());
                }
                serde_json::from_value(all)
            });
            match merged {
                Ok(merged) => preferences = merged,
                Err(error) => eprintln!("ZRO_PREFS ignored: {error}"),
            }
        }
        netfilter::install();
        publish_screen_geometry(&window);
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences)
            .event_loop_waker(Box::new(waker))
            .build();
        // `--import-zro`: copy production zro's sign-ins (cookies) into this
        // profile once; see import.rs.
        #[cfg(windows)]
        if std::env::args().any(|a| a == "--import-zro") {
            if private {
                eprintln!("--import-zro needs the profile and does nothing with --private");
            } else {
                import::import_zro_cookies(&servo);
            }
        }
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            dirty: Cell::new(true),
            popups: Default::default(),
            updates: Default::default(),
            gesture: Default::default(),
            closed: Default::default(),
            crashed: Default::default(),
            ext: ext.clone(),
        });
        ext.install(&servo);
        let chrome = Rc::new(toolbar::Shell {
            window: window.clone(),
            dirty: Cell::new(true),
            pending: Default::default(),
            commands: Default::default(),
            key_in_flight: Default::default(),
            keys: Default::default(),
        });
        let ui = WebViewBuilder::new(&servo, ui_surface.clone())
            .delegate(chrome.clone())
            .hidpi_scale_factor(Scale::new(window.scale_factor() as f32))
            .url(Url::parse(toolbar::SHELL).unwrap())
            .build();
        netfilter::set_ui_view(ui.id());
        ui.show();
        ui.set_focused(true);
        let startup = if test.is_none() {
            startup_target().and_then(|s| destination(&s))
        } else {
            None
        };
        Self {
            tabs: vec![],
            ids: vec![],
            active: 0,
            layout,
            chrome,
            ui,
            ui_surface,
            ui_focus: true,
            over_ui: true,
            capture: None,
            quit: false,
            pending_popup: None,
            startup,
            delegate,
            servo,
            surface,
            parent,
            window,
            pointer: DevicePoint::new(-1., -1.),
            mods: Default::default(),
            frame_interval,
            last_frame: Instant::now(),
            frame_due: None,
            test,
            ext,
            host: ext_host::Host::new(),
        }
    }

    fn current(&self) -> WebView {
        self.tabs[self.active].clone()
    }
    fn emit(&self, event: &str, payload: Value) {
        self.ui.evaluate_javascript(
            format!("window.__zroEmit?.({},{})", json!(event), payload),
            |_| {},
        );
    }
    fn focus(&mut self, ui: bool) {
        self.ui_focus = ui || self.tabs.is_empty();
        if let Some(page) = self.tabs.get(self.active) {
            page.set_focused(!self.ui_focus);
        }
        self.ui.set_focused(self.ui_focus);
    }
    fn select(&mut self, i: usize) {
        if self.active != i {
            self.current().set_focused(false);
            self.current().hide();
        }
        self.active = i;
        let page = self.current();
        page.show();
        page.resize(self.layout.size(&self.window));
        checks::trace_event(format_args!("select tab {i}"));
        self.focus(false);
        self.delegate.dirty.set(true);
    }
    fn remove(&mut self, i: usize) {
        let old = self.tabs.remove(i);
        self.ids.remove(i);
        old.hide();
        let tab_id = self.ext.tab_id(old.id());
        self.bg_event("tabs.onRemoved", json!([tab_id, {"windowId":1,"isWindowClosing":false}]));
        for h in self.ext.hosts.borrow_mut().values_mut() {
            h.remove(&old.id());
        }
        netfilter::forget(old.id());
        self.ext.tab_ids.borrow_mut().remove(&old.id());
        self.delegate
            .crashed
            .borrow_mut()
            .retain(|v| *v != old.id());
        if self.active > i {
            self.active -= 1;
        } else if self.active == i {
            self.active = i.min(self.tabs.len().saturating_sub(1));
            if self.tabs.is_empty() {
                self.focus(true);
            } else {
                self.select(self.active);
            }
        }
    }
    fn command(&mut self, cmd: &str, args: Value) {
        let id = args["id"].as_str().unwrap_or("");
        let tab = self.ids.iter().position(|t| t == id);
        let ext = self.ext.clone();
        let url = || {
            let s = args["url"].as_str()?;
            if s == "zro://newtab" {
                return Url::parse(toolbar::NEW).ok();
            }
            if s.starts_with("chrome-extension://") || s.contains(ext::SUFFIX) {
                return ext
                    .grant(s)
                    .filter(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| h.ends_with(ext::SUFFIX)));
            }
            let u = Url::parse(s).ok()?;
            (u == blank()
                || (matches!(u.scheme(), "https" | "http")
                    && u.username().is_empty()
                    && u.password().is_none()))
            .then_some(u)
        };
        match cmd {
            "set_layout" => {
                self.layout.bounds = args;
                let size = self.layout.size(&self.window);
                checks::trace_event(format_args!("set_layout {size:?}"));
                for page in &self.tabs {
                    page.resize(size);
                }
                self.delegate.dirty.set(true);
            }
            "set_overlays" => self.layout.overlays = args["rects"].clone(),
            "create_browser_tab" if !id.is_empty() => {
                if let Some(i) = tab {
                    self.remove(i);
                }
                let Some(u) = url() else { return };
                let page = WebViewBuilder::new(&self.servo, self.surface.clone())
                    .delegate(self.delegate.clone())
                    .user_content_manager(self.ext.install_once(&self.servo))
                    .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
                    .url(u)
                    .build();
                page.hide();
                self.tabs.push(page);
                self.ids.push(id.to_string());
                if self.tabs.len() == 1 || args["background"] != true {
                    self.select(self.tabs.len() - 1);
                }
                if let Some(u) = self.startup.take() {
                    self.emit("open-url", json!({"url":u.as_str()}));
                }
            }
            "switch_browser_tab" => {
                if let Some(i) = tab {
                    self.select(i)
                }
            }
            "close_browser_tab" | "hibernate_tab" => {
                if let Some(i) = tab {
                    self.remove(i)
                }
            }
            "navigate_tab" => {
                if let (Some(i), Some(u)) = (tab, url()) {
                    if i == self.active {
                        self.focus(false);
                    }
                    self.tabs[i].load(u);
                }
            }
            "go_back" | "go_forward" | "reload_tab" => {
                if let Some(v) = self.tabs.get(self.active) {
                    match cmd {
                        "go_back" if v.can_go_back() => {
                            v.go_back(1);
                        }
                        "go_forward" if v.can_go_forward() => {
                            v.go_forward(1);
                        }
                        "reload_tab" => {
                            v.reload();
                        }
                        _ => (),
                    }
                }
            }
            "focus_main" => self.focus(true),
            "start_drag" => {
                let _ = self.window.drag_window();
                self.capture = None;
            }
            "maximize_window" => self.window.set_maximized(!self.window.is_maximized()),
            "minimize_window" => self.window.set_minimized(true),
            "close_window" => self.quit = true,
            "error" => eprintln!("Chrome error: {}", args["message"]),
            "call" => {
                let name = args["cmd"].as_str().unwrap_or("").to_string();
                let result = if name == "remove_extension" {
                    let ext_id = args["args"]["extId"].as_str().unwrap_or("");
                    let label = self
                        .ext
                        .list
                        .borrow()
                        .iter()
                        .find(|x| x.id == ext_id)
                        .map(|x| x.name.clone())
                        .unwrap_or_else(|| ext_id.to_string());
                    if confirm(
                        &self.window,
                        "Remove extension?",
                        &format!("Remove \"{label}\" from the Servo preview? Its settings here are deleted. Production zro keeps its copy."),
                    ) {
                        self.ui_call(&name, &args["args"])
                    } else {
                        Ok(json!(false))
                    }
                } else {
                    self.ui_call(&name, &args["args"])
                };
                let (ok, value) = match result {
                    Ok(v) => (true, v),
                    Err(e) => (false, json!(e)),
                };
                self.ui.evaluate_javascript(
                    format!("window.__zroReply?.({},{ok},{value})", args["n"]),
                    |_| {},
                );
            }
            _ => (),
        }
        self.window.request_redraw();
    }

    fn process(&mut self) {
        self.servo.spin_event_loop();
        if self.chrome.pending.take() {
            let chrome = self.chrome.clone();
            self.ui
                .evaluate_javascript("JSON.stringify(window.__zroDrain?.()||[])", move |r| {
                    if let Ok(servo::JSValue::String(s)) = r {
                        if let Ok(list) = serde_json::from_str::<Vec<(String, Value)>>(&s) {
                            chrome.commands.borrow_mut().extend(list);
                        }
                    }
                });
        }
        for (cmd, args) in self.chrome.commands.take() {
            self.command(&cmd, args);
        }
        for id in self.delegate.closed.take() {
            if let Some(i) = self.tabs.iter().position(|t| t.id() == id) {
                self.emit(
                    "page-closed",
                    json!({"id":self.ids[i],"active":i==self.active}),
                );
            }
        }
        for (source, request) in self.delegate.popups.take() {
            if !self.tabs.get(self.active).is_some_and(|v| v.id() == source) {
                continue;
            }
            let Some((_, _, background)) = self.delegate.gesture.take() else {
                continue;
            };
            let v = request
                .builder(self.surface.clone())
                .delegate(self.delegate.clone())
                .user_content_manager(self.ext.install_once(&self.servo))
                .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
                .build();
            v.hide();
            self.pending_popup = Some((v, background));
        }
        for (id, event, mut payload) in self.delegate.updates.take() {
            self.page_event(id, event);
            if let Some(i) = self.tabs.iter().position(|v| v.id() == id) {
                payload["id"] = json!(self.ids[i]);
                self.emit(event, payload);
            } else if let Some((v, background)) = &self.pending_popup {
                if v.id() == id
                    && event == "page-navigated"
                    && v.url()
                        .is_some_and(|u| matches!(u.scheme(), "https" | "http"))
                {
                    self.emit(
                        "open-url",
                        json!({"url":payload["url"],"background":background}),
                    );
                    self.pending_popup = None;
                }
            }
        }
        // After navigation updates, so a new page's scripts register after
        // the old page's registrations are cleared.
        self.ext_process();
    }

    /// Draw now, or when the frame slot comes up if the last frame is less
    /// than a display refresh old. Presenting does not wait for the display
    /// (`present_without_waiting`), so this is what holds frames to its rate.
    fn frame(&mut self) {
        let slot = self.last_frame + self.frame_interval;
        if Instant::now() >= slot {
            self.frame_due = None;
            self.draw();
        } else {
            self.frame_due = Some(slot);
        }
    }
    fn draw(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.parent.make_current().is_err() {
            return;
        }
        if self.chrome.dirty.take() {
            checks::trace_event(format_args!("paint ui"));
            self.ui.paint();
        }
        if let Some(page) = self.tabs.get(self.active) {
            if self.delegate.dirty.take() {
                checks::trace_event(format_args!("paint tab {}", self.active));
                page.paint();
            }
        }
        self.parent.prepare_for_rendering();
        if let Some(blit) = self.ui_surface.render_to_parent_callback() {
            blit(
                &self.parent.glow_gl_api(),
                Rect::new(
                    Point2D::zero(),
                    Size2D::new(size.width as i32, size.height as i32),
                ),
            );
        }
        if !self.tabs.is_empty() {
            let gl = self.parent.glow_gl_api();
            let h = size.height as i32;
            let r = self.layout.rect(&self.window);
            // All three contexts belong to this window. Copy the content
            // viewport, then put chrome overlays back at their original pixels.
            use glow::HasContext;
            unsafe {
                let target = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
                gl.disable(glow::SCISSOR_TEST);
                self.surface.prepare_for_rendering();
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target);
                gl.blit_framebuffer(
                    0,
                    0,
                    r.width(),
                    r.height(),
                    r.min_x(),
                    r.min_y(),
                    r.max_x(),
                    r.max_y(),
                    glow::COLOR_BUFFER_BIT,
                    glow::NEAREST,
                );
                self.ui_surface.prepare_for_rendering();
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target);
                for cover in self.layout.covers(&self.window) {
                    let (x, y, x2, y2) = (
                        cover.min_x(),
                        h - cover.max_y(),
                        cover.max_x(),
                        h - cover.min_y(),
                    );
                    gl.blit_framebuffer(
                        x,
                        y,
                        x2,
                        y2,
                        x,
                        y,
                        x2,
                        y2,
                        glow::COLOR_BUFFER_BIT,
                        glow::NEAREST,
                    );
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            }
        }
        use winit::window::CursorIcon as Icon;
        self.window
            .set_cursor(match self.target(self.over_ui).cursor() {
                servo::Cursor::Pointer => Icon::Pointer,
                servo::Cursor::Text => Icon::Text,
                servo::Cursor::Grab => Icon::Grab,
                servo::Cursor::Grabbing => Icon::Grabbing,
                servo::Cursor::Crosshair => Icon::Crosshair,
                servo::Cursor::Wait => Icon::Wait,
                _ => Icon::Default,
            });
        if let Some(t) = &mut self.test {
            t.frame(&self.parent);
        }
        self.parent.present();
        self.last_frame = Instant::now();
    }
    fn target(&self, ui: bool) -> WebView {
        if ui || self.tabs.is_empty() {
            self.ui.clone()
        } else {
            self.current()
        }
    }
    fn point(&self, ui: bool) -> DevicePoint {
        let r = self.layout.rect(&self.window);
        if ui {
            self.pointer
        } else {
            DevicePoint::new(
                self.pointer.x - r.min_x() as f32,
                self.pointer.y - (self.window.inner_size().height as i32 - r.max_y()) as f32,
            )
        }
    }
    fn on_ui(&self) -> bool {
        if let Some(capture) = self.capture {
            return capture;
        }
        let p = self.point(false);
        let r = self.layout.rect(&self.window);
        self.tabs.is_empty()
            || p.x < 0.
            || p.y < 0.
            || p.x >= r.width() as f32
            || p.y >= r.height() as f32
            || self
                .layout
                .covers(&self.window)
                .any(|c| c.contains(Point2D::new(self.pointer.x as i32, self.pointer.y as i32)))
    }
    fn shortcut(&self, key: &Key) -> Option<&'static str> {
        let ctrl = self.mods.control_key();
        match key {
            Key::Character(k) if ctrl => match k.to_ascii_lowercase().as_str() {
                "h" => Some("history"),
                "j" => Some("downloads"),
                "," => Some("settings"),
                "t" => Some("new-tab"),
                "l" => Some("focus-url"),
                "w" => Some("close-tab"),
                "r" => Some("reload"),
                _ => None,
            },
            Key::Named(NamedKey::ArrowUp) if ctrl => Some("prev-tab"),
            Key::Named(NamedKey::ArrowDown) if ctrl => Some("next-tab"),
            Key::Named(NamedKey::Tab) if ctrl => Some(if self.mods.shift_key() {
                "prev-tab"
            } else {
                "next-tab"
            }),
            Key::Named(NamedKey::ArrowLeft) if self.mods.alt_key() => Some("go_back"),
            Key::Named(NamedKey::ArrowRight) if self.mods.alt_key() => Some("go_forward"),
            Key::Named(NamedKey::F5) => Some("reload"),
            _ => None,
        }
    }

    fn event(&mut self, event: WindowEvent, el: &ActiveEventLoop) {
        if let WindowEvent::KeyboardInput { event: k, .. } = &event {
            if let Some(combo) = self.shortcut(&k.logical_key) {
                if k.state.is_pressed() && !k.repeat {
                    if combo.starts_with("go_") {
                        self.command(combo, Value::Null);
                    } else {
                        self.emit("shortcut", json!({"combo":combo}));
                    }
                }
                return;
            }
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.frame(),
            WindowEvent::Moved(_) => {
                publish_screen_geometry(&self.window);
                self.frame_interval = refresh_interval(&self.window);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                publish_screen_geometry(&self.window);
                self.frame_interval = refresh_interval(&self.window);
                let size = self.window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                self.parent.resize(size);
                checks::trace_event(format_args!("window resized {size:?}"));
                let scale = Scale::new(self.window.scale_factor() as f32);
                self.ui.set_hidpi_scale_factor(scale);
                self.ui.resize(size);
                for t in &self.tabs {
                    t.set_hidpi_scale_factor(scale);
                    t.resize(self.layout.size(&self.window));
                }
                self.chrome.dirty.set(true);
                self.delegate.dirty.set(true);
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::Focused(f) => {
                self.target(self.ui_focus).set_focused(f);
                if !f {
                    self.capture = None;
                    self.mods = Default::default();
                }
            }
            WindowEvent::CursorLeft { .. } if self.capture.is_none() => {
                self.pointer = DevicePoint::new(-1., -1.);
                self.target(self.over_ui)
                    .notify_input_event(InputEvent::MouseLeftViewport(Default::default()));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = DevicePoint::new(position.x as f32, position.y as f32);
                let ui = self.on_ui();
                if ui != self.over_ui {
                    self.target(self.over_ui)
                        .notify_input_event(InputEvent::MouseLeftViewport(Default::default()));
                    self.over_ui = ui;
                }
                self.target(ui).notify_input_event(InputEvent::MouseMove(
                    servo::MouseMoveEvent::new(self.point(ui).into()),
                ));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let ui = self.on_ui();
                let v = self.target(ui);
                if button == MouseButton::Left {
                    self.capture = state.is_pressed().then_some(ui);
                }
                if state.is_pressed() {
                    if !ui {
                        self.delegate.gesture.set(Some((
                            v.id(),
                            Instant::now(),
                            button == MouseButton::Middle || self.mods.control_key(),
                        )));
                    }
                    self.focus(ui);
                }
                let b = match button {
                    MouseButton::Left => servo::MouseButton::Primary,
                    MouseButton::Right => servo::MouseButton::Secondary,
                    MouseButton::Middle => servo::MouseButton::Auxiliary,
                    MouseButton::Back | MouseButton::Forward => {
                        if state.is_pressed() {
                            self.command(
                                if button == MouseButton::Back {
                                    "go_back"
                                } else {
                                    "go_forward"
                                },
                                Value::Null,
                            );
                        }
                        return;
                    }
                    MouseButton::Other(id) => servo::MouseButton::Other(id),
                };
                let a = if state == ElementState::Pressed {
                    servo::MouseButtonAction::Down
                } else {
                    servo::MouseButtonAction::Up
                };
                v.notify_input_event(InputEvent::MouseButton(servo::MouseButtonEvent::new(
                    a,
                    b,
                    self.point(ui).into(),
                )));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let ui = self.on_ui();
                let v = self.target(ui);
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * 64., y as f64 * 64.),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
                };
                if !ui && self.mods.control_key() {
                    v.set_page_zoom(
                        (v.page_zoom() * if y > 0. { 1.1 } else { 1. / 1.1 }).clamp(0.4, 4.),
                    );
                } else {
                    v.notify_input_event(InputEvent::Wheel(servo::WheelEvent::new(
                        servo::WheelDelta {
                            x,
                            y,
                            z: 0.,
                            mode: servo::WheelMode::DeltaPixel,
                        },
                        self.point(ui).into(),
                        input::modifiers(self.mods),
                    )));
                }
            }
            WindowEvent::KeyboardInput { event: k, .. } => {
                let event = input::key(&k, input::modifiers(self.mods));
                if self.ui_focus || self.tabs.is_empty() {
                    self.chrome.key(&self.ui, event);
                } else {
                    self.current().notify_input_event(event);
                }
            }
            _ => {}
        }
    }
}

struct App {
    browser: Option<Browser>,
    waker: Waker,
    failed: bool,
}
impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.browser.is_none() {
            self.browser = Some(Browser::new(el, self.waker.clone()));
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, e: Wake) {
        if let Some(b) = self.browser.as_mut() {
            match e {
                Wake::Servo => {
                    self.waker.1.store(false, Ordering::Release);
                    b.process();
                }
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if let Some(b) = self.browser.as_mut() {
            b.event(e, el);
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(b) = self.browser.as_mut() {
            if b.quit {
                el.exit();
                return;
            }
            let mut wake = b.ext_tick();
            if let Some(due) = b.frame_due {
                if due <= Instant::now() {
                    b.frame();
                } else {
                    wake = Some(wake.map_or(due, |t| t.min(due)));
                }
            }
            el.set_control_flow(match wake {
                Some(t) => ControlFlow::WaitUntil(t),
                None => ControlFlow::Wait,
            });
            if let Some(mut test) = b.test.take() {
                // Only the real waker may drive Servo. A test-only pump would
                // mask a broken event loop when the visible window is idle.
                if let Some(ok) = test.poll(b) {
                    self.failed = !ok;
                    el.exit();
                    return;
                }
                b.test = Some(test);
                // A hidden window gets no redraw requests, so the checks draw
                // here; a visible capture draws only when Servo asks, or to
                // save its screenshot.
                let hidden = !b.window.is_visible().unwrap_or(false);
                if hidden || b.test.as_ref().is_some_and(|t| t.wants_frame()) {
                    b.frame();
                }
                let poll = Instant::now() + Duration::from_millis(40);
                el.set_control_flow(ControlFlow::WaitUntil(
                    b.frame_due.map_or(poll, |due| due.min(poll)),
                ));
            }
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut b) = self.browser.take() {
            // The window goes at once; the caches and site data below are
            // written behind it, with the profile held against a browser
            // started meanwhile.
            b.window.set_visible(false);
            if b.ext.persistent() {
                hold_profile_for_exit();
            }
            b.ext.flush();
            b.host.bgs.clear();
            b.tabs.clear();
            // Servo writes its HTTP cache to disk only when asked: the
            // memory cache moves there so the next launch starts warm.
            if b.ext.persistent() {
                b.servo.network_manager().store_http_cache_to_disk();
            }
        }
    }
}
fn main() {
    #[cfg(windows)]
    sampler::start();
    #[cfg(windows)]
    checks::start_memory_trace();
    if let Ok(filter) = std::env::var("ZRO_SERVO_LOG") {
        env_logger::Builder::new().parse_filters(&filter).format_timestamp_millis().init();
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // CSS masks (`mask-image` and the `mask` shorthand, also `-webkit-`
    // prefixed): Servo's style engine only parses them with this pref, which
    // servo-config has no setting for. Layout draws them (zro patch, see
    // servo-layout `display_list/mask.rs`); icon sets use them for glyphs.
    stylo_static_prefs::set_pref!("layout.css.masking.enabled", true);
    // Servo keeps the first media backend that it gets.
    #[cfg(windows)]
    zro_media::init();

    // `text-wrap: balance`, which headings use.
    stylo_static_prefs::set_pref!("layout.css.text-wrap-style.balance.enabled", true);
    // Pages turn the native look of controls off to draw their own.
    stylo_static_prefs::set_pref!("layout.css.appearance.enabled", true);
    // `text-overflow` (ellipsis on clipped lines): also parsed only with its
    // pref. Layout truncates lines for it (zro patch, servo-layout
    // `flow/inline/line.rs`, `apply_text_overflow`).
    stylo_static_prefs::set_pref!("layout.css.text-overflow.enabled", true);
    // `counter-reset` / `counter-increment` / `counter-set`: parsed only with
    // their pref. Layout works out the values (zro patch, servo-layout
    // `counters.rs`).
    stylo_static_prefs::set_pref!("layout.css.counters.enabled", true);
    // `:has()`. Changes to the document restyle what depends on them through
    // it (zro patch, servo-layout `relative_selectors.rs`).
    stylo_static_prefs::set_pref!("layout.css.has-selector.enabled", true);
    // `display: -webkit-box`, which `-webkit-line-clamp` needs (zro patches,
    // stylo `style_adjuster.rs` and servo-layout `flow/inline`).
    stylo_static_prefs::set_pref!("layout.css.display-webkit-box.enabled", true);
    // `background-clip: text` and the property often used with it (zro patch,
    // servo-layout `display_list/text_clip.rs`).
    stylo_static_prefs::set_pref!("layout.css.background-clip.text.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.webkit-text-fill-color.enabled", true);
    let el = EventLoop::with_user_event().build().unwrap();
    let mut app = App {
        browser: None,
        waker: Waker(el.create_proxy(), Default::default()),
        failed: false,
    };
    el.run_app(&mut app).unwrap();
    if app.failed {
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn location_keeps_page_parameters() {
        let raw = "https://example.org/app?id=4&sort=1#section";
        assert_eq!(destination(raw).unwrap().as_str(), raw);
        assert_eq!(
            destination("example.org").unwrap().as_str(),
            "https://example.org/"
        );
        assert_eq!(
            destination("http://127.0.0.1:9999/test").unwrap().port(),
            Some(9999)
        );
        let search = destination("css grid & layout").unwrap();
        assert_eq!(search.query_pairs().next().unwrap().1, "css grid & layout");
    }
    #[test]
    fn location_rejects_non_web_targets() {
        for s in [
            "",
            "javascript:alert(1)",
            "file:///C:/private",
            "data:text/html,private",
            "https://user:password@example.com/",
            "zro://reader",
        ] {
            assert!(destination(s).is_none());
        }
    }
}
