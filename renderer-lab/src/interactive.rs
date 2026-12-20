//! One isolated WebView2 for interactive pages. The native Blitz window and
//! GPU renderer are not constructed on this path.
use std::{
    hash::{Hash, Hasher},
    path::PathBuf,
    rc::Rc,
};
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13},
    ProfileAddBrowserExtensionCompletedHandler,
};
use windows_core::{Interface, HSTRING};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

struct Browser {
    view: Option<WebView>,
    window: Option<Rc<Window>>,
    context: WebContext,
    url: String,
    extension: Option<PathBuf>,
    ready: EventLoopProxy<Result<(), String>>,
    error: Option<String>,
    #[cfg(test)]
    deadline: std::time::Instant,
}

impl Browser {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
        let window = Rc::new(
            events.create_window(
                Window::default_attributes()
                    .with_visible(!cfg!(test))
                    .with_title("zro · Interactive lab")
                    .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0)),
            )?,
        );
        let title = Rc::downgrade(&window);
        #[cfg(test)]
        let complete = self.ready.clone();
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_browser_extensions_enabled(self.extension.is_some())
            .with_background_color((15, 15, 15, 255))
            .with_document_title_changed_handler(move |text| {
                #[cfg(test)]
                if text.starts_with("QA:") {
                    let _ = complete.send_event(Err(text.clone()));
                }
                if let Some(window) = title.upgrade() {
                    window.set_title(&format!("{text} — zro · Interactive lab"));
                }
            });
        if self.extension.is_none() {
            builder = builder.with_url(&self.url);
        }
        let view = builder.build(window.as_ref())?;
        if let Some(folder) = &self.extension {
            // Wait for the actual AddBrowserExtension completion before loading
            // the target. Otherwise document_start content scripts race the page.
            let ready = self.ready.clone();
            let handler =
                ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |err, ext| {
                    let result = err.map_err(|e| e.to_string()).and_then(|_| {
                        ext.map(|_| ())
                            .ok_or_else(|| "No extension returned".to_string())
                    });
                    let _ = ready.send_event(result);
                    Ok(())
                }));
            unsafe {
                let profile = view
                    .webview()
                    .cast::<ICoreWebView2_13>()?
                    .Profile()?
                    .cast::<ICoreWebView2Profile7>()?;
                profile.AddBrowserExtension(&HSTRING::from(folder.as_path()), &handler)?;
            }
        }
        self.window = Some(window);
        self.view = Some(view);
        Ok(())
    }
}
impl ApplicationHandler<Result<(), String>> for Browser {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(e) = self.open(events) {
                self.error = Some(e.to_string());
                events.exit();
            }
        }
    }
    fn user_event(&mut self, events: &ActiveEventLoop, result: Result<(), String>) {
        let result = result.and_then(|_| {
            self.view
                .as_ref()
                .ok_or("Missing view")?
                .load_url(&self.url)
                .map_err(|e| e.to_string())
        });
        if let Err(error) = result {
            self.error = Some(error);
            events.exit();
        }
    }
    #[cfg(test)]
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if std::time::Instant::now() >= self.deadline {
            self.error = Some("Media test timeout".into());
            events.exit();
        } else {
            events.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(self.deadline));
        }
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }
}

pub fn run(url: String, extension: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?)
        .join("zro-reader-lab");
    let dir = if let Some(folder) = &extension {
        let mut key = std::collections::hash_map::DefaultHasher::new();
        folder.hash(&mut key);
        base.join(format!("extension-{:016x}", key.finish()))
    } else {
        base.join("browser")
    };
    let mut builder = EventLoop::with_user_event();
    #[cfg(test)]
    let dir = {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
        let _ = dir;
        std::env::temp_dir().join(format!("zro-lab-test-{}", std::process::id()))
    };
    let events = builder.build()?;
    let mut browser = Browser {
        view: None,
        window: None,
        context: WebContext::new(Some(dir)),
        url,
        extension,
        ready: events.create_proxy(),
        error: None,
        #[cfg(test)]
        deadline: std::time::Instant::now() + std::time::Duration::from_secs(25),
    };
    events.run_app(&mut browser)?;
    if let Some(error) = browser.error {
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires Windows WebView2 and loopback"]
fn first_page_content_script_and_video() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for socket in server.incoming().flatten() {
            let mut socket = socket;
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let _ = socket.read(&mut [0; 4096]);
            let body = format!(
                r#"<!doctype html><body><script>
                {}
                setInterval(()=>{{
                    if (window.qaMedia && document.documentElement.dataset.extension)
                        document.title = "QA:"+window.qaMedia;
                }},100);
                </script></body>"#,
                include_str!("../../scripts/fixtures/compat-media.js")
            );
            let _ = write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
        }
    });
    let extension = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("src-tauri/fixtures/extensions/media-check");
    assert_eq!(
        run(url, Some(extension)).unwrap_err().to_string(),
        "QA:playing"
    );
}
