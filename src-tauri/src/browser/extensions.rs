//! Chrome-extension support via ICoreWebView2Profile7: install from a Web
//! Store CRX (downloaded with a Chrome UA, unpacked by us), load unpacked
//! folders, list / enable / disable / remove. WebView2 persists installed
//! extensions in the profile; our registry.json only carries what WebView2
//! won't tell us (popup page, icon path, source folder).

use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl};

use super::downloads::CHROME_UA;

/// What the frontend sees per extension.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtensionInfo {
    pub id: String,
    pub store_id: Option<String>,
    pub name: String,
    pub enabled: bool,
    pub version: String,
    /// manifest action/browser_action default_popup (relative path)
    pub popup: Option<String>,
    pub options: Option<String>,
    pub side_panel: Option<String>,
    pub has_icon: bool,
    /// Loaded from a user folder outside our store (dev extension) vs unpacked
    /// from a Web Store CRX we manage — drives the reload UI + label.
    pub unpacked: bool,
}

/// Registry entry — the manifest-derived bits keyed by WebView2's extension id.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ExtMeta {
    id: String,
    name: String,
    version: String,
    popup: Option<String>,
    #[serde(default)]
    options: Option<String>,
    #[serde(default)]
    side_panel: Option<String>,
    #[serde(default)]
    ui_version: u8,
    icon: Option<String>, // path relative to folder
    folder: String,
}

/// Resolve once per command. Never run a named profile's operation on "main"
/// if it has no live tab, even if profiles change during an async install.
struct ExtensionHost {
    app: AppHandle,
    view: tauri::Webview,
    data: Option<PathBuf>,
    popup_label: String,
}

impl ExtensionHost {
    fn new(app: AppHandle, profile: Option<String>) -> Result<Self, String> {
        let profile = profile.as_deref().unwrap_or("default");
        let (view, data) = if profile == "default" {
            (app.get_webview("main"), None)
        } else {
            if profile.is_empty()
                || profile.len() > 100
                || !profile
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Err("Invalid browser profile".into());
            }
            let dir = super::tabs::profile_dir(&app, profile).ok_or("Profile unavailable")?;
            let label = {
                let state = app.state::<std::sync::Mutex<super::BrowserState>>();
                let s = state.lock().unwrap();
                s.profile_dirs
                    .iter()
                    .find(|(_, d)| *d == &dir)
                    .map(|(label, _)| label.clone())
            };
            (label.and_then(|l| app.get_webview(&l)), Some(dir))
        };
        let view = view.ok_or("Open a tab in this profile to manage extensions")?;
        Ok(Self {
            app,
            view,
            data,
            popup_label: format!("ext-popup-{profile}"),
        })
    }

    fn close_popup(&self, id: &str) {
        if let Some(p) = self.app.get_webview_window(&self.popup_label) {
            if p.url().is_ok_and(|u| u.host_str() == Some(id)) {
                let _ = p.close();
            }
        }
    }
}

