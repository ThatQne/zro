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
    /// Capture: page report and probe results not yet printed.
    reports: Rc<Cell<u32>>,
    /// Capture: pixels scrolled so far with ZRO_CAPTURE_WHEEL.
    wheeled: f64,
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
            reports: Default::default(),
            wheeled: 0.,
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
    /// Whether the next frame is to be saved.
    pub fn wants_frame(&self) -> bool {
        self.save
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
                // ZRO_CAPTURE_WHEEL=<pixels>: scroll the page down that far
                // with mouse wheel events, 600 pixels a tick, as a person
                // would. The renderer scrolls; layout hears of it afterwards.
                2 if std::env::var("ZRO_CAPTURE_WHEEL")
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                    .is_some_and(|target| self.wheeled < target) =>
                {
                    self.wheeled += 600.;
                    let size = b.current().size();
                    b.current().notify_input_event(servo::InputEvent::Wheel(
                        servo::WheelEvent::new(
                            servo::WheelDelta {
                                x: 0.,
                                y: -600.,
                                z: 0.,
                                mode: servo::WheelMode::DeltaPixel,
                            },
                            servo::DevicePoint::new(size.width / 2., size.height / 2.).into(),
                            servo::Modifiers::empty(),
                        ),
                    ));
                    self.start = Instant::now();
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
                    // The capture ends once both results are printed (or
                    // after 10 seconds): a probe that queries layout on a
                    // heavy page can take longer than one poll.
                    let reports = self.reports.clone();
                    reports.set(1);
                    b.current().evaluate_javascript(PAGE_REPORT, move |r| {
                        println!("Page: {r:?}");
                        reports.set(reports.get() - 1);
                    });
                    // Extra probe for extension and parity checks.
                    if let Ok(js) = std::env::var("ZRO_CAPTURE_JS") {
                        let reports = self.reports.clone();
                        reports.set(reports.get() + 1);
                        b.current().evaluate_javascript(js, move |r| {
                            println!("Probe: {r:?}");
                            reports.set(reports.get() - 1);
                        });
                    }
                    self.start = Instant::now();
                    // Diagnosis: ZRO_MEMORY_REPORT=<file> writes Servo's memory
                    // reports there (bytes, kind, path; one per line).
                    if let Some(path) = std::env::var_os("ZRO_MEMORY_REPORT") {
                        let path = std::path::PathBuf::from(path);
                        let _ = std::fs::remove_file(&path);
                        let callback = servo_base::generic_channel::GenericCallback::new(
                            move |result: Result<servo::profile_traits::mem::MemoryReportResult, _>| {
                                let Ok(result) = result else { return };
                                let mut lines = Vec::new();
                                for report in result.results {
                                    for entry in report.reports {
                                        lines.push(format!(
                                            "{}\t{:?}\t{}",
                                            entry.size,
                                            entry.kind,
                                            entry.path.join("/")
                                        ));
                                    }
                                }
                                #[cfg(windows)]
                                lines.extend(windows_memory_lines());
                                let _ = std::fs::write(&path, lines.join("\n"));
                            },
                        );
                        if let Ok(callback) = callback {
                            b.servo.create_memory_report(callback);
                        }
                    }
                    self.save = true;
                    self.phase = 3;
                }
                3 if self.reports.get() > 0 && self.start.elapsed() < Duration::from_secs(10) => {},
                3 => self.phase = 1,
                1 if std::env::var_os("ZRO_MEMORY_REPORT")
                    .is_some_and(|path| !std::path::Path::new(&path).exists())
                    && self.start.elapsed() < Duration::from_secs(120) => {}
                1 => {
                    println!(
                        "Extension rules {}, requests blocked {}, memory {}",
                        crate::netfilter::rule_count(),
                        crate::netfilter::blocked(),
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

/// Where this process's private memory is, for ZRO_MEMORY_REPORT: each
/// Windows heap (committed and allocated bytes), then the remaining private
/// committed pages by kind. Lines are "bytes, kind, name" like Servo's.
#[cfg(windows)]
fn windows_memory_lines() -> Vec<String> {
    use std::collections::HashMap;
    use windows_sys::Win32::System::Memory::{
        GetProcessHeap, GetProcessHeaps, HEAP_SUMMARY, HeapSummary, MEM_COMMIT, MEM_PRIVATE,
        MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_WRITECOMBINE, VirtualQuery,
    };
    let mut lines = Vec::new();
    unsafe {
        let mut heaps = vec![std::ptr::null_mut(); 256];
        let count = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
        let default = GetProcessHeap();
        for (index, heap) in heaps.into_iter().take(count).enumerate() {
            let mut summary: HEAP_SUMMARY = std::mem::zeroed();
            summary.cb = std::mem::size_of::<HEAP_SUMMARY>() as u32;
            if HeapSummary(heap, 0, &mut summary) == 0 {
                continue;
            }
            let name = if heap == default { "process".to_string() } else { format!("{index}") };
            lines.push(format!("{}\tWindowsHeapCommitted\twindows/heap/{name}", summary.cbCommitted));
            lines.push(format!("{}\tWindowsHeapAllocated\twindows/heap/{name}", summary.cbAllocated));
        }
        // Busy blocks in the process heap by size, and what the big ones
        // start with (font files and images have recognisable headers).
        let mut sizes: HashMap<&str, (usize, usize)> = HashMap::new();
        let mut big: HashMap<String, (usize, usize)> = HashMap::new();
        if windows_sys::Win32::System::Memory::HeapLock(default) != 0 {
            let mut entry: windows_sys::Win32::System::Memory::PROCESS_HEAP_ENTRY = std::mem::zeroed();
            while windows_sys::Win32::System::Memory::HeapWalk(default, &mut entry) != 0 {
                if entry.wFlags & 0x0004 == 0 {
                    // Not PROCESS_HEAP_ENTRY_BUSY.
                    continue;
                }
                let size = entry.cbData as usize;
                let class = match size {
                    0..=1024 => "under-1KiB",
                    1025..=65536 => "1-64KiB",
                    65537..=1048576 => "64KiB-1MiB",
                    _ => "over-1MiB",
                };
                let slot = sizes.entry(class).or_default();
                slot.0 += size;
                slot.1 += 1;
                if size >= 256 * 1024 {
                    let head = std::slice::from_raw_parts(entry.lpData as *const u8, 8);
                    let magic: String = head.iter().map(|b| format!("{b:02x}")).collect();
                    let slot = big.entry(magic).or_default();
                    slot.0 += size;
                    slot.1 += 1;
                }
            }
            windows_sys::Win32::System::Memory::HeapUnlock(default);
        }
        for (class, (bytes, count)) in sizes {
            lines.push(format!("{bytes}\tHeapBlocks\twindows/heap-blocks/{class} x{count}"));
        }
        for (magic, (bytes, count)) in big {
            lines.push(format!("{bytes}\tBigHeapBlocks\twindows/big-blocks/{magic} x{count}"));
        }
        // Group committed private pages by the reservation they belong to.
        let mut reservations: HashMap<usize, (usize, usize, bool, bool, bool)> = HashMap::new();
        let mut address = 0usize;
        loop {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQuery(address as *const _, &mut info, std::mem::size_of_val(&info)) == 0 {
                break;
            }
            let base = info.AllocationBase as usize;
            let entry = reservations.entry(base).or_insert((0, 0, false, false, false));
            entry.1 += info.RegionSize;
            if info.Type == MEM_PRIVATE && info.State == MEM_COMMIT {
                entry.0 += info.RegionSize;
                entry.2 |= info.Protect & PAGE_GUARD != 0;
                entry.3 |= info.Protect & PAGE_WRITECOMBINE != 0;
                entry.4 |= info.Protect & 0xF0 != 0;
            }
            let next = info.BaseAddress as usize + info.RegionSize;
            if next <= address {
                break;
            }
            address = next;
        }
        let mut kinds: HashMap<String, usize> = HashMap::new();
        for (committed, reserved, guard, combine, exec) in reservations.into_values() {
            if committed == 0 {
                continue;
            }
            let kind = if combine {
                "write-combined".to_string()
            } else if exec {
                "executable".to_string()
            } else if guard {
                "thread-stacks".to_string()
            } else {
                let mib = reserved >> 20;
                match mib {
                    0 => "reserved-under-1MiB".to_string(),
                    1 => "reserved-1MiB".to_string(),
                    2..=15 => "reserved-2-15MiB".to_string(),
                    16..=63 => "reserved-16-63MiB".to_string(),
                    _ => "reserved-64MiB-plus".to_string(),
                }
            };
            *kinds.entry(kind).or_default() += committed;
        }
        for (kind, bytes) in kinds {
            lines.push(format!("{bytes}\tPrivateCommitted\twindows/private/{kind}"));
        }
    }
    lines
}

/// Diagnosis: ZRO_MEMORY_TRACE=1 logs write-combined (GPU driver) and other
/// private committed memory every 100 ms, to line up with log timestamps.
static TRACE_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// With ZRO_MEMORY_TRACE, logs a shell event on the memory trace's clock.
pub fn trace_event(event: std::fmt::Arguments) {
    if let Some(start) = TRACE_START.get() {
        eprintln!("memtrace {:>6}ms {event}", start.elapsed().as_millis());
    }
}

#[cfg(windows)]
pub fn start_memory_trace() {
    if std::env::var_os("ZRO_MEMORY_TRACE").is_none() {
        return;
    }
    let start = *TRACE_START.get_or_init(std::time::Instant::now);
    std::thread::spawn(move || {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_WRITECOMBINE, VirtualQuery,
        };
        let mut last = (0, 0);
        loop {
            let (mut combined, mut other) = (0usize, 0usize);
            let mut address = 0usize;
            unsafe {
                loop {
                    let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                    if VirtualQuery(address as *const _, &mut info, std::mem::size_of_val(&info)) == 0 {
                        break;
                    }
                    if info.Type == MEM_PRIVATE && info.State == MEM_COMMIT {
                        if info.Protect & PAGE_WRITECOMBINE != 0 {
                            combined += info.RegionSize;
                        } else {
                            other += info.RegionSize;
                        }
                    }
                    let next = info.BaseAddress as usize + info.RegionSize;
                    if next <= address {
                        break;
                    }
                    address = next;
                }
            }
            let now = (combined >> 20, other >> 20);
            if now.0.abs_diff(last.0) >= 2 || now.1.abs_diff(last.1) >= 4 {
                eprintln!("memtrace {:>6}ms wc={}MB other={}MB", start.elapsed().as_millis(), now.0, now.1);
                last = now;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });
}
