//! Opt-in integration runs use the normal rendering path in a hidden window.
use super::*;
use servo::{JSValue, MouseButtonAction, MouseButtonEvent};
use std::io::{Read, Write};
use webrender_api::units::{DeviceIntPoint, DeviceIntRect};

fn send_key(b: &Browser, key: servo::Key, code: servo::Code) {
    for state in [servo::KeyState::Down, servo::KeyState::Up] {
        b.chrome.key(
            &b.ui,
            InputEvent::Keyboard(servo::KeyboardEvent::new_without_event(
                state,
                key.clone(),
                code,
                servo::Location::Standard,
                servo::Modifiers::empty(),
                false,
                false,
            )),
        );
    }
}

fn local_site() -> Url {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let root = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let path = std::str::from_utf8(&buf[..n])
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            let (kind, body) = match path {
                "/logo.png" => {
                    let image = include_bytes!("../../logo.png");
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n",
                        image.len()
                    );
                    let _ = stream.write_all(image);
                    continue;
                }
                "/style.css" => (
                    "text/css",
                    "body{margin:0;background:#eef2fc;font:20px sans-serif}button{display:block;width:200px;height:100px;border:0;background:rgb(22,96,240);color:white;font-size:24px}main{display:grid;grid-template-columns:200px 1fr}h1{margin:20px}",
                ),
                "/data" => ("application/json", r#"{"value":41}"#),
                "/app.js" => (
                    "text/javascript",
                    r#"fetch('/data').then(r=>r.json()).then(d=>{let b=document.querySelector('button'); b.onclick=()=>{b.textContent=++d.value;history.pushState({},'','#clicked');document.title='Clicked '+d.value};window.ready=getComputedStyle(document.querySelector('main')).display==='grid';})"#,
                ),

                "/second" => (
                    "text/html",
                    "<!doctype html><title>Second</title><h1>Second tab</h1>",
                ),
                _ => (
                    "text/html",
                    r#"<!doctype html><link rel="stylesheet" href="/style.css"><title>First</title><main><button>Click me</button><h1>zro · Servo test</h1></main><img width="96" height="96" src="/logo.png"><script type="module" src="/app.js"></script>"#,
                ),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: {kind}; charset=utf-8\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    root
}
/// Web platform features the shell enables through preferences; the local
/// check fails if any of them is missing.
const FEATURES: &str = "typeof IntersectionObserver==='function' && typeof ResizeObserver==='function' && typeof FontFace==='function' && !!window.indexedDB && 'adoptedStyleSheets' in document && CSS.supports('aspect-ratio','1') && CSS.supports('container-type','inline-size') && CSS.supports('columns','2') && !window.__TAURI_INTERNALS__";
const FEATURE_REPORT: &str = "JSON.stringify({io:typeof IntersectionObserver,ro:typeof ResizeObserver,fontface:typeof FontFace,idb:!!window.indexedDB,adopted:'adoptedStyleSheets' in document,aspect:CSS.supports('aspect-ratio','1'),container:CSS.supports('container-type','inline-size'),columns:CSS.supports('columns','2')})";
/// What a captured page looks like to the engine, for parity notes.
const PAGE_REPORT: &str = "JSON.stringify({title:document.title.slice(0,60),ready:document.readyState,height:document.documentElement.scrollHeight,images:document.images.length,broken:[...document.images].filter(i=>i.complete&&i.src&&!i.naturalWidth).length,sheets:document.styleSheets.length,fonts:document.fonts?document.fonts.size:-1,ua:navigator.userAgent})";

pub struct Check {
    pub initial: Url,
    public: bool,
    search: bool,
    capture: bool,
    start: Instant,
    last: Instant,
    phase: u8,
    ready: Rc<Cell<bool>>,
    pending: Rc<Cell<bool>>,
    painted: bool,
    diagnostic: bool,
    save: bool,
}
impl Check {
    pub fn from_args() -> Option<Self> {
        let arg = std::env::args().nth(1)?;
        let public = arg == "--check-react";
        let search = arg == "--check-search";
        let capture = arg == "--capture";
        if !public && !search && !capture && arg != "--check" {
            return None;
        }
        let initial = if capture {
            // `--capture <url>`: load one page through the address bar and
            // save target/capture.png plus a short DOM report.
            destination(&std::env::args().nth(2)?)?
        } else if search {
            destination("lol").unwrap()
        } else if public {
            Url::parse("https://todomvc.com/examples/react/dist/").unwrap()
        } else {
            local_site()
        };
        Some(Self {
            initial,
            public,
            search,
            capture,
            start: Instant::now(),
            last: Instant::now(),
            phase: 100,
            ready: Default::default(),
            pending: Default::default(),
            painted: false,
            diagnostic: false,
            save: false,
        })
    }
    /// Captures show pages the way the profile sees them (stored consent
    /// and sign-ins); the engine checks always start from nothing.
    pub fn uses_profile(&self) -> bool {
        self.capture
    }
    pub fn frame(&mut self, p: &WindowRenderingContext) {
        if !self.save {
            return;
        }
        self.save = false;
        let s = p.size();
        let rect = DeviceIntRect::new(
            DeviceIntPoint::zero(),
            DeviceIntPoint::new(s.width as i32, s.height as i32),
        );
        if let Some(pic) = p.read_to_image(rect) {
            let count = pic
                .pixels()
                .filter(|px| px.0[2] > 200 && px.0[0] < 50 && px.0[1] < 130)
                .count();
            let filled = pic
                .enumerate_pixels()
                .filter(|(x, y, pixel)| {
                    *x > pic.width() / 2
                        && *x < pic.width() * 9 / 10
                        && *y > pic.height() / 5
                        && *y < pic.height() * 4 / 5
                        && pixel.0[0] > 190
                })
                .count()
                > (pic.width() * pic.height() / 10) as usize;
            self.painted = if self.search {
                pic.pixels()
                    .filter(|p| p.0[2] > 105 && p.0[2].saturating_sub(p.0[0]) > 28)
                    .count()
                    > 300
            } else {
                filled && (self.public || count > 1000)
            };
            let name = if self.phase == 101 {
                "newtab.png"
            } else if self.phase == 6 {
                "settings.png"
            } else if self.search {
                "search.png"
            } else if self.capture {
                "capture.png"
            } else if self.public {
                "react.png"
            } else {
                "local.png"
            };
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(name);
            let mut encoder = png::Encoder::new(
                std::fs::File::create(&path).unwrap(),
                pic.width(),
                pic.height(),
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pic)
                .unwrap();
            println!("Frame: {} (blue pixels: {count})", path.display());
        }
    }
    fn evaluate(&self, b: &Browser, script: &str) {
        let ready = self.ready.clone();
        let pending = self.pending.clone();
        pending.set(true);
        b.current().evaluate_javascript(script, move |r| {
            pending.set(false);
            ready.set(matches!(r, Ok(JSValue::Boolean(true))));
        });
    }
    pub fn poll(&mut self, b: &mut Browser) -> Option<bool> {
        if !self.diagnostic && self.start.elapsed() > Duration::from_secs(8) && self.phase >= 100 {
            self.diagnostic = true;
            self.save = true;
            eprintln!(
                "Waiting at phase {}, shell {:?}, {} tabs",
                self.phase,
                b.ui.load_status(),
                b.tabs.len()
            );
            b.ui.evaluate_javascript("JSON.stringify([!!window.__zroDrain,document.querySelectorAll('input').length,document.activeElement.tagName,document.querySelector('input')?.value?.length,document.body?.childElementCount,document.readyState])",|r|eprintln!("Shell: {r:?}"));
            if let Some(page) = b.tabs.get(b.active) {
                page.evaluate_javascript("JSON.stringify([!!window.__zroArcade,!!window.__zroArcadeReady,document.readyState])",|r|eprintln!("Tab: {r:?}"));
            }
        }
        let limit = Duration::from_secs(if self.capture { 120 } else { 38 });
        if self.start.elapsed() > limit || !b.delegate.crashed.borrow().is_empty()
        {
            if b.tabs.is_empty() {
                eprintln!(
                    "FAIL: shell status {:?} title {:?}",
                    b.ui.load_status(),
                    b.ui.page_title()
                );
                return Some(false);
            }
            eprintln!(
                "FAIL step {} page {:?}, title {:?}, status {:?}, paint {}",
                self.phase,
                b.current().url().map(|u| u.origin().ascii_serialization()),
                b.current().page_title(),
                b.current().load_status(),
                self.painted
            );
            return Some(false);
        }
        if self.pending.get() || self.last.elapsed() < Duration::from_millis(110) {
            return None;
        }
        self.last = Instant::now();
        // A profile may restore earlier tabs instead of the new tab, so a
        // capture opens its page in a tab of its own once the shell is up.
        if self.capture && self.phase == 100 {
            if b.tabs.is_empty() || self.start.elapsed() < Duration::from_secs(2) {
                return None;
            }
            b.emit("open-url", json!({"url": self.initial.as_str()}));
            self.phase = 103;
            return None;
        }
        // Exercise the actual toolbar instead of bypassing it with WebView::load.
        match self.phase {
            100 if b.tabs.is_empty() => return None,
            100 if self.ready.take() => {
                self.phase = 99;
                self.start = Instant::now();
                return None;
            }
            99 if self.start.elapsed() < Duration::from_secs(2) => return None,
            99 => {
                println!("PASS original new tab");
                self.save = !self.search && !self.public;
                b.emit("shortcut", json!({"combo":"focus-url"}));
                self.phase = 101;
                return None;
            }
            100 => {
                self.evaluate(
                    b,
                    "window.__zroArcadeReady===true && !window.__TAURI_INTERNALS__",
                );
                return None;
            }
            101 => {
                let text = if self.search {
                    "lol"
                } else {
                    self.initial.as_str()
                };
                if !b.ui_focus {
                    eprintln!("Address bar did not receive focus");
                    return Some(false);
                }
                for ch in text.chars() {
                    send_key(
                        b,
                        servo::Key::Character(ch.to_string()),
                        servo::Code::Unidentified,
                    );
                }
                self.phase = 102;
                return None;
            }
            102 if b.chrome.key_in_flight.get().is_some() => return None,
            102 => {
                let text = if self.search {
                    "lol"
                } else {
                    self.initial.as_str()
                };
                let pending = self.pending.clone();
                pending.set(true);
                let ready = self.ready.clone();
                b.ui.evaluate_javascript(
                    format!("document.activeElement.value==={}", json!(text)),
                    move |r| {
                        ready.set(matches!(r, Ok(JSValue::Boolean(true))));
                        pending.set(false);
                    },
                );
                self.phase = 104;
                return None;
            }
            104 if !self.ready.take() => {
                eprintln!("Input text differs before submit");
                return Some(false);
            }
            104 => {
                send_key(
                    b,
                    servo::Key::Named(servo::NamedKey::Enter),
                    servo::Code::Enter,
                );
                self.phase = 103;
                return None;
            }
            103 => {
                // A capture follows redirects (Gmail to its sign-in page).
                if b.current().url().is_some_and(|u| {
                    u.origin() == self.initial.origin()
                        || (self.capture
                            && matches!(u.scheme(), "http" | "https")
                            && u.as_str() != toolbar::NEW)
                }) {
                    println!("PASS navigation through zro address bar");
                    self.phase = 0;
                }
                return None;
            }
            _ => {}
        }
        if self.search {
            if self.phase == 1 {
                println!("Search content painted: {}", self.painted);
                return Some(self.painted);
            }
            if b.current()
                .url()
                .is_some_and(|u| u.path().starts_with("/sorry"))
            {
                eprintln!("Google requested verification; stopping.");
                return Some(false);
            }
            if self.start.elapsed() > Duration::from_secs(9) && self.ready.take() {
                println!(
                    "Search title {:?}, challenge path: {}, status {:?}",
                    b.current()
                        .page_title()
                        .map(|s| s.chars().take(50).collect::<String>()),
                    b.current()
                        .url()
                        .is_some_and(|u| u.path().starts_with("/sorry")),
                    b.current().load_status()
                );
                self.phase = 1;
                self.save = true;
            } else if self.start.elapsed() > Duration::from_secs(7) {
                self.evaluate(b, "document.querySelectorAll('#search a[href],#rso a[href],a h3').length>0 && !window.__TAURI_INTERNALS__");
            }
            return None;
        }
        if self.capture {
            match self.phase {
                0 => {
                    self.phase = 2;
                    self.start = Instant::now();
                    // Script to start once the page is up; it reports through
                    // the console (ZRO_SERVO_CONSOLE).
                    if let Ok(js) = std::env::var("ZRO_CAPTURE_SETUP") {
                        b.current().evaluate_javascript(js, |_| {});
                    }
                }
                // Debug builds are slow: give scripts, fonts and lazy images
                // time to settle before the frame is taken.
                2 if self.start.elapsed()
                    > Duration::from_secs(
                        std::env::var("ZRO_CAPTURE_WAIT")
                            .ok()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(15),
                    ) =>
                {
                    println!(
                        "Final URL: {}",
                        b.current().url().map(|u| u.to_string()).unwrap_or_default()
                    );
                    b.current()
                        .evaluate_javascript(PAGE_REPORT, |r| println!("Page: {r:?}"));
                    // Extra probe for extension and parity checks.
                    if let Ok(js) = std::env::var("ZRO_CAPTURE_JS") {
                        b.current()
                            .evaluate_javascript(js, |r| println!("Probe: {r:?}"));
                    }
                    self.save = true;
                    self.phase = 3;
                }
                3 => self.phase = 1,
                1 => {
                    println!(
                        "Extension rules {}, requests blocked {}, memory {}",
                        b.ext.dnr.borrow().count,
                        b.ext.blocked.get(),
                        crate::memory_sample()
                    );
                    println!("Captured {}", self.initial);
                    return Some(true);
                }
                _ => {}
            }
            return None;
        }
        if self.public {
            match self.phase {
                0 if self.ready.take() => {
                    self.phase = 1;
                    self.evaluate(b,r#"(()=>{const input=document.querySelector('.new-todo');Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,'zro demo');input.dispatchEvent(new Event('input',{bubbles:true}));return true})()"#);
                }
                0 => self.evaluate(b, "!!document.querySelector('.new-todo')"),
                1 => {
                    self.phase = 2;
                    self.evaluate(b,"document.querySelector('.new-todo').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',keyCode:13,bubbles:true}))");
                }
                2 => {
                    self.phase = 3;
                    self.ready.set(false);
                }
                3 if self.ready.take() => {
                    self.phase = 4;
                    self.evaluate(b, "document.querySelector('.todo-list .toggle').click()");
                }
                3 => self.evaluate(
                    b,
                    "document.querySelector('.todo-list')?.textContent.includes('zro demo')===true",
                ),
                4 if self.ready.take() => {
                    self.phase = 5;
                    self.save = true;
                }
                4 => self.evaluate(b, "!!document.querySelector('.todo-list li.completed')"),
                _ => {
                    println!(
                        "React mounted, added and completed item on Servo. Paint: {}",
                        self.painted
                    );
                    return Some(self.painted);
                }
            }
            return None;
        }

        match self.phase{
            0 if self.ready.take()=>{
                println!("PASS module, fetch, CSS Grid and PNG decode");
                self.phase=10;
                self.evaluate(b,FEATURES);
            }
            10 if !self.ready.take()=>{
                b.current().evaluate_javascript(FEATURE_REPORT,|r|eprintln!("Features: {r:?}"));
                eprintln!("FAIL web platform features missing");
                self.phase=11;
            }
            11=>return Some(false),
            10=>{
                println!("PASS IntersectionObserver, FontFace, IndexedDB, constructable sheets, aspect-ratio, container queries");
                self.phase=1;
                let point=servo::WebViewPoint::Page(euclid::Point2D::new(70.,40.));
                b.current().notify_input_event(InputEvent::MouseMove(servo::MouseMoveEvent::new(point)));
                for action in [MouseButtonAction::Down,MouseButtonAction::Up]{
                    b.current().notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action,servo::MouseButton::Primary,point)));
                }
            }
            0=>self.evaluate(b,"window.ready===true && document.images[0].naturalWidth===1200"),
            1 if b.current().page_title().as_deref()==Some("Clicked 42")=>{
                println!("PASS Servo pointer hit-test and JS handler");
                self.phase=2; b.emit("open-url",json!({"url":self.initial.join("second").unwrap().as_str()}));
            }
            2 if b.current().page_title().as_deref()==Some("Second")=>{
                self.phase=3;b.emit("shortcut",json!({"combo":"prev-tab"}));
            }
            3 if self.ready.take()=>{println!("PASS tab switch retained DOM and history");self.save=true;self.phase=4;}
            3=>self.evaluate(b,"location.hash==='#clicked' && document.querySelector('button')?.textContent==='42'"),
            4=>{
                println!("Paint verified: {}",self.painted);
                if !self.painted{return Some(false);}
                b.emit("shortcut",json!({"combo":"settings"})); self.phase=5;
            }
            5 if b.layout.covers(&b.window).any(|r|r.width()>400) => {
                self.phase=7;self.start=Instant::now();
            }
            7 if self.start.elapsed()>Duration::from_secs(2)=>{
                self.save=true;self.phase=6;
            }
            6=>{println!("PASS settings overlay");return Some(true);}
            _=>{}
        }
        None
    }
}
