//! Public, cookie-free reader. Never parse untrusted CSS/active HTML in the
//! shell: reduce a bounded response to text blocks before laying out in Blitz.
use anyrender_vello_cpu::VelloCpuImageRenderer;
use base64::{engine::general_purpose::STANDARD, Engine};
use blitz_traits::net::Url;
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const SOURCE_LIMIT: u64 = 2 * 1024 * 1024;
const CACHE_BYTES: usize = 4 * 1024 * 1024;
const SHEET: u32 = 1536;
const INTRO:&str = "<title>Rust reader</title><h1>Rust reader</h1><p>Enter an HTTPS address in the address bar to read a public article. This tab uses a cookie-free Rust client, Blitz layout and Vello CPU painting.</p><h2>Try a page</h2><a href='https://example.org/'>Example Domain</a><a href='https://www.rust-lang.org/'>The Rust programming language</a><h2>Need JavaScript or extensions?</h2><p>Use a normal tab for signed-in sites, video and interactive apps. Reader tabs are text only. The globe opens the original in a new live tab.</p>";

struct Entry {
    url: String,
    expires: Instant,
    data: Vec<u8>,
}
#[derive(Default)]
struct Cache(VecDeque<Entry>);
impl Cache {
    fn get(&mut self, url: &str) -> Option<Vec<u8>> {
        let now = Instant::now();
        self.0.retain(|e| e.expires > now);
        let i = self.0.iter().position(|e| e.url == url)?;
        let entry = self.0.remove(i)?;
        let compressed = entry.data.clone();
        self.0.push_front(entry);
        Some(compressed)
    }
    fn put(&mut self, entry: Entry) {
        self.0.retain(|e| e.url != entry.url);
        self.0.push_front(entry);
        while self.0.len() > 48
            || self
                .0
                .iter()
                .map(|e| e.url.len() + e.data.len())
                .sum::<usize>()
                > CACHE_BYTES
        {
            self.0.pop_back();
        }
    }
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
static CLIENT: LazyLock<Result<reqwest::blocking::Client, reqwest::Error>> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .https_only(true)
        .user_agent("zro-reader/0.2 (public text reader)")
        .redirect(reqwest::redirect::Policy::limited(5))
        .pool_max_idle_per_host(2)
        .pool_idle_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(12))
        .build()
});
fn public_url(s: &str) -> Option<Url> {
    let u = Url::parse(s).ok()?;
    (u.scheme() == "https"
        && u.has_host()
        && u.username().is_empty()
        && u.password().is_none()
        && s.len() <= 4096)
        .then_some(u)
}
fn ttl(headers: &reqwest::header::HeaderMap) -> u64 {
    use reqwest::header::*;
    if headers.contains_key(SET_COOKIE) || headers.contains_key(VARY) {
        return 0;
    }
    let mut age = 0;
    for line in headers.get_all(CACHE_CONTROL) {
        for token in line.to_str().unwrap_or("").split(',') {
            let token = token.trim().to_ascii_lowercase();
            match token.split('=').next().unwrap_or("") {
                "no-cache" | "no-store" | "private" => return 0,
                "max-age" => {
                    age = token
                        .trim_start_matches("max-age=")
                        .parse::<u64>()
                        .unwrap_or(0)
                }
                _ => {}
            }
        }
    }
    let spent = headers
        .get(AGE)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .unwrap_or(0);
    age.saturating_sub(spent).min(120)
}