fn extensions_dir(app: &ExtensionHost) -> Result<PathBuf, String> {
    let dir = match &app.data {
        Some(data) => data.join("zro-extensions"),
        None => app
            .app
            .path()
            .app_data_dir()
            .map_err(|e| e.to_string())?
            .join("extensions"),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn registry_path(app: &ExtensionHost) -> Result<PathBuf, String> {
    Ok(extensions_dir(app)?.join("registry.json"))
}

/// An extension is "unpacked" (a dev extension) when its source folder lives
/// OUTSIDE our managed extensions dir — i.e. it came from Load-unpacked, not
/// from a Web Store CRX we downloaded and unpacked ourselves.
fn is_unpacked_folder(app: &ExtensionHost, folder: &str) -> bool {
    match extensions_dir(app) {
        Ok(dir) => !Path::new(folder).starts_with(&dir),
        Err(_) => false,
    }
}

fn load_registry(app: &ExtensionHost) -> Vec<ExtMeta> {
    let mut reg: Vec<ExtMeta> = registry_path(app)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut migrated = false;
    for m in reg.iter_mut().filter(|m| m.ui_version == 0) {
        let folder = Path::new(&m.folder);
        if !folder.join("manifest.json").is_file() {
            continue;
        }
        let (_, _, ui) = read_manifest(folder);
        m.icon = ui.icon;
        m.popup = ui.popup;
        m.options = ui.options;
        m.side_panel = ui.side_panel;
        m.ui_version = 1;
        migrated = true;
    }
    if migrated {
        save_registry(app, &reg);
    }
    reg
}

fn save_registry(app: &ExtensionHost, reg: &[ExtMeta]) {
    if let Ok(p) = registry_path(app) {
        let _ = std::fs::write(p, serde_json::to_string_pretty(reg).unwrap_or_default());
    }
}

fn upsert_registry(app: &ExtensionHost, meta: ExtMeta) {
    let mut reg = load_registry(app);
    reg.retain(|m| m.id != meta.id);
    reg.push(meta);
    save_registry(app, &reg);
}

// ── CRX3 container ────────────────────────────────────────────────────────────

/// A .crx is a signed header followed by a plain ZIP. CRX3: "Cr24" magic,
/// u32 version, u32 header length, header bytes, then the archive.
fn crx_zip_offset(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"Cr24" {
        return Err("not a CRX file (bad magic)".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    match version {
        3 => {
            let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let off = 12 + header_len;
            if off >= bytes.len() {
                return Err("CRX header longer than file".into());
            }
            Ok(off)
        }
        2 => {
            let key_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let sig_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let off = 16 + key_len + sig_len;
            if off >= bytes.len() {
                return Err("CRX header longer than file".into());
            }
            Ok(off)
        }
        v => Err(format!("unsupported CRX version {v}")),
    }
}

fn unpack_crx(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let off = crx_zip_offset(bytes)?;
    let cursor = std::io::Cursor::new(&bytes[off..]);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| e.to_string())?;
    let mut expanded = 0u64;
    if archive.len() > 20000 {
        return Err("Too many extension files".into());
    }
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        expanded = expanded.saturating_add(file.size());
        if expanded > 256 * 1024 * 1024
            || file.enclosed_name().is_none()
            || file.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
        {
            return Err("Invalid or oversized extension package".into());
        }
    }
    archive.extract(dest).map_err(|e| e.to_string())
}

// ── Manifest ──────────────────────────────────────────────────────────────────

#[derive(Default, Debug)]
struct ManifestUi {
    popup: Option<String>,
    options: Option<String>,
    side_panel: Option<String>,
    icon: Option<String>,
}

// Manifest entries can only address files inside this extension.
fn resource_path(value: &serde_json::Value) -> Option<String> {
    let raw = value.as_str()?.trim();
    if raw.starts_with("//") || raw.contains(['\\', ':']) || raw.chars().any(char::is_control) {
        return None;
    }
    let relative = raw.trim_start_matches('/').trim_start_matches("./");
    let path = relative.split(['?', '#']).next()?;
    if path.is_empty() || path.split('/').any(|part| part == ".." || part == ".") {
        return None;
    }
    Some(relative.to_owned())
}

fn best_icon(value: &serde_json::Value) -> Option<String> {
    if value.is_string() {
        return resource_path(value);
    }
    value
        .as_object()?
        .iter()
        .filter_map(|(size, path)| {
            let size = size.parse::<u32>().ok()?;
            Some((size.abs_diff(32), resource_path(path)?))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, path)| path)
}

fn manifest_ui(v: &serde_json::Value) -> ManifestUi {
    let actions = [&v["action"], &v["browser_action"], &v["page_action"]];
    ManifestUi {
        popup: actions
            .iter()
            .find_map(|a| resource_path(&a["default_popup"])),
        icon: actions
            .iter()
            .find_map(|a| best_icon(&a["default_icon"]))
            .or_else(|| best_icon(&v["icons"])),
        options: resource_path(&v["options_ui"]["page"])
            .or_else(|| resource_path(&v["options_page"])),
        side_panel: resource_path(&v["side_panel"]["default_path"]),
    }
}

fn read_manifest(folder: &Path) -> (String, String, ManifestUi) {
    let v: serde_json::Value = std::fs::read_to_string(folder.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(serde_json::Value::Null);

    let mut name = v["name"].as_str().unwrap_or("Extension").to_string();
    // Localized names ("__MSG_appName__") → default_locale messages.json
    if name.starts_with("__MSG_") {
        let key = name
            .trim_start_matches("__MSG_")
            .trim_end_matches("__")
            .to_string();
        let locale = v["default_locale"]
            .as_str()
            .filter(|s| {
                s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
            .unwrap_or("en");
        let resolved =
            std::fs::read_to_string(folder.join("_locales").join(&locale).join("messages.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|m| {
                    // message keys are case-insensitive in Chrome
                    m.as_object().and_then(|o| {
                        o.iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&key))
                            .and_then(|(_, e)| e["message"].as_str().map(String::from))
                    })
                });
        if let Some(n) = resolved {
            name = n;
        }
    }

    let version = v["version"].as_str().unwrap_or("").to_string();
    (name, version, manifest_ui(&v))
}

// ── Profile7 plumbing ─────────────────────────────────────────────────────────

/// Install (or update) the unpacked extension at `folder`; returns WebView2's
/// extension id + name.
#[cfg(windows)]
async fn add_extension_native(
    app: &ExtensionHost,
    folder: &Path,
) -> Result<(String, String), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13};
    use webview2_com::ProfileAddBrowserExtensionCompletedHandler;
    use windows_core::{Interface, HSTRING, PWSTR};

    let wv = &app.view;
    let folder_hs = HSTRING::from(folder);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(String, String), String>>();

    wv.with_webview(move |pwv| unsafe {
        let send_err = |tx: &std::sync::mpsc::Sender<Result<(String, String), String>>,
                        e: String| {
            let _ = tx.send(Err(e));
        };
        let controller = pwv.controller();
        let core = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(e) => return send_err(&tx, e.to_string()),
        };
        let profile = match core
            .cast::<ICoreWebView2_13>()
            .and_then(|c| c.Profile())
            .and_then(|p| p.cast::<ICoreWebView2Profile7>())
        {
            Ok(p) => p,
            Err(e) => return send_err(&tx, format!("extensions unsupported: {e}")),
        };
        let tx2 = tx.clone();
        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
            move |err: windows_core::Result<()>, ext| {
                let result = err.map_err(|e| e.to_string()).and_then(|_| {
                    let ext = ext.ok_or("no extension object returned")?;
                    let mut id = PWSTR::null();
                    let mut name = PWSTR::null();
                    ext.Id(&mut id).map_err(|e| e.to_string())?;
                    ext.Name(&mut name).map_err(|e| e.to_string())?;
                    Ok((webview2_com::take_pwstr(id), webview2_com::take_pwstr(name)))
                });
                let _ = tx2.send(result);
                Ok(())
            },
        ));
        if let Err(e) = profile.AddBrowserExtension(&folder_hs, &handler) {
            send_err(&tx, e.to_string());
        }
    })
    .map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(15))
            .map_err(|_| "AddBrowserExtension timed out".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

/// (id, name, enabled) for every extension WebView2 has installed.
#[cfg(windows)]
async fn list_extensions_native(
    app: &ExtensionHost,
) -> Result<Vec<(String, String, bool)>, String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13};
    use webview2_com::ProfileGetBrowserExtensionsCompletedHandler;
    use windows_core::{Interface, PWSTR};

    let wv = &app.view;
    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<(String, String, bool)>, String>>();

    wv.with_webview(move |pwv| unsafe {
        let controller = pwv.controller();
        let core = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
        };
        let profile = match core
            .cast::<ICoreWebView2_13>()
            .and_then(|c| c.Profile())
            .and_then(|p| p.cast::<ICoreWebView2Profile7>())
        {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(Err(format!("extensions unsupported: {e}")));
                return;
            }
        };
        let tx2 = tx.clone();
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
            move |err: windows_core::Result<()>, list| {
                let result = err.map_err(|e| e.to_string()).and_then(|_| {
                    let list = list.ok_or("no extension list returned")?;
                    let mut count = 0u32;
                    list.Count(&mut count).map_err(|e| e.to_string())?;
                    let mut out = Vec::with_capacity(count as usize);
                    for i in 0..count {
                        let ext = list.GetValueAtIndex(i).map_err(|e| e.to_string())?;
                        let mut id = PWSTR::null();
                        let mut name = PWSTR::null();
                        let mut enabled = windows_core::BOOL::default();
                        ext.Id(&mut id).map_err(|e| e.to_string())?;
                        ext.Name(&mut name).map_err(|e| e.to_string())?;
                        ext.IsEnabled(&mut enabled).map_err(|e| e.to_string())?;
                        out.push((
                            webview2_com::take_pwstr(id),
                            webview2_com::take_pwstr(name),
                            enabled.as_bool(),
                        ));
                    }
                    Ok(out)
                });
                let _ = tx2.send(result);
                Ok(())
            },
        ));
        if let Err(e) = profile.GetBrowserExtensions(&handler) {
            let _ = tx.send(Err(e.to_string()));
        }
    })
    .map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| "GetBrowserExtensions timed out".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Remove or enable/disable by id — both walk the native list to find the
