#![cfg_attr(
    all(windows, not(debug_assertions)),
    windows_subsystem = "windows"
)]
mod images;
mod interactive;
mod reader;
use images::document;
use blitz_traits::net::Url;
use std::{
    env,
    io::Read,
    time::{Duration, Instant},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX: u64 = 4 * 1024 * 1024;
fn load(input: &str) -> Result<String, Box<dyn std::error::Error>> {
    let reader: Box<dyn Read> = if input.starts_with("https://") {
        let client = reqwest::blocking::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()?;
        let response = client.get(input).send()?.error_for_status()?;
        if !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| {
                s.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("text/html")
            })
        {
            return Err("Expected an HTML document".into());
        }
        Box::new(response)
    } else {
        let file = std::fs::File::open(input)?;
        if !file.metadata()?.is_file() {
            return Err("Expected a regular file".into());
        }
        Box::new(file)
    };
    let mut html = String::new();
    reader.take(MAX + 1).read_to_string(&mut html)?;
    if html.len() as u64 > MAX {
        return Err("Document exceeds 4 MiB".into());
    }
    Ok(html)
}

fn dynamic(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    [
        "<script",
        "<video",
        "<audio",
        "<iframe",
        "<canvas",
        "<object",
        "<embed",
        "<source",
        "<form",
        "<link",
        "<svg",
        "<picture",
        "<base",
        "<img src=\"https:",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Normal startup, including URLs/file associations, opens the *whole*
    // desktop browser. The old document-only prototype remains opt-in.
    if !env::args().skip(1).any(|a| {
        matches!(
            a.as_str(),
            "--probe" | "--reader" | "--browser" | "--extension" | "--help" | "-h"
        )
    }) {
        zro_lib::run_desktop(Some(zro_lib::DesktopLab {
            render: reader::render,
            test: None,
        }));
        return Ok(());
    }
    let start = Instant::now();
    let mut args = env::args().skip(1);
    let (mut probe, mut reader, mut browser) = (false, false, false);
    let mut extension = None;
    let mut target = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--reader" => reader = true,
            "--browser" => browser = true,
            "--probe" => {
                probe = true;
                reader = true;
            }
            "--extension" => {
                let path = PathBuf::from(
                    args.next()
                        .ok_or("Expected one unpacked extension directory")?,
                );
                if !path.join("manifest.json").is_file() || extension.is_some() {
                    return Err(
                        "Specify exactly one unpacked extension folder containing manifest.json"
                            .into(),
                    );
                }
                extension = Some(std::path::absolute(path)?);
                browser = true;
            }
            "--help" | "-h" => {
                println!("zro-reader [--reader | --probe | --browser] [--extension DIR] [HTTPS_URL | LOCAL_FILE]");
                return Ok(());
            }
            _ if !arg.starts_with("--") && target.is_none() => target = Some(arg),
            _ => return Err("Unexpected argument; see --help".into()),
        }
    }
    if reader && browser {
        return Err("The static reader cannot run extensions or browser mode".into());
    }
    let mut images = images::Images::new(None, None);
    let html = if let Some(input) = target {
        if input.starts_with("https://") || input.starts_with("http://") {
            let url = Url::parse(&input)?;
            if !url.username().is_empty() || url.password().is_some() {
                return Err("Credentials in URLs are unsupported".into());
            }
            if !reader {
                return interactive::run(url.to_string(), extension);
            }
            if url.scheme() != "https" {
                return Err("Static remote documents must use HTTPS".into());
            }
            load(&input)?
        } else {
            let file = std::path::absolute(Path::new(&input))?;
            if !file.is_file() {
                return Err("Expected a regular file".into());
            }
            let url = Url::from_file_path(&file)
                .map_err(|_| "Invalid file path")?
                .to_string();
            let suffix = file
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let raster = matches!(suffix.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
            if browser
                || (!reader
                    && (suffix == "gif"
                        || !raster && !matches!(suffix.as_str(), "html" | "htm" | "txt")))
            {
                return interactive::run(url, extension);
            }
            if raster {
                images.direct = Some(file);
                "<!doctype html><style>html{background:#101010}img{display:block;max-width:100%;max-height:95vh;margin:auto}</style><img src='https://reader.invalid/direct'>".into()
            } else {
                let html = load(&input)?;
                if !reader && suffix != "txt" && dynamic(&html) {
                    return interactive::run(url, extension);
                }
                images.root = file.parent().map(Path::canonicalize).transpose()?;
                if suffix == "txt" {
                    format!(
                        "<pre>{}</pre>",
                        html.replace('&', "&amp;").replace('<', "&lt;")
                    )
                } else {
                    html
                }
            }
        }
    } else if browser {
        return Err("Specify a URL or file to open".into());
    } else {
        include_str!("../welcome.html").to_owned()
    };

    let loaded = start.elapsed();
    let direct = images.direct.is_some();
    let (mut doc, decoded) = document(&html, Arc::new(images));
    if direct && decoded == 0 {
        return Err("Cannot decode image or image exceeds reader limits".into());
    }
    if probe {
        let parsed = start.elapsed();
        let mut viewport = doc.viewport().clone();
        viewport.window_size = (1280, 800);
        doc.set_viewport(viewport);
        doc.resolve(0.0);
        let size = doc.root_element().final_layout.size;
        println!("HTML {} bytes | {decoded} images | input {:?} | parse + decode {:?} | style + layout {:?} | root {} x {} (no paint)",
            html.len(), loaded, parsed - loaded, start.elapsed() - parsed, size.width, size.height);
    } else {
        use blitz_shell::{
            create_default_event_loop, BlitzApplication, BlitzShellEvent, WindowConfig,
        };
        let events = create_default_event_loop::<BlitzShellEvent>();
        let mut app = BlitzApplication::new(events.create_proxy());
        let window = blitz_shell::Window::default_attributes()
            .with_title("zro · Reader lab")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        app.add_window(WindowConfig::with_attributes(
            Box::new(doc) as _,
            anyrender_vello::VelloWindowRenderer::new(),
            window,
        ));
        events.run_app(&mut app)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_and_active_html_use_browser() {
        for tag in [
            "<VIDEO controls>",
            "<audio>",
            "<script type=module>",
            "<iframe>",
            "<canvas>",
        ] {
            assert!(dynamic(tag));
        }
        assert!(!dynamic("<p><img src='photo.jpg'></p>"));
    }
    #[test]
    fn bounded_inline_raster_images_decode() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        for format in [
            image::ImageFormat::Png,
            image::ImageFormat::Jpeg,
            image::ImageFormat::Gif,
            image::ImageFormat::WebP,
        ] {
            let mut data = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(64, 32)
                .write_to(&mut data, format)
                .unwrap();
            let raw = STANDARD.encode(data.into_inner());
            let html = format!(
                "<!doctype html><img src='data:{};base64,{raw}'>",
                format.to_mime_type()
            );
            let (_, decoded) = document(&html, Arc::new(images::Images::new(None, None)));
            assert_eq!(decoded, 1, "{format:?}");
        }
    }
}