fn fetch(input: &str, reload: bool) -> Result<(String, String, bool), String> {
    if input == "zro://reader" {
        return Ok((input.into(), INTRO.into(), false));
    }
    let u = public_url(input).ok_or("Reader accepts public HTTPS documents only")?;
    if reload {
        CACHE.lock().unwrap().0.retain(|e| e.url != input);
    }
    let hit = CACHE.lock().unwrap().get(input);
    if let Some(data) = hit {
        let mut html = String::new();
        DeflateDecoder::new(&data[..])
            .take(SOURCE_LIMIT + 1)
            .read_to_string(&mut html)
            .map_err(|e| e.to_string())?;
        return Ok((input.into(), html, true));
    }
    let response = CLIENT
        .as_ref()
        .map_err(|e| e.to_string())?
        .get(u)
        .header("Accept", "text/html")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let url = response.url().to_string();
    if public_url(&url).is_none()
        || !response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| {
                s.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("text/html")
            })
    {
        return Err("This is not an HTML article. Open the live site instead.".into());
    }
    let lifetime = ttl(response.headers());
    let mut html = String::new();
    response
        .take(SOURCE_LIMIT + 1)
        .read_to_string(&mut html)
        .map_err(|_| "This document needs the live browser's character decoder.")?;
    if html.len() as u64 > SOURCE_LIMIT {
        return Err("Article exceeds the 2 MiB reader limit".into());
    }
    if lifetime > 0 && input == url {
        let mut zipper = DeflateEncoder::new(Vec::new(), Compression::fast());
        zipper
            .write_all(html.as_bytes())
            .map_err(|e| e.to_string())?;
        CACHE.lock().unwrap().put(Entry {
            url: url.clone(),
            expires: Instant::now() + Duration::from_secs(lifetime),
            data: zipper.finish().map_err(|e| e.to_string())?,
        });
    }
    Ok((url, html, false))
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn article(html: &str, url: &str, width: u32, page: u32) -> Result<Value, String> {
    let parsed = dom_query::Document::from(html);
    let title: String = parsed
        .select("title")
        .first()
        .text()
        .chars()
        .take(140)
        .collect();
    parsed
        .select("script,style,noscript,template,nav,footer,form,iframe,svg,[hidden]")
        .remove();
    let target = if parsed.select("article p").exists() {
        "article"
    } else if parsed.select("main p").exists() {
        "main"
    } else {
        "body"
    };
    let root = parsed.select(target).first();
    let mut markup=String::from("<!doctype html><style>html{background:#101010;color:#ddd;font-family:'Segoe UI',sans-serif}body{margin:26px 36px;font-size:17px;line-height:1.55}h1{color:#fafafa;font-size:32px}h2{font-size:22px;font-weight:500}p{margin:0 0 14px}.link{color:#8eaeff;margin:8px 0}</style><body>");
    let mut chars = 0;
    for n in root
        .select("h1,h2,h3,p,blockquote,pre,li")
        .nodes()
        .iter()
        .take(350)
    {
        let name = n.node_name().unwrap_or_default();
        let tag = match name.as_ref() {
            "h1" => "h1",
            "h2" | "h3" => "h2",
            _ => "p",
        };
        let t = n.text().split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            continue;
        }
        chars += t.len();
        if chars > 65536 {
            return Err("Article is too long for the experimental renderer.".into());
        }
        markup.push_str(&format!("<{tag}>{}</{tag}>", escape(&t)));
    }
    if chars == 0 {
        return Err("No readable article. This page may require JavaScript.".into());
    }
    let mut links = Vec::new();
    let base = Url::parse(url).map_err(|e| e.to_string())?;
    for n in root.select("a[href]").nodes().iter().take(60) {
        let Some(link) = n
            .attr("href")
            .and_then(|s| base.join(&s).ok())
            .and_then(|u| public_url(u.as_str()))
        else {
            continue;
        };
        let label = n.text().split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty()
            || links
                .iter()
                .any(|(_, href): &(String, String)| href == link.as_str())
        {
            continue;
        }
        if links.is_empty() {
            markup.push_str("<h2>Links</h2>");
        }
        let label = label.chars().take(90).collect::<String>();
        markup.push_str(&format!(
            "<p id='link{}' class='link'>{}</p>",
            links.len(),
            escape(&label)
        ));
        links.push((label, link.to_string()));
    }
    let (mut doc, _) = crate::images::document(
        &markup,
        std::sync::Arc::new(crate::images::Images::new(None, None)),
    );
    let mut viewport = doc.viewport().clone();
    viewport.window_size = (width, SHEET);
    doc.set_viewport(viewport);
    doc.resolve(0.0);
    let height = (doc.root_element().final_layout.size.height.ceil() as u32 + 40).max(80);
    let pages = height.div_ceil(SHEET);
    if page >= pages {
        return Err("Page outside article".into());
    }
    let offset = page * SHEET;
    let h = (height - offset).min(SHEET);
    if page > 0 {
        doc.set_viewport_scroll(blitz_dom::Point {
            x: 0.,
            y: offset as f64,
        });
    }
    let mut targets = Vec::new();
    for (i, (label, href)) in links.into_iter().enumerate() {
        if let Some(node) = doc
            .get_element_by_id(&format!("link{i}"))
            .and_then(|id| doc.get_node(id))
        {
            let pos = node.absolute_position(0., 0.);
            let y = pos.y - offset as f32;
            let size = node.final_layout.size;
            if y + size.height > 0. && y < h as f32 {
                targets.push(json!({"label":label,"href":href,"x":pos.x,"y":y,"w":size.width,"h":size.height}));
            }
        }
    }
    let pixels = anyrender::render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| blitz_paint::paint_scene(scene, &doc, 1., width, h),
        width,
        h,
    );
    let mut png = Vec::new();
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(&pixels, width, h, image::ExtendedColorType::Rgba8)
    .map_err(|e| e.to_string())?;
    Ok(
        json!({"title":title,"url":url,"image":STANDARD.encode(png),"links":targets,"width":width,"height":h,"pages":pages}),
    )
}