/// live extension object first.
#[cfg(windows)]
async fn mutate_extension_native(
    app: &ExtensionHost,
    ext_id: &str,
    action: ExtAction,
) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13};
    use webview2_com::{
        BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
        ProfileGetBrowserExtensionsCompletedHandler,
    };
    use windows_core::{Interface, PWSTR};

    let wv = &app.view;
    let target = ext_id.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();

    wv.with_webview(move |pwv| unsafe {
        let controller = pwv.controller();
        let core = match controller.CoreWebView2() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
        };
        let profile = match core
            .cast::<ICoreWebView2_13>()
            .and_then(|c| c.Profile())
            .and_then(|p| p.cast::<ICoreWebView2Profile7>())
        {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(Err(format!("extensions unsupported: {e}")));
                return;
            }
        };
        let tx2 = tx.clone();
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
            move |err: windows_core::Result<()>, list| {
                if let Err(e) = err {
                    let _ = tx2.send(Err(e.to_string()));
                    return Ok(());
                }
                let Some(list) = list else {
                    let _ = tx2.send(Err("no extension list".into()));
                    return Ok(());
                };
                let mut count = 0u32;
                let _ = list.Count(&mut count);
                for i in 0..count {
                    let Ok(ext) = list.GetValueAtIndex(i) else {
                        continue;
                    };
                    let mut id = PWSTR::null();
                    if ext.Id(&mut id).is_err() {
                        continue;
                    }
                    if webview2_com::take_pwstr(id) != target {
                        continue;
                    }
                    let tx3 = tx2.clone();
                    let done = match action {
                        ExtAction::Remove => {
                            let h = BrowserExtensionRemoveCompletedHandler::create(Box::new(
                                move |err: windows_core::Result<()>| {
                                    let _ = tx3.send(err.map_err(|e| e.to_string()));
                                    Ok(())
                                },
                            ));
                            ext.Remove(&h)
                        }
                        ExtAction::SetEnabled(on) => {
                            let h = BrowserExtensionEnableCompletedHandler::create(Box::new(
                                move |err: windows_core::Result<()>| {
                                    let _ = tx3.send(err.map_err(|e| e.to_string()));
                                    Ok(())
                                },
                            ));
                            ext.Enable(on, &h)
                        }
                    };
                    if let Err(e) = done {
                        let _ = tx2.send(Err(e.to_string()));
                    }
                    return Ok(());
                }
                let _ = tx2.send(Err(format!("extension {target} not installed")));
                Ok(())
            },
        ));
        if let Err(e) = profile.GetBrowserExtensions(&handler) {
            let _ = tx.send(Err(e.to_string()));
        }
    })
    .map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|_| "extension operation timed out".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Copy)]
