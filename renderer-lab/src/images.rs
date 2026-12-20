//! The static renderer is intentionally not a network client for subresources.
//! Only bounded raster files below the chosen document directory and data:
//! images are passed to Blitz. No remote-to-file fallback or UNC paths.
use base64::{engine::general_purpose::STANDARD, Engine};
use blitz_dom::net::Resource;
use blitz_traits::net::{BoxedHandler, Bytes, NetProvider, Request, Url};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub(crate) fn document(html: &str, images: Arc<Images>) -> (blitz_html::HtmlDocument, usize) {
    let mut doc = blitz_html::HtmlDocument::from_html(
        html,
        blitz_dom::DocumentConfig {
            base_url: Some("https://reader.invalid/".into()),
            net_provider: Some(images.clone()),
            ..Default::default()
        },
    );
    let ready = std::mem::take(&mut *images.ready.lock().unwrap());
    let count = ready.len();
    for resource in ready {
        doc.load_resource(resource);
    }
    (doc, count)
}

const MAX_BYTES: usize = 12 * 1024 * 1024;
const PIXELS: u64 = 16_777_216;

pub struct Images {
    pub root: Option<PathBuf>,
    pub direct: Option<PathBuf>,
    pub ready: Arc<Mutex<Vec<Resource>>>,
    budget: Mutex<(usize, u64, usize)>,
}

impl Images {
    pub fn new(root: Option<PathBuf>, direct: Option<PathBuf>) -> Self {
        Self {
            root,
            direct,
            ready: Default::default(),
            budget: Mutex::new((32 * 1024 * 1024, PIXELS, 128)),
        }
    }

    fn read(&self, url: &Url) -> Option<Vec<u8>> {
        if url.scheme() == "data" {
            let (kind, payload) = url.path().split_once(',')?;
            if kind.starts_with("image/")
                && kind.ends_with(";base64")
                && payload.len() <= MAX_BYTES * 4 / 3
            {
                return STANDARD.decode(payload).ok();
            }
            return None;
        }
        let path = if url.as_str() == "https://reader.invalid/direct" {
            self.direct.clone()?
        } else {
            let root = self.root.as_ref()?;
            if url.scheme() != "https" || url.host_str() != Some("reader.invalid") {
                return None;
            }
            let relative = url.path().strip_prefix('/')?;
            if relative.contains([':', '\\']) || relative.starts_with('/') {
                return None;
            }
            let path = root
                .join(relative.replace("%20", " "))
                .canonicalize()
                .ok()?;
            if !path.starts_with(root) {
                return None;
            }
            path
        };
        let f = File::open(path).ok()?;
        let meta = f.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
            return None;
        }
        let mut raw = Vec::with_capacity(meta.len() as usize);
        f.take(MAX_BYTES as u64 + 1).read_to_end(&mut raw).ok()?;
        Some(raw)
    }
}

impl NetProvider<Resource> for Images {
    fn fetch(&self, id: usize, request: Request, handler: BoxedHandler<Resource>) {
        {
            let mut budget = self.budget.lock().unwrap();
            if budget.2 == 0 || budget.1 == 0 || budget.0 == 0 {
                return;
            }
            budget.2 -= 1;
        }
        let Some(raw) = self.read(&request.url) else {
            return;
        };
        if raw.len() > MAX_BYTES {
            return;
        }
        let Ok(reader) = image::ImageReader::new(Cursor::new(&raw)).with_guessed_format() else {
            return;
        };
        let Ok((w, h)) = reader.into_dimensions() else {
            return;
        };
        let pixels = u64::from(w) * u64::from(h);
        {
            let mut budget = self.budget.lock().unwrap();
            if pixels == 0 || pixels > budget.1 || raw.len() > budget.0 {
                return;
            }
            budget.1 -= pixels;
            budget.0 -= raw.len();
        }
        let ready = self.ready.clone();
        handler.bytes(
            id,
            Bytes::from(raw),
            Arc::new(move |_, result| {
                if let Ok(image @ Resource::Image(..)) = result {
                    ready.lock().unwrap().push(image);
                }
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forbids_external_and_file_fetches() {
        let images = Images::new(None, None);
        for url in [
            "https://example.org/image.png",
            "file:///C:/Windows/win.ini",
            "https://reader.invalid/foo.png",
            "data:text/plain;base64,YQ==",
        ] {
            assert!(images.read(&url.parse().unwrap()).is_none());
        }
        let images = Images::new(
            Some(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("src")
                    .canonicalize()
                    .unwrap(),
            ),
            None,
        );
        assert!(images
            .read(&"https://reader.invalid/main.rs".parse().unwrap())
            .is_some());
        assert!(images
            .read(
                &"https://reader.invalid/%2f/../../Cargo.toml"
                    .parse()
                    .unwrap()
            )
            .is_none());
    }
}