pub fn render(input: String, width: u32, page: u32, reload: bool) -> Result<Value, String> {
    let start = Instant::now();
    let (url, html, hit) = fetch(&input, reload)?;
    static PAINT: Mutex<()> = Mutex::new(());
    let _guard = PAINT.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = article(&html, &url, width.clamp(320, 920), page)?;
    out["hit"] = json!(hit);
    out["ms"] = json!(start.elapsed().as_millis());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paint_reader_and_follow_safe_links() {
        let page = render("zro://reader".into(), 800, 0, false).unwrap();
        assert_eq!(page["links"].as_array().unwrap().len(), 2);
        let png = STANDARD.decode(page["image"].as_str().unwrap()).unwrap();
        let img = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(img.width(), 800);
        assert!(img.pixels().any(|p| p.0[0] > 135 && p.0[3] > 128));
        assert!(public_url("file:///c:/secret").is_none());
        assert!(public_url("https://user:pass@example.org/").is_none());
    }

    #[test]
    fn bounded_cache_expiration_and_opt_out() {
        use reqwest::header::{HeaderMap,HeaderValue,CACHE_CONTROL,SET_COOKIE};
        let mut headers = HeaderMap::new();
        assert_eq!(ttl(&headers), 0);
        headers.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=3600"),
        );
        assert_eq!(ttl(&headers), 120);
        headers.insert(SET_COOKIE, HeaderValue::from_static("private=1"));
        assert_eq!(ttl(&headers), 0);
        headers.remove(SET_COOKIE);
        headers.append(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
        assert_eq!(ttl(&headers), 0);
        let mut cache = Cache::default();
        for n in 0..60 {
            cache.put(Entry {
                url: n.to_string(),
                expires: Instant::now() + Duration::from_secs(5),
                data: vec![1; 102400],
            });
        }
        assert!(cache.get("0").is_none());
        assert!(cache.get("59").is_some());
        assert!(cache.0.iter().map(|e| e.data.len()).sum::<usize>() <= CACHE_BYTES);
        cache.put(Entry {
            url: "59".into(),
            expires: Instant::now(),
            data: vec![0],
        });
        assert!(cache.get("59").is_none());
    }

    #[test]
    fn long_article_is_paged_and_changing_sheet_changes_paint() {
        let html = format!(
            "<title>Page check</title><h1>Top</h1>{}<h2>Bottom</h2>",
            "<p>Text for testing</p>".repeat(60)
        );
        let first = article(&html, "https://example.org", 700, 0).unwrap();
        assert!(first["pages"].as_u64().unwrap() > 1);
        let second = article(&html, "https://example.org", 700, 1).unwrap();
        assert_ne!(first["image"], second["image"]);
    }
}
