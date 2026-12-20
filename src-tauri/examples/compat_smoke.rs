//! Hidden, isolated WebView2 smoke test. Uses only the loopback fixture.
#[cfg(not(windows))]
fn main() {
    eprintln!("This regression test requires Windows/WebView2");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use tao::{
        event::Event,
        event_loop::{ControlFlow, EventLoop},
        platform::run_return::EventLoopExtRunReturn,
        window::WindowBuilder,
    };
    use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

    fn pump(events: &mut EventLoop<()>) {
        // Drain one complete native message turn, not just the Init event.
        // Exiting on Init leaves Chromium's queued callbacks unserviced.
        events.run_return(|event, _, flow| {
            *flow = ControlFlow::Wait;
            if matches!(event, Event::MainEventsCleared) {
                *flow = ControlFlow::Exit;
            }
        });
        std::thread::sleep(Duration::from_millis(5));
    }
    fn evaluate(events: &mut EventLoop<()>, view: &WebView, js: &str) -> serde_json::Value {
        let result = Arc::new(Mutex::new(None));
        let output = result.clone();
        view.evaluate_script_with_callback(js, move |s| *output.lock().unwrap() = Some(s))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            pump(events);
            if let Some(s) = result.lock().unwrap().take() {
                return serde_json::from_str(&s).unwrap_or(serde_json::Value::String(s));
            }
            assert!(Instant::now() < deadline, "JavaScript/native pump stalled");
        }
    }
    fn wait_for(events: &mut EventLoop<()>, view: &WebView, js: &str) {
        let deadline = Instant::now() + Duration::from_secs(35);
        while evaluate(events, view, js) != true {
            assert!(Instant::now() < deadline, "page readiness timeout: {js}");
            pump(events);
        }
    }
    fn script(source: &'static str, constant: &str) -> &'static str {
        source
            .split_once(constant)
            .unwrap()
            .1
            .split_once("r#\"")
            .unwrap()
            .1
            .split_once("\"#;")
            .unwrap()
            .0
    }

    let server = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}", server.local_addr()?);
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { break };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let body = "<!doctype html><title>Compatibility</title><body>Local fixture</body>";
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        }
    });
    let profile = std::env::temp_dir().join(format!("zro-compat-{}", uuid::Uuid::new_v4()));
    let mut events = EventLoop::new();
    let window = WindowBuilder::new().with_visible(false).build(&events)?;
    let mut context = WebContext::new(Some(profile));
    let extensions = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/extensions");
    let build = |context: &mut WebContext| {
        WebViewBuilder::new_with_web_context(context)
            .with_focused(false)
            .with_browser_extensions_enabled(true)
            .with_extensions_path(&extensions)
            .with_initialization_script(script(include_str!("../src/browser/perf.rs"), "const PERF_INIT_SCRIPT"))
            .with_initialization_script("window.qaSignals=[];const qaSend=chrome.webview.postMessage.bind(chrome.webview);chrome.webview.postMessage=x=>{if(typeof x==='string'&&x.includes('zro-media'))window.qaSignals.push(JSON.parse(x).playing);qaSend(x)}")
            .with_initialization_script(include_str!("../src/browser/media_activity.js"))
            .with_url(&origin)
            .build_as_child(&window)
    };
    let view = build(&mut context)?;
    wait_for(
        &mut events,
        &view,
        "location.protocol==='http:' && document.readyState==='complete'",
    );
    view.evaluate_script(include_str!("../../scripts/fixtures/compat-media.js"))?;
    wait_for(&mut events, &view, "!!window.qaMedia");
    assert_eq!(evaluate(&mut events, &view, "window.qaMedia"), "playing");
    wait_for(&mut events, &view, "qaSignals.join()==='true'");
    view.evaluate_script("document.querySelector('video').pause()")?;
    wait_for(&mut events, &view, "qaSignals.join()==='true,false'");
    println!("PASS PNG, JPEG, WebP, MP4/H.264 decoded pixels, muted playback and pause signals");
    // Extension loading is asynchronous; the first navigation can predate it.
    view.load_url(&format!("{origin}/extension"))?;
    wait_for(
        &mut events,
        &view,
        "!!document.documentElement.dataset.extension",
    );
    let id = evaluate(
        &mut events,
        &view,
        "document.documentElement.dataset.extension",
    );
    let id = id.as_str().unwrap();
    println!("PASS MV3 content script and service worker messaging");
    view.load_url(&format!("chrome-extension://{id}/popup.html"))?;
    wait_for(&mut events, &view, "document.title==='Saved'");
    println!("PASS action page and chrome.storage.local write");
    let reloaded = build(&mut context)?;
    wait_for(
        &mut events,
        &reloaded,
        "location.protocol==='http:' && document.readyState==='complete'",
    );
    reloaded.load_url(&format!("chrome-extension://{id}/options.html"))?;
    wait_for(&mut events, &reloaded, "document.title==='retained'");
    println!("PASS same-path re-add, options page and persisted extension storage");
    Ok(())
}
