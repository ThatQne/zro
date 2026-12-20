//! Isolated capacity experiment: cargo run --example preview_cost -- 3
//! Compare 3 vs 12 previews in separate runs; this is not a Chrome benchmark.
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

    fn footprint() -> (u64, usize) {
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let mut ours = std::collections::HashSet::from([sysinfo::get_current_pid().unwrap()]);
        loop {
            let previous = ours.len();
            for (pid, process) in sys.processes() {
                if process
                    .parent()
                    .is_some_and(|parent| ours.contains(&parent))
                {
                    ours.insert(*pid);
                }
            }
            if previous == ours.len() {
                break;
            }
        }
        (
            ours.iter().map(|p| private_mb(p.as_u32())).sum(),
            ours.len(),
        )
    }
    let count = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "3".into())
        .parse::<usize>()?;
    assert!(count <= 12);
    let server = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}", server.local_addr()?);
    std::thread::spawn(move || {
        for mut socket in server.incoming().flatten() {
            let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = socket.read(&mut [0; 4096]);
            let body = r#"<!doctype html><body><main></main><script>
                const main = document.querySelector("main");
                for(let i=0;i<500;i++) {
                    const p = document.createElement("p");
                    p.textContent = "Local document paragraph " + i;
                    main.appendChild(p);
                }
                window.qaHeight = document.body.offsetHeight;
                window.qaReady = main.childElementCount === 500;
            </script>"#;
            let _ = write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
        }
    });
    let mut events = EventLoop::new();
    let window = WindowBuilder::new().with_visible(false).build(&events)?;
    let profile = std::env::temp_dir().join(format!("zro-cost-{}", uuid::Uuid::new_v4()));
    let mut context = WebContext::new(Some(profile));
    let mut views = Vec::new();
    let mut times = Vec::new();
    for i in 0..=count {
        let start = Instant::now();
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_browser_extensions_enabled(true)
            .with_focused(false)
            .with_initialization_script(include_str!("../src/browser/media_activity.js"))
            .with_url(format!("{origin}/page/{i}"))
            .build_as_child(&window)?;
        wait_for(
            &mut events,
            &view,
            "window.qaReady===true && document.readyState==='complete'",
        );
        if i > 0 {
            times.push(start.elapsed().as_millis());
        }
        views.push(view);
    }
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_millis(1000) {
        pump(&mut events);
    }
    times.sort_unstable();
    let (mb, processes) = footprint();
    println!("{} views (1 + {} previews): {mb} MiB private commit across {processes} processes; median warm create through local page readiness {:?} ms",views.len(),count,times.get(count/2));
    Ok(())
}
#[cfg(windows)]
fn private_mb(pid: u32) -> u64 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return 0;
        };
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb);
        let _ = CloseHandle(h);
        if ok.as_bool() {
            c.PrivateUsage as u64 / 1024 / 1024
        } else {
            0
        }
    }
}