enum ExtAction {
    Remove,
    SetEnabled(bool),
}

#[cfg(not(windows))]
async fn add_extension_native(
    _app: &ExtensionHost,
    _folder: &Path,
) -> Result<(String, String), String> {
    Err("extensions are Windows-only".into())
}
#[cfg(not(windows))]
async fn list_extensions_native(
    _app: &ExtensionHost,
) -> Result<Vec<(String, String, bool)>, String> {
    Ok(Vec::new())
}
#[cfg(not(windows))]
async fn mutate_extension_native(
    _app: &ExtensionHost,
    _id: &str,
    _a: ExtAction,
) -> Result<(), String> {
    Err("extensions are Windows-only".into())
}

// ── Shared install path ───────────────────────────────────────────────────────

/// Register an unpacked folder with WebView2 + our registry. Returns the info
/// row the frontend renders.
async fn install_folder(app: &ExtensionHost, folder: &Path) -> Result<ExtensionInfo, String> {
    if !folder.join("manifest.json").is_file() {
        return Err("folder has no manifest.json — not an extension".into());
    }
    let (id, native_name) = add_extension_native(app, folder).await?;
    let (
        name,
        version,
        ManifestUi {
            popup,
            icon,
            options,
            side_panel,
        },
    ) = read_manifest(folder);
    let display_name = if native_name.trim().is_empty() {
        name
    } else {
        native_name
    };
    let folder_str = folder.to_string_lossy().to_string();
    let unpacked = is_unpacked_folder(app, &folder_str);
    upsert_registry(
        app,
        ExtMeta {
            id: id.clone(),
            name: display_name.clone(),
            version: version.clone(),
            popup: popup.clone(),
            options: options.clone(),
            side_panel: side_panel.clone(),
            ui_version: 1,
            icon: icon.clone(),
            folder: folder_str,
        },
    );
    let _ = app.app.emit("extensions-changed", ());
    Ok(ExtensionInfo {
        store_id: (!unpacked).then(|| store_id_from_folder(folder)).flatten(),
        id,
        name: display_name,
        enabled: true,
        version,
        popup,
        options,
        side_panel,
        has_icon: icon.is_some(),
        unpacked,
    })
}

/// Avoid re-adding an extension already registered by the native browser.
async fn existing_extension(app: &ExtensionHost, ext_id: &str) -> Option<ExtensionInfo> {
    let native = list_extensions_native(app).await.ok()?;
    let reg = load_registry(app);
    let source = extensions_dir(app).ok()?.join(ext_id);
    let (id, name, enabled) = native.into_iter().find(|(id, _, _)| {
        id == ext_id
            || reg
                .iter()
                .any(|m| m.id == *id && Path::new(&m.folder) == source)
    })?;
    let meta = reg.iter().find(|m| m.id == id);
    Some(ExtensionInfo {
        store_id: Some(ext_id.to_owned()),
        name: meta
            .map(|m| m.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(name),
        version: meta.map(|m| m.version.clone()).unwrap_or_default(),
        popup: meta.and_then(|m| m.popup.clone()),
        options: meta.and_then(|m| m.options.clone()),
        side_panel: meta.and_then(|m| m.side_panel.clone()),
        has_icon: meta.map(|m| m.icon.is_some()).unwrap_or(false),
        unpacked: meta
            .map(|m| is_unpacked_folder(app, &m.folder))
            .unwrap_or(false),
        id,
        enabled,
    })
}

fn is_webstore_id(s: &str) -> bool {
    s.len() == 32 && s.chars().all(|c| ('a'..='p').contains(&c))
}

// Without a manifest key WebView2 assigns a path-derived runtime ID. Keep
// that ID for API calls, and match the original store listing by directory.
fn store_id_from_folder(folder: &Path) -> Option<String> {
    let id = folder.file_name()?.to_str()?;
    is_webstore_id(id).then(|| id.to_owned())
}

// ── Commands ──────────────────────────────────────────────────────────────────

fn store_url(store: &str, id: &str) -> Result<String, String> {
    match store {
        "chrome" if is_webstore_id(id) => Ok(format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=150.0.0.0&acceptformat=crx3&x=id%3D{id}%26uc"
        )),
        "edge" if is_webstore_id(id) => Ok(format!(
            "https://edge.microsoft.com/extensionwebstorebase/v1/crx?response=redirect&x=id%3D{id}%26installsource%3Dondemand%26uc"
        )),
        "firefox" if (1..=100).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) =>
            Ok(format!("https://addons.mozilla.org/firefox/downloads/latest/{id}/latest.xpi")),
        _ => Err("Invalid extension store or identifier".into()),
    }
}

