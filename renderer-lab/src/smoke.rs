//! No real profile, no desktop input. Only compiled with --features lab-smoke.
mod images;
mod reader;
use std::sync::atomic::{AtomicBool, Ordering};

static PASSED: AtomicBool = AtomicBool::new(false);

fn main() {
    zro_lib::run_desktop(Some(zro_lib::DesktopLab {
        render: reader::render,
        test: Some(start),
    }));
    if !PASSED.load(Ordering::Acquire) {
        std::process::exit(1);
    }
}
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, Webview};
type Check<T> = Result<T, String>;

fn eval(view: &Webview, code: &str) -> Check<Value> {
    let (tx, rx) = std::sync::mpsc::channel();
    view.eval_with_callback(code.to_owned(), move |v| {
        let _ = tx.send(v);
    })
    .map_err(|e| e.to_string())?;
    let raw = rx
        .recv_timeout(Duration::from_secs(8))
        .map_err(|e| e.to_string())?;
    Ok(serde_json::from_str(&raw).unwrap_or(Value::String(raw)))
}
fn until(mut f: impl FnMut() -> bool, label: &str, seconds: u64) -> Check<()> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !f() {
        if Instant::now() > deadline {
            return Err(format!("timeout: {label}"));
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(())
}
fn wait(view: &Webview, js: &str) -> Check<()> {
    until(|| eval(view, js).is_ok_and(|v| v == true), js, 15)
}
fn server() -> Check<String> {
    let tcp = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let base = format!("http://{}", tcp.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut socket in tcp.incoming().flatten() {
            let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).unwrap_or_default();
            let path = std::str::from_utf8(&buf[..n])
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            let (mime, body) = match path {
                "/api" => ("application/json", r#"{"count":41}"#),
                "/main.js" => (
                    "text/javascript",
                    r#"
                  const data=await (await fetch('/api')).json();
                  const btn=document.querySelector('#count');
                  btn.onclick=()=>{btn.textContent=String(++data.count);history.pushState({},'',location.pathname+'#clicked')};
                  btn.click();
                  const worker=new Worker('/worker.js');
                  worker.onmessage=e=>{
                    worker.terminate();
                    const list=document.createDocumentFragment();
                    for(let i=0;i<500;i++){const p=document.createElement('p');p.textContent='Paragraph '+i;list.append(p);}
                    document.body.append(list);
                    document.title="Loaded "+location.pathname;
                    window.ready= e.data===84 && btn.textContent==='42' && location.hash==='#clicked' && document.body.offsetHeight>5000;
                  };
                  worker.postMessage(data.count);
                "#,
                ),
                "/worker.js" => ("text/javascript", "onmessage=e=>postMessage(e.data*2)"),
                _ => (
                    "text/html",
                    r#"<!doctype html><title>Starting</title><input id="draft"><button id="count"></button><script type="module" src="/main.js"></script>"#,
                ),
            };
            let _=write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",body.len());
        }
    });
    Ok(base)
}
// Optional public demo, fresh storage, no signed-in accounts or test data
// sent to a server. Neither benchmark timing nor normal startup runs this.
fn public_demo(app: &AppHandle, ui: &Webview) -> Check<()> {
    eval(ui,"s().navigate('https://doc.rust-lang.org/book/ch01-00-getting-started.html');true")?;
    wait(ui,"s().tabs.some(t=>t.reader && !t.isLoading && t.title.includes('Getting Started')) && !!document.querySelector('[aria-label=\"Rust reader\"] img')?.naturalWidth")?;
    println!("PASS public Rust Book chapter in the Rust reader");
    eval(ui,"s().createTab('https://todomvc.com/examples/react/dist/');true")?;
    until(|| zro_lib::lab_active_page(app).is_some_and(|v|
        eval(&v, "location.origin==='https://todomvc.com' && !!document.querySelector('.new-todo')").is_ok_and(|v|v==true)
    ),"public React app mounted",25)?;
    let v = zro_lib::lab_active_page(app).ok_or("no React page")?;
    eval(&v,r#"(()=>{
        const input=document.querySelector('.new-todo');
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,'zro demo');
        input.dispatchEvent(new Event('input',{bubbles:true}));
        return true;
    })()"#)?;
    eval(&v,"document.querySelector('.new-todo').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',keyCode:13,bubbles:true}))")?;
    wait(&v,"document.querySelector('.todo-list')?.textContent.includes('zro demo')===true")?;
    eval(&v,"document.querySelector('.todo-list .toggle').click()")?;
    wait(&v,"!!document.querySelector('.todo-list li.completed')")?;
    println!("PASS public React TodoMVC: mounted, added and completed a local todo");
    Ok(())
}

