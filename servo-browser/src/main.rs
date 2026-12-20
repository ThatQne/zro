#![cfg_attr(windows, windows_subsystem = "windows")]
mod checks;
mod input;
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
use webrender_api::units::DevicePoint;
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
    fn request_navigation(&self, _: WebView, r: servo::NavigationRequest) {
        if !matches!(r.url.scheme(), "https" | "http" | "about" | "data" | "blob") {
            r.deny();
        }
    }
    fn notify_new_frame_ready(&self, _: WebView) {
        self.dirty.set(true);
        self.window.request_redraw();
    }
    fn load_web_resource(&self, _: WebView, load: servo::WebResourceLoad) {
        toolbar::new_tab(load);
    }
    fn notify_page_title_changed(&self, v: WebView, title: Option<String>) {
        if let Some(title) = title {
            self.updates
                .borrow_mut()
                .push((v.id(), "page-title", json!({"title":title})));
        }
    }
    fn notify_url_changed(&self, v: WebView, url: Url) {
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
    let dir = match std::env::var_os("ZRO_SERVO_PROFILE") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("zro-servo")
            .join("profile"),
    };
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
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
fn web_preferences() -> servo::Preferences {
    servo::Preferences {
        network_local_directory_listing_enabled: false,
        network_http_cache_size: 1024,
        dom_webgl2_enabled: true,
        dom_adoptedstylesheet_enabled: true,
        dom_fontface_enabled: true,
        dom_intersection_observer_enabled: true,
        dom_indexeddb_enabled: true,
        dom_composition_event_enabled: true,
        dom_exec_command_enabled: true,
        dom_visual_viewport_enabled: true,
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
                    .with_visible(test.is_none())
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
        let layout = toolbar::Layout::default();
        let surface = Rc::new(parent.offscreen_context(layout.size(&window)));
        let ui_surface = Rc::new(parent.offscreen_context(window.inner_size()));
        let mut opts = servo::Opts::default();
        let private = test.as_ref().is_some_and(|t| !t.uses_profile())
            || std::env::args().any(|a| a == "--private");
        opts.config_dir = if private { None } else { profile_dir() };
        opts.temporary_storage = opts.config_dir.is_none();
        let preferences = web_preferences();
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences)
            .event_loop_waker(Box::new(waker))
            .build();
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            dirty: Cell::new(true),
            popups: Default::default(),
            updates: Default::default(),
            gesture: Default::default(),
            closed: Default::default(),
            crashed: Default::default(),
        });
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
            test,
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
        self.focus(false);
        self.delegate.dirty.set(true);
    }
    fn remove(&mut self, i: usize) {
        let old = self.tabs.remove(i);
        self.ids.remove(i);
        old.hide();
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
        let url = || {
            let s = args["url"].as_str()?;
            if s == "zro://newtab" {
                return Url::parse(toolbar::NEW).ok();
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
                .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
                .build();
            v.hide();
            self.pending_popup = Some((v, background));
        }
        for (id, event, mut payload) in self.delegate.updates.take() {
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
    }

    fn draw(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.parent.make_current().is_err() {
            return;
        }
        if self.chrome.dirty.take() {
            self.ui.paint();
        }
        if let Some(page) = self.tabs.get(self.active) {
            if self.delegate.dirty.take() {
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
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                let size = self.window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                self.parent.resize(size);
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
            if let Some(mut test) = b.test.take() {
                // Only the real waker may drive Servo. A test-only pump would
                // mask a broken event loop when the visible window is idle.
                if let Some(ok) = test.poll(b) {
                    self.failed = !ok;
                    el.exit();
                    return;
                }
                b.test = Some(test);
                b.draw();
                el.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(40),
                ));
            }
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut b) = self.browser.take() {
            b.tabs.clear();
        }
    }
}
fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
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