async fn store_package(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .user_agent(CHROME_UA)
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Extension download failed: HTTP {}", resp.status()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > 64 * 1024 * 1024 {
            return Err("Extension exceeds 64 MiB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

// Firefox packages are downloads only. Never unpack them into WebView2.
#[tauri::command]
pub async fn download_firefox_extension(app: AppHandle, slug: String) -> Result<(), String> {
    use std::io::Write;
    let url = store_url("firefox", &slug)?;
    let bytes = store_package(&url).await?;
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    let name = format!("firefox-{slug}.xpi");
    let path = super::downloads::unique_download_path(
        &dir, &name, &app.state::<super::Downloads>().items.lock().unwrap(),
    );
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
            .map_err(|_| "Mozilla did not return an XPI package".to_owned())?;
        zip.by_name("manifest.json").map_err(|_| "Missing extension manifest".to_owned())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.persist_noclobber(&path).map_err(|e| e.to_string())?;
        Ok::<_, String>(path)
    }).await.map_err(|e| e.to_string())??;
    super::downloads::record_completed(&app, url, &saved);
    Ok(())
}

/// Download the CRX for a Web Store extension id and install it.
#[tauri::command]
pub async fn install_crx_extension(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
    store: Option<String>,
) -> Result<ExtensionInfo, String> {
    let app = ExtensionHost::new(app, profile)?;
    if !is_webstore_id(&ext_id) {
        return Err("invalid extension id".into());
    }
    if let Some(info) = existing_extension(&app, &ext_id).await {
        return Ok(info);
    }
    let source = store.as_deref().unwrap_or("chrome");
    if !matches!(source, "chrome" | "edge") {
        return Err("Only Chrome and Edge packages can be installed".into());
    }
    let bytes = store_package(&store_url(source, &ext_id)?).await?;
    if !bytes.starts_with(b"Cr24") {
        return Err("The store did not return a CRX package for this extension".into());
    }
    let dest = extensions_dir(&app)?.join(&ext_id);
    if dest.exists() {
        return Err("An extension folder already exists. Reload the installed extension or check its source folder.".into());
    }
    let root = extensions_dir(&app)?;
    let staging = tauri::async_runtime::spawn_blocking(move || {
        let tmp = tempfile::Builder::new()
            .prefix("install-")
            .tempdir_in(root)
            .map_err(|e| e.to_string())?;
        unpack_crx(&bytes, tmp.path())?;
        if !tmp.path().join("manifest.json").is_file() {
            return Err("Missing extension manifest".to_owned());
        }
        Ok::<_, String>(tmp)
    })
    .await
    .map_err(|e| e.to_string())??;
    // Keep the source in place for Profile7. On rejection, return only this
    // newly created directory to the temporary owner, allowing a clean retry.
    std::fs::rename(staging.path(), &dest).map_err(|e| e.to_string())?;
    let result = install_folder(&app, &dest).await;
    if let Err(error) = &result {
        if !error.contains("timed out") {
            let _ = std::fs::rename(&dest, staging.path());
        }
    }
    result
}

/// Profile7 re-adds an extension in place from its existing folder. Do not
/// uninstall it or replace its files on disk: reload must preserve user data.
#[tauri::command]
pub async fn reload_extension(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
) -> Result<ExtensionInfo, String> {
    let app = ExtensionHost::new(app, profile)?;
    let meta = load_registry(&app)
        .into_iter()
        .find(|m| m.id == ext_id)
        .ok_or("extension not in registry")?;
    let folder = PathBuf::from(&meta.folder);
    let enabled = list_extensions_native(&app)
        .await?
        .into_iter()
        .any(|(id, _, enabled)| id == ext_id && enabled);
    if !enabled {
        return Err("Enable this extension before reloading".into());
    }
    let manifest = std::fs::read(folder.join("manifest.json")).map_err(|e| e.to_string())?;
    serde_json::from_slice::<serde_json::Value>(&manifest)
        .map_err(|e| format!("Invalid extension manifest: {e}"))?;
    app.close_popup(&ext_id);
    install_folder(&app, &folder).await
}

