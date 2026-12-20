use super::*;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub const SHELL: &str = "https://zro-ui.invalid/";
pub const NEW: &str = "https://zro-new.invalid/";
pub fn external(url: &Url) -> &str {
    if url.as_str() == NEW {
        "zro://newtab"
    } else {
        url.as_str()
    }
}
fn reply(load: servo::WebResourceLoad, mime: &'static str, body: &[u8]) {
    let mut r = servo::WebResourceResponse::new(load.request().url.as_url().clone());
    r.headers
        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    r.headers
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if body.is_empty() {
        r.status_code = http::StatusCode::NOT_FOUND;
    }
    let mut sink = load.intercept(r);
    if !body.is_empty() {
        sink.send_body_data(body.to_vec());
    }
    sink.finish();
}

pub fn new_tab(load: servo::WebResourceLoad) {
    match load.request().url.as_str(){
        NEW=>reply(load,"text/html; charset=utf-8",include_str!("../../public/newtab.html").replace("</body>",r#"<script>window.__zroNewTabDocument=true</script><script src="/icons.js"></script><script src="/core.js"></script><script src="/miner.js"></script><script src="/new.js"></script></body>"#).as_bytes()),
        "https://zro-new.invalid/icons.js"=>reply(load,"text/javascript",include_bytes!("icons.js")),
        "https://zro-new.invalid/core.js"=>reply(load,"text/javascript",include_bytes!("../../src-tauri/src/browser/arcade_core.js")),
        "https://zro-new.invalid/miner.js"=>reply(load,"text/javascript",include_bytes!("../../src-tauri/src/browser/arcade_miner.js")),
        "https://zro-new.invalid/new.js"=>reply(load,"text/javascript",include_bytes!("../../src-tauri/src/browser/new_tab.js")),
        _=>()
    }
}

pub struct Shell {
    pub window: Rc<Window>,
    pub dirty: Cell<bool>,
    pub pending: Cell<bool>,
    pub commands: RefCell<Vec<(String, Value)>>,
    pub key_in_flight: Cell<Option<servo::InputEventId>>,
    pub keys: RefCell<std::collections::VecDeque<InputEvent>>,
}
impl Shell {
    // A burst of keystrokes can outrun edits to a controlled React input.
    // Apply backpressure to the UI only; never throttle page input or frames.
    pub fn key(&self, ui: &WebView, event: InputEvent) {
        self.keys.borrow_mut().push_back(event);
        self.pump(ui);
    }
    fn pump(&self, ui: &WebView) {
        if self.key_in_flight.get().is_none() {
            if let Some(next) = self.keys.borrow_mut().pop_front() {
                self.key_in_flight.set(Some(ui.notify_input_event(next)));
            }
        }
    }
}
impl WebViewDelegate for Shell {
    fn notify_input_event_handled(
        &self,
        ui: WebView,
        id: servo::InputEventId,
        _: servo::InputEventResult,
    ) {
        if self.key_in_flight.get() == Some(id) {
            self.key_in_flight.set(None);
            self.pump(&ui);
        }
    }
    fn request_navigation(&self, _: WebView, req: servo::NavigationRequest) {
        if req.url.as_str() != SHELL {
            req.deny();
        }
    }
    fn load_web_resource(&self, _: WebView, load: servo::WebResourceLoad) {
        let url = load.request().url.as_url();
        if url.scheme() == "data" {
            // Embedded UI images are decoded by Servo, never sent over the network.
            return;
        }
        if url.as_str() == SHELL {
            let html = include_str!("../../dist/index.html").replace(
                "<head>",
                r#"<head><script src="/bridge.js"></script><script src="/icons.js"></script>"#,
            );
            return reply(load, "text/html; charset=utf-8", html.as_bytes());
        }
        if url.as_str().starts_with(SHELL) {
            if url.path() == "/icons.js" {
                return reply(load, "text/javascript", include_bytes!("icons.js"));
            }
            if url.path() == "/bridge.js" {
                return reply(load, "text/javascript", include_bytes!("bridge.js"));
            }
            if let Some((mime, body)) = asset(url.path()) {
                return reply(load, mime, body);
            }
        }
        reply(load, "text/plain", b"");
    }

    fn notify_new_frame_ready(&self, _: WebView) {
        self.dirty.set(true);
        self.window.request_redraw();
    }
    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        if title.is_some_and(|s| s.starts_with("zro:")) {
            self.pending.set(true);
        }
    }
    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        eprintln!("Servo shell error: {reason}");
    }
}

#[derive(Default)]
pub struct Layout {
    pub bounds: Value,
    pub overlays: Value,
}
impl Layout {
    pub fn rect(&self, w: &Window) -> Rect<i32> {
        let px = |field: &str, d: f64| {
            ((self.bounds[field].as_f64().unwrap_or(d) * w.scale_factor()).round() as i32)
                .clamp(0, 10000)
        };
        let x = px("x", 44.);
        let top = px("y", 40.);
        let b = px("inset", 12.);
        let size = w.inner_size();
        Rect::new(
            Point2D::new(x, b),
            Size2D::new(
                (size.width as i32 - x - b - px("rightOffset", 0.)).max(1),
                (size.height as i32 - top - b).max(1),
            ),
        )
    }
    pub fn size(&self, w: &Window) -> PhysicalSize<u32> {
        let r = self.rect(w);
        PhysicalSize::new(r.width() as u32, r.height() as u32)
    }
    pub fn covers(&self, w: &Window) -> impl Iterator<Item = Rect<i32>> {
        let scale = w.scale_factor();
        self.overlays
            .as_array()
            .into_iter()
            .flatten()
            .map(move |r| {
                let px = |k: &str| (r[k].as_f64().unwrap_or_default() * scale).round() as i32;
                Rect::new(
                    Point2D::new(px("x"), px("y")),
                    Size2D::new(px("w"), px("h")),
                )
            })
    }
}