fn run(app: &AppHandle) -> Check<()> {
    let ui = app.get_webview("main").ok_or("no UI")?;
    let base = server()?;
    wait(
        &ui,
        "!!window.__zroLabStore && !!document.querySelector('[title=\"Open a Rust reader tab\"]')",
    )?;
    eval(&ui, "window.s=()=>window.__zroLabStore.getState();true")?;
    wait(&ui, "s().tabs.length>0 && !s().tabs[0].isLoading")?;
    println!("PASS actual zro desktop shell and local new tab");
    eval(
        &ui,
        "document.querySelector('[title=\"Open a Rust reader tab\"]').click();true",
    )?;
    wait(
        &ui,
        "!!document.querySelector('[aria-label=\"Rust reader\"] img')?.naturalWidth",
    )?;
    if zro_lib::lab_active_page(app).is_some() {
        return Err("Rust tab created an extra WebView".into());
    }
    println!("PASS in-tab Rust paint with no page WebView");
    if std::env::args().any(|a| a == "--public-demo") {
        return public_demo(app, &ui);
    }
    eval(&ui, "s().closeTabs(s().tabs.map(t=>t.id));true")?;
    wait(&ui, "s().tabs.length===1 && !s().tabs[0].isLoading")?;
    let compact = std::env::args().any(|a| a == "--compact");
    eval(
        &ui,
        &format!("s().setSettings({{compactTabs:{compact}, liveTabLimit:3}});true"),
    )?;
    let mut create = Vec::new();
    let mut warm = Vec::new();
    let active = |n: usize| -> Check<Webview> {
        let mut page = None;
        until(
            || {
                let Some(wv) = zro_lib::lab_active_page(app) else {
                    return false;
                };
                if eval(
                    &wv,
                    &format!("location.pathname==='/{n}' && window.ready===true"),
                )
                .is_ok_and(|v| v == true)
                {
                    page = Some(wv);
                    true
                } else {
                    false
                }
            },
            "JavaScript module + fetch + DOM + worker",
            12,
        )?;
        Ok(page.unwrap())
    };
    const N: usize = 16;
    for n in 0..N {
        let start = Instant::now();
        let method = if n == 0 { "navigate" } else { "createTab" };
        eval(&ui, &format!("s().{method}('{base}/{n}');true"))?;
        let v = active(n)?;
        create.push(start.elapsed().as_millis());
        if n == 0 {
            eval(
                &v,
                "document.querySelector('#draft').value='my draft';scrollTo(0,320);true",
            )?;
            wait(&v, "document.querySelector('#draft').value==='my draft' && scrollY>250")?;
        }
    }
    println!("PASS {N} module pages: fetch, click handler, SPA history, worker, DOM layout");
    let switch = |i: usize| -> Check<u128> {
        let start = Instant::now();
        eval(&ui,&format!("window.switched=false;s().switchTab(s().tabs[{i}].id).then(()=>window.switched=true);true"))?;
        wait(&ui, "window.switched===true")?;
        active(i)?;
        Ok(start.elapsed().as_millis())
    };
    for i in 0..10 {
        warm.push(switch(N - 2 + i % 2)?);
    }
    create.sort();
    warm.sort();
    println!(
        "compact={compact} new-ready p50={} ms; warm-switch p50={} ms (poll interval 12 ms)",
        create[N / 2],
        warm[5]
    );
    std::thread::sleep(Duration::from_secs(24));
    println!("state: {}",eval(&ui,"({total:s().tabs.length,cold:s().tabs.filter(t=>t.hibernated).length,protected:s().tabs.filter(t=>t.sleepProtected).length,pressure:s().memoryPressure})")?);
    println!(
        "private MiB: {} ({})",
        zro_lib::lab_private_mb()?,
        app.webviews().len()
    );
    let returning = Instant::now();
    let wake = switch(0)?;
    let first = active(0)?;
    println!("wake [hash, draft intact, y]: {}",eval(&first,"[location.hash, document.querySelector('#draft').value==='my draft', scrollY]")?);
    wait(
        &first,
        "document.querySelector('#draft').value==='my draft' && scrollY>250",
    )?;
    println!("PASS JS ready in {wake} ms, draft + scroll verified in {} ms total", returning.elapsed().as_millis());
    Ok(())
}
pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let exit = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&app))) {
            Ok(Ok(())) => 0,
            result => {
                eprintln!("FAIL {result:?}");
                if let Some(view) = app.get_webview("main") {
                    eprintln!("debug {:?}",eval(&view,"[location.hash,document.readyState,document.body.innerText.slice(0,250),window.__zroLabStore?.getState().tabs.map(t=>[t.title,t.isLoading])]"));
                }
                1
            }
        };
        PASSED.store(exit == 0, Ordering::Release);
        app.exit(exit);
    });
}