/// Native folder picker → install the chosen unpacked extension in place.
#[tauri::command]
pub async fn install_unpacked_extension(
    app: AppHandle,
    profile: Option<String>,
) -> Result<Option<ExtensionInfo>, String> {
    let app = ExtensionHost::new(app, profile)?;
    // rfd blocks; keep it off the async runtime
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Pick an unpacked extension folder (contains manifest.json)")
            .pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(folder) = picked else {
        return Ok(None);
    };
    install_folder(&app, &folder).await.map(Some)
}

#[tauri::command]
pub async fn list_extensions(
    app: AppHandle,
    profile: Option<String>,
) -> Result<Vec<ExtensionInfo>, String> {
    let app = ExtensionHost::new(app, profile)?;
    let native = list_extensions_native(&app).await?;
    let reg = load_registry(&app);
    Ok(native
        .into_iter()
        .map(|(id, name, enabled)| {
            let meta = reg.iter().find(|m| m.id == id);
            ExtensionInfo {
                store_id: meta.filter(|m| !is_unpacked_folder(&app, &m.folder))
                    .and_then(|m| store_id_from_folder(Path::new(&m.folder))),
                name: meta
                    .map(|m| m.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or(name),
                version: meta.map(|m| m.version.clone()).unwrap_or_default(),
                popup: meta.and_then(|m| m.popup.clone()),
                options: meta.and_then(|m| m.options.clone()),
                side_panel: meta.and_then(|m| m.side_panel.clone()),
                has_icon: meta.map(|m| m.icon.is_some()).unwrap_or(false),
                unpacked: meta
                    .map(|m| is_unpacked_folder(&app, &m.folder))
                    .unwrap_or(false),
                id,
                enabled,
            }
        })
        .collect())
}

#[tauri::command]
pub async fn remove_extension(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
) -> Result<bool, String> {
    let app = ExtensionHost::new(app, profile)?;
    let name = load_registry(&app)
        .iter()
        .find(|m| m.id == ext_id)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| ext_id.clone());
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        rfd::MessageDialog::new()
            .set_title("Remove extension?")
            .set_description(format!(
                "Remove {name} from zro? Its extension data may be lost."
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    })
    .await
    .map_err(|e| e.to_string())?;
    if !confirmed {
        return Ok(false);
    }
    mutate_extension_native(&app, &ext_id, ExtAction::Remove).await?;
    app.close_popup(&ext_id);
    // Drop our unpacked copy only when it lives inside our extensions dir
    // (never delete a user's own load-unpacked source folder)
    let mut reg = load_registry(&app);
    if let Some(meta) = reg.iter().find(|m| m.id == ext_id) {
        if let Ok(dir) = extensions_dir(&app) {
            let folder = PathBuf::from(&meta.folder);
            if folder.parent() == Some(dir.as_path())
                && folder
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(is_webstore_id)
                && folder.is_dir()
            {
                let _ = std::fs::remove_dir_all(&folder);
            }
        }
    }
    reg.retain(|m| m.id != ext_id);
    save_registry(&app, &reg);
    let _ = app.app.emit("extensions-changed", ());
    Ok(true)
}

#[tauri::command]
pub async fn set_extension_enabled(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
    enabled: bool,
) -> Result<(), String> {
    let app = ExtensionHost::new(app, profile)?;
    mutate_extension_native(&app, &ext_id, ExtAction::SetEnabled(enabled)).await?;
    if !enabled {
        app.close_popup(&ext_id);
    }
    let _ = app.app.emit("extensions-changed", ());
    Ok(())
}

/// Extension icon as a data URL (the UI webview can't reach
/// chrome-extension:// resources — different webview, different origin).
#[tauri::command]
pub async fn get_extension_icon(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
) -> Result<Option<String>, String> {
    let app = ExtensionHost::new(app, profile)?;
    let reg = load_registry(&app);
    let Some(meta) = reg.iter().find(|m| m.id == ext_id) else {
        return Ok(None);
    };
    let Some(icon_rel) = &meta.icon else {
        return Ok(None);
    };
    let Ok(root) = Path::new(&meta.folder).canonicalize() else {
        return Ok(None);
    };
    let Some(relative) = resource_path(&serde_json::json!(icon_rel)) else {
        return Ok(None);
    };
    let Ok(path) = root.join(relative).canonicalize() else {
        return Ok(None);
    };
    if !path.starts_with(&root)
        || !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 2_097_152)
    {
        return Ok(None);
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(None);
    };
    let mime = match path.extension().and_then(|e| e.to_str()) {
        Some("svg") => "image/svg+xml",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Some(format!("data:{mime};base64,{b64}")))
}

// ── Popup window ──────────────────────────────────────────────────────────────

pub(crate) fn dismiss_popup_on_outside_click(app: &AppHandle) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{
            Foundation::POINT,
            UI::{
                Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
                WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT},
            },
        };
        let Some(popup) = app
            .webview_windows()
            .into_iter()
            .find_map(|(label, popup)| label.starts_with("ext-popup-").then_some(popup))
        else {
            return;
        };
        let Ok(hwnd) = popup.hwnd() else {
            return;
        };
        let mut pt = POINT::default();
        // Synthetic activation during clipboard writes is not a dismissal.
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 || GetCursorPos(&mut pt).is_err() {
            return;
        }
        if GetAncestor(WindowFromPoint(pt), GA_ROOT) != hwnd {
            let _ = popup.close();
        }
    }
}

/// A real Chrome-style extension popup: a small always-on-top window anchored
/// under the toolbar icon, not a tab. Closes itself the moment it loses
/// focus, same as every other browser's popup.
#[tauri::command]
pub async fn open_extension_popup(
    app: AppHandle,
    profile: Option<String>,
    ext_id: String,
    popup: String,
    anchor_x: f64,
    anchor_y: f64,
) -> Result<(), String> {
    let app = ExtensionHost::new(app, profile)?;
    let meta = load_registry(&app)
        .into_iter()
        .find(|m| m.id == ext_id)
        .ok_or("Extension is no longer installed")?;
    if meta.popup.as_deref() != Some(popup.as_str()) {
        return Err("Extension popup changed. Reload the extension.".into());
    }
    let url = format!(
        "chrome-extension://{ext_id}/{}",
        popup.trim_start_matches('/')
    )
    .parse::<url::Url>()
    .map_err(|e| e.to_string())?;

    // anchor_x/y arrive as logical (CSS) px within the chrome webview's own
    // viewport — the main window is undecorated, so its outer position is
    // effectively the client-area origin they're measured from.
    let popup_label = app.popup_label;
    let data = app.data;
    let app = app.app;
    let main = app.get_window("main").ok_or("no main window")?;
    let scale = main.scale_factor().map_err(|e| e.to_string())?;
    let main_pos = main
        .outer_position()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(scale);
    let size = main
        .inner_size()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(scale);
    let (w, h) = (360.0_f64.min(size.width), 480.0_f64.min(size.height));
    let x = main_pos.x + anchor_x.clamp(0.0, (size.width - w).max(0.0));
    let y = main_pos.y + anchor_y.clamp(0.0, (size.height - h).max(0.0));

    // Re-clicking a pin (or a different one) reuses the same window.
    for (label, old) in app.webview_windows() {
        if label.starts_with("ext-popup-") && label != popup_label {
            let _ = old.close();
        }
    }
    if let Some(existing) = app.get_webview_window(&popup_label) {
        existing.navigate(url).map_err(|e| e.to_string())?;
        let _ = existing.set_position(tauri::LogicalPosition::new(x, y));
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    // A button inside the popup that opens a page (window.open, target=_blank,
    // or a plain http(s) navigation) or triggers a download would do NOTHING:
    // wry denies new windows without a handler, and the popup has no download
    // sink. Route both back through the main window like a real browser action.
    let app_open = app.clone();
    let app_nav = app.clone();
    let app_dl = app.clone();
    let mut builder =
        tauri::WebviewWindowBuilder::new(&app, &popup_label, WebviewUrl::External(url));
    if let Some(data) = data {
        builder = builder.data_directory(data);
    }
    let win = builder
        .title("")
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .visible(true)
        .shadow(true)
        .browser_extensions_enabled(true)
        // window.open / target=_blank from the popup → open as a tab in the
        // main window, then let the popup dismiss on its own blur.
        .on_new_window(move |url, _features| {
            let u = url.to_string();
            if u.starts_with("http://")
                || u.starts_with("https://")
                || u.starts_with("chrome-extension://")
            {
                let _ = app_open.emit("open-url", serde_json::json!({ "url": u }));
                return tauri::webview::NewWindowResponse::Deny;
            }
            tauri::webview::NewWindowResponse::Allow
        })
        // Same-window http(s) navigation (button sets window.location) → hand
        // it to the main window instead of replacing the popup's own UI.
        // chrome-extension:// stays in-popup (options subpages, routing).
        .on_navigation(move |url| {
            let u = url.to_string();
            if u.starts_with("http://") || u.starts_with("https://") {
                let _ = app_nav.emit("open-url", serde_json::json!({ "url": u }));
                let a = app_nav.clone();
                let label = popup_label.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(p) = a.get_webview_window(&label) {
                        let _ = p.close();
                    }
                });
                return false;
            }
            true
        })
        .on_download(move |_wv, event| super::downloads::handle_download(&app_dl, event))
        // Dark until the popup page paints — the WebView2 default is white,
        // which flashes hard against the dark chrome.
        .background_color(tauri::utils::config::Color(0x0f, 0x0f, 0x0f, 0xff))
        .build()
        .map_err(|e| e.to_string())?;

    // WebView2 startup bounces focus while the popup initializes; an
    // unguarded blur-close fires on that first bounce and the window dies
    // before it paints. Honor blur only once it has actually held focus and
    // survived its first moments.
    let created = std::time::Instant::now();
    let gained = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let closer = win.clone();
    #[cfg(windows)]
    let popup_hwnd = win.hwnd().ok().map(|h| h.0 as isize);
    win.on_window_event(move |event| {
        use std::sync::atomic::Ordering;
        match event {
            tauri::WindowEvent::Focused(true) => gained.store(true, Ordering::SeqCst),
            tauri::WindowEvent::Focused(false) => {
                // gained + 400ms = normal path; the 1.5s age fallback covers
                // tao never delivering Focused(true) because the WebView2
                // child owns keyboard focus. (Clicks back into zro are
                // handled by the main window's Focused(true) in lib.rs.)
                let old_enough = created.elapsed() > std::time::Duration::from_millis(400);
                let stale = created.elapsed() > std::time::Duration::from_millis(1500);
                if (gained.load(Ordering::SeqCst) && old_enough) || stale {
                    // Clipboard writes and permission UI can briefly move
                    // focus from the WebView2 child without the user clicking
                    // outside the popup. Only dismiss when Windows says a
                    // different top-level window actually owns foreground.
                    #[cfg(windows)]
                    if let Some(raw) = popup_hwnd {
                        use windows::Win32::UI::WindowsAndMessaging::{
                            GetAncestor, GetForegroundWindow, GA_ROOT,
                        };
                        unsafe {
                            let foreground = GetForegroundWindow();
                            if foreground.0.is_null() {
                                return;
                            }
                            let root = GetAncestor(foreground, GA_ROOT);
                            if root.0 as isize == raw {
                                return;
                            }
                        }
                    }
                    // Main-window activation is handled only for real outside
                    // clicks. Clipboard APIs can transiently activate it.
                    let app = closer.app_handle().clone();
                    dismiss_popup_on_outside_click(&app);
                }
            }
            _ => {}
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn store_identifiers_are_constrained() {
        let nevos = "afenbjoagijnedghjbidpbkhdmbobaid";
        assert_eq!(store_id_from_folder(&Path::new("extensions").join(nevos)).as_deref(), Some(nevos));
        assert!(store_url("chrome", "afenbjoagijnedghjbidpbkhdmbobaid").is_ok());
        assert!(store_url("edge", "not-a-crx").is_err());
        assert!(store_url("firefox", "../foo").is_err());
        assert!(store_url("firefox", "a?next=https://example.org").is_err());
        assert!(store_url("other", "afenbjoagijnedghjbidpbkhdmbobaid").is_err());
    }

    #[test]
    #[ignore = "downloads public packages without installing or executing them"]
    fn live_store_packages() {
        tauri::async_runtime::block_on(async {
            for (store, id) in [
                ("chrome", "afenbjoagijnedghjbidpbkhdmbobaid"),
                ("edge", "odfafepnkmbhccpbejgmiehpchacaeak"),
                ("firefox", "ublock-origin"),
            ] {
                let bytes = store_package(&store_url(store, id).unwrap()).await.unwrap();
                let tmp = tempfile::tempdir().unwrap();
                let manifest = if store == "firefox" {
                    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
                    serde_json::from_reader::<_, serde_json::Value>(archive.by_name("manifest.json").unwrap()).unwrap()
                } else {
                    unpack_crx(&bytes, tmp.path()).unwrap();
                    serde_json::from_slice(&std::fs::read(tmp.path().join("manifest.json")).unwrap()).unwrap()
                };
                println!("{store}: {} {}", manifest["name"], manifest["version"]);
                assert!(manifest["manifest_version"].is_number());
            }
        });
    }

    #[test]
    fn resolves_action_options_and_icon_paths() {
        let ui = manifest_ui(&json!({
            "action": {"default_popup": "/ui/action.html?popup", "default_icon":{"16":"small.png","32":"action.png"}},
            "icons":{"128":"big.png"}, "options_ui":{"page":"settings.html"},
            "side_panel":{"default_path":"panel/index.html"}
        }));
        assert_eq!(ui.popup.as_deref(), Some("ui/action.html?popup"));
        assert_eq!(ui.options.as_deref(), Some("settings.html"));
        assert_eq!(ui.side_panel.as_deref(), Some("panel/index.html"));
        assert_eq!(ui.icon.as_deref(), Some("action.png"));
        let legacy = manifest_ui(
            &json!({"page_action":{"default_popup":"action.html"},"options_page":"settings.html"}),
        );
        assert_eq!(legacy.popup.as_deref(), Some("action.html"));
        assert_eq!(legacy.options.as_deref(), Some("settings.html"));
    }
    #[test]
    fn refuses_non_extension_paths_and_loads_old_registry() {
        for path in [
            "https://example.org/",
            "//example.org/",
            "../path",
            "a/../b",
            r"C:\a",
            r"\\share",
            "",
        ] {
            assert!(resource_path(&json!(path)).is_none());
        }
        let old: ExtMeta = serde_json::from_value(
            json!({"id":"test", "name":"sample","version":"1","folder":"sample"}),
        )
        .unwrap();
        assert_eq!(old.ui_version, 0);
    }
}
