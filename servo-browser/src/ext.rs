//! Chrome extensions for the Servo preview: loading, content scripts,
//! extension resources and storage. Messaging and the background runtime
//! live in `ext_host.rs`; network rules in `dnr.rs`.
//!
//! Extensions are served from `https://<id>.zroext.invalid/`. Content
//! scripts run in the page's own world (Servo has no isolated worlds) with a
//! private `chrome` object, so a page can see what an extension adds to its
//! DOM and globals, as with Firefox's `world: "MAIN"`.

use serde_json::{Map, Value, json};
use servo::{UserContentManager, UserScript, WebView, WebViewId};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

pub const SUFFIX: &str = ".zroext.invalid";
/// Content script groups larger than this are sent only to pages they match
/// instead of being parsed on every page.
const INLINE_LIMIT: usize = 256 * 1024;
const RUNTIME: &str = include_str!("ext_runtime.js");

pub struct Group {
    m: Vec<String>,
    x: Vec<String>,
    ig: Vec<String>,
    xg: Vec<String>,
    at: String,
    af: bool,
    world: String,
    js: Vec<String>,
    css: Vec<String>,
}

pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    pub manifest: Value,
    pub enabled: bool,
    pub groups: Vec<Group>,
    pub messages: Value,
    pub popup: Option<String>,
    pub options: Option<String>,
    pub icon: Option<String>,
    /// Background script and whether it is an ES module.
    pub background: Option<(String, bool)>,
    accessible: Vec<String>,
    /// Groups from the manifest; the rest come from scripting.register.
    static_groups: usize,
    /// Sites the extension may see: host permissions and content script
    /// matches. A background page only wakes for page events on these.
    hosts: Vec<regex::Regex>,
}

#[derive(Default)]
pub struct Store {
    areas: HashMap<(String, String), Map<String, Value>>,
    dirty: HashSet<(String, String)>,
}

pub struct Extensions {
    pub list: RefCell<Vec<Extension>>,
    pub secret: String,
    pub entry: String,
    rt: String,
    /// Where saved extension state and storage are read from. A private
    /// session reads the normal profile's, like Chrome's incognito mode,
    /// but never writes it.
    read_dir: Option<PathBuf>,
    /// Global the runtime uses to hand `chrome` to imported modules.
    pub module_key: String,
    profile: Option<PathBuf>,
    pub ucm: RefCell<Option<Rc<UserContentManager>>>,
    scripts: RefCell<Vec<Rc<UserScript>>>,
    pub store: RefCell<Store>,
    /// Messages from pages, queued by the delegate for `Browser::process`.
    pub inbox: RefCell<Vec<(WebView, Value)>>,
    /// Pages and extension contexts that run each extension's scripts.
    pub hosts: RefCell<HashMap<String, HashSet<WebViewId>>>,
    /// Background pages, by extension id, so resources know who may load
    /// privileged files.
    pub contexts: RefCell<HashMap<WebViewId, String>>,
    pub tab_ids: RefCell<HashMap<WebViewId, i64>>,
    next_tab: Cell<i64>,
    pub console: bool,
    /// Installed versions, enabled rulesets, dynamic rules and registered
    /// scripts, saved in the profile. Session rules are dropped on save.
    state: RefCell<Value>,
    pub dnr: RefCell<crate::dnr::Engine>,
    /// Per tab: extensions whose allowAllRequests rule matched the page.
    pub allow_all: RefCell<HashMap<WebViewId, HashMap<u16, u32>>>,
    pub blocked: Cell<u64>,
    /// Extension page URLs zro itself opened, allowed once as privileged.
    pub grants: RefCell<HashSet<String>>,
}

fn random_hex(bytes: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    while out.len() < bytes * 2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_usize(out.len());
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out.truncate(bytes * 2);
    out
}

fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\^$.|?*+()[]{}/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A Chrome match pattern as a JavaScript regular expression source.
pub fn pattern_regex(p: &str) -> Option<String> {
    if p == "<all_urls>" {
        return Some("^(https?|wss?|ftp|file)://".into());
    }
    let (scheme, rest) = p.split_once("://")?;
    let scheme = match scheme {
        "*" => "(https?|wss?)",
        "http" | "https" | "ws" | "wss" | "ftp" | "file" => scheme,
        _ => return None,
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/*"),
    };
    let host_re = if host == "*" {
        "[^/]*".to_string()
    } else if let Some(h) = host.strip_prefix("*.") {
        format!("([^/]*\\.)?{}", regex_escape(&h.to_ascii_lowercase()))
    } else {
        regex_escape(&host.to_ascii_lowercase())
    };
    let port = if host.contains(':') { "" } else { "(:\\d+)?" };
    let path_re = path
        .split('*')
        .map(regex_escape)
        .collect::<Vec<_>>()
        .join(".*");
    Some(format!("^{scheme}://{host_re}{port}{path_re}$"))
}

fn glob_regex(g: &str) -> String {
    let mut out = String::from("^");
    for c in g.chars() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            c => out.push_str(&regex_escape(&c.to_string())),
        }
    }
    out.push('$');
    out
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn group(v: &Value) -> Group {
    let regexes = |k: &str| {
        strings(&v[k])
            .iter()
            .filter_map(|p| pattern_regex(p))
            .collect()
    };
    let globs = |k: &str| strings(&v[k]).iter().map(|g| glob_regex(g)).collect();
    let world = v["world"].as_str().unwrap_or("ISOLATED");
    Group {
        m: regexes("matches"),
        x: {
            let mut x: Vec<String> = regexes("exclude_matches");
            x.extend(regexes("excludeMatches"));
            x
        },
        ig: globs("include_globs"),
        xg: globs("exclude_globs"),
        at: v["run_at"]
            .as_str()
            .or(v["runAt"].as_str())
            .unwrap_or("document_idle")
            .to_string(),
        af: v["all_frames"]
            .as_bool()
            .or(v["allFrames"].as_bool())
            .unwrap_or(false),
        world: if world.eq_ignore_ascii_case("MAIN") {
            "MAIN".into()
        } else {
            "ISOLATED".into()
        },
        js: strings(&v["js"])
            .into_iter()
            .map(|s| s.trim_start_matches('/').to_string())
            .collect(),
        css: strings(&v["css"])
            .into_iter()
            .map(|s| s.trim_start_matches('/').to_string())
            .collect(),
    }
}

/// `_locales/<locale>/messages.json`, keys and placeholders lowercased.
fn messages(dir: &Path, manifest: &Value) -> Value {
    let mut out = Map::new();
    let default = manifest["default_locale"].as_str().unwrap_or("en");
    for locale in [default, "en", "en_US"] {
        let path = dir.join("_locales").join(locale).join("messages.json");
        let Some(v) = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(strip_bom(&b)).ok())
        else {
            continue;
        };
        for (k, m) in v.as_object().into_iter().flatten() {
            let key = k.to_ascii_lowercase();
            if out.contains_key(&key) {
                continue;
            }
            let mut entry = json!({"message": m["message"].as_str().unwrap_or("")});
            if let Some(ph) = m["placeholders"].as_object() {
                entry["placeholders"] = Value::Object(
                    ph.iter()
                        .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                        .collect(),
                );
            }
            out.insert(key, entry);
        }
    }
    Value::Object(out)
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)
}

fn localize(text: &str, messages: &Value) -> String {
    match text
        .strip_prefix("__MSG_")
        .and_then(|s| s.strip_suffix("__"))
    {
        Some(key) => messages[key.to_ascii_lowercase()]["message"]
            .as_str()
            .unwrap_or(text)
            .to_string(),
        None => text.to_string(),
    }
}

/// Derive a Chrome-style id (32 letters a-p) for an unpacked folder.
fn folder_id(dir: &Path) -> String {
    let mut out = String::new();
    let mut h: u64 = 0xcbf29ce484222325;
    let text = dir.to_string_lossy().to_ascii_lowercase();
    for round in 0..4u8 {
        for b in text.bytes().chain([round]) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        for i in 0..8 {
            out.push((b'a' + ((h >> (i * 4)) & 15) as u8) as char);
        }
    }
    out
}

impl Extension {
    pub fn load(id: Option<&str>, dir: &Path, enabled: bool) -> Option<Self> {
        let manifest: Value = serde_json::from_slice(strip_bom(
            &std::fs::read(dir.join("manifest.json")).ok()?,
        ))
        .ok()?;
        let messages = messages(dir, &manifest);
        let id = id.map(str::to_owned).unwrap_or_else(|| folder_id(dir));
        let path = |v: &Value| v.as_str().map(|s| s.trim_start_matches('/').to_string());
        let action = if manifest["action"].is_object() {
            &manifest["action"]
        } else {
            &manifest["browser_action"]
        };
        let icon = manifest["icons"]
            .as_object()
            .and_then(|icons| {
                icons
                    .iter()
                    .max_by_key(|(k, _)| k.parse::<u32>().unwrap_or(0))
                    .and_then(|(_, v)| path(v))
            })
            .or_else(|| path(&action["default_icon"]));
        let bg = &manifest["background"];
        let background = path(&bg["service_worker"])
            .map(|s| (s, bg["type"].as_str() == Some("module")))
            .or_else(|| {
                strings(&bg["scripts"])
                    .first()
                    .map(|s| (s.trim_start_matches('/').to_string(), false))
            })
            .or_else(|| path(&bg["page"]).map(|s| (s, false)));
        let mut accessible = vec![];
        for entry in manifest["web_accessible_resources"]
            .as_array()
            .into_iter()
            .flatten()
        {
            match entry {
                Value::String(s) => accessible.push(s.trim_start_matches('/').to_string()),
                v => accessible.extend(
                    strings(&v["resources"])
                        .iter()
                        .map(|s| s.trim_start_matches('/').to_string()),
                ),
            }
        }
        let groups: Vec<Group> = manifest["content_scripts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(group)
            .collect();
        let hosts = strings(&manifest["host_permissions"])
            .into_iter()
            .chain(strings(&manifest["permissions"]))
            .chain(
                manifest["content_scripts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|c| strings(&c["matches"])),
            )
            .filter_map(|p| pattern_regex(&p))
            .filter_map(|r| regex::Regex::new(&r).ok())
            .collect();
        Some(Self {
            hosts,
            static_groups: groups.len(),
            groups,
            name: localize(manifest["name"].as_str().unwrap_or(&id), &messages),
            version: manifest["version"].as_str().unwrap_or("").to_string(),
            popup: path(&action["default_popup"]),
            options: path(&manifest["options_ui"]["page"]).or_else(|| path(&manifest["options_page"])),
            icon,
            background,
            accessible,
            messages,
            manifest,
            id,
            dir: dir.to_path_buf(),
            enabled,
        })
    }

    pub fn sees(&self, url: &str) -> bool {
        self.hosts.iter().any(|r| r.is_match(url))
    }

    pub fn origin(&self) -> String {
        format!("https://{}{SUFFIX}/", self.id)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read(self.dir.join(rel))
            .map(|b| String::from_utf8_lossy(strip_bom(&b)).into_owned())
            .unwrap_or_default()
    }

    fn css(&self, g: &Group) -> String {
        let css = g
            .css
            .iter()
            .map(|f| self.read(f))
            .collect::<Vec<_>>()
            .join("\n");
        css.replace("__MSG_@@extension_id__", &self.id).replace(
            &format!("chrome-extension://{}", self.id),
            &format!("https://{}{SUFFIX}", self.id),
        )
    }

    /// Code for one group, as a function taking the extension's `chrome`.
    /// `import()` goes through the runtime so imported extension modules
    /// get the same `chrome`, as in Chrome's isolated world.
    pub fn group_code(&self, i: usize) -> Option<(String, String, &str, &str)> {
        let g = self.groups.get(i)?;
        let body = g
            .js
            .iter()
            .map(|f| route_imports(&self.read(f)))
            .collect::<Vec<_>>()
            .join("\n;\n");
        Some((
            // The inner arrow gives the script its own top-level scope, so
            // its own `const browser` or `const fetch` can't clash with ours.
            format!(
                "function(chrome,browser,__zroImport,__zroFetch){{const fetch=__zroFetch||globalThis.fetch;return(()=>{{\n{body}\n}})()}}"
            ),
            self.css(g),
            &g.at,
            &g.world,
        ))
    }

    fn group_size(&self, g: &Group) -> u64 {
        g.js.iter()
            .chain(&g.css)
            .filter_map(|f| std::fs::metadata(self.dir.join(f)).ok())
            .map(|m| m.len())
            .sum()
    }

    /// Settings the content runtime needs, without the code.
    pub fn content_config(&self, with_groups: bool) -> Value {
        let groups: Vec<Value> = if with_groups {
            self.groups
                .iter()
                .map(|g| {
                    json!({"m":g.m,"x":g.x,"ig":g.ig,"xg":g.xg,"at":g.at,"af":g.af,"w":g.world})
                })
                .collect()
        } else {
            vec![]
        };
        json!({"id":self.id,"manifest":self.manifest,"messages":self.messages,"groups":groups})
    }

    fn user_script(&self, rt: &str) -> Option<String> {
        if !self.enabled || self.groups.is_empty() {
            return None;
        }
        let mut cfg = self.content_config(true);
        let mut fns = vec![];
        for (i, g) in self.groups.iter().enumerate() {
            if self.group_size(g) > INLINE_LIMIT as u64 {
                fns.push("null".to_string());
            } else {
                cfg["groups"][i]["css"] = json!(self.css(g));
                fns.push(self.group_code(i)?.0);
            }
        }
        Some(format!(
            "(function(R){{if(R)R.ext({cfg},[\n{}\n]);}})(window[{}]);",
            fns.join(",\n"),
            json!(rt)
        ))
    }

    /// Files a web page may load: `web_accessible_resources` only.
    pub fn accessible(&self, path: &str) -> bool {
        let path = path.trim_start_matches('/');
        self.accessible.iter().any(|g| glob_match(g, path))
    }
}

/// Rewrite dynamic `import(` calls to the runtime's `__zroImport(`.
fn route_imports(code: &str) -> String {
    if !code.contains("import") {
        return code.to_string();
    }
    let b = code.as_bytes();
    let mut out = String::with_capacity(code.len() + 64);
    let mut last = 0;
    let mut i = 0;
    while let Some(at) = code[i..].find("import") {
        let s = i + at;
        let e = s + 6;
        i = e;
        let before = s.checked_sub(1).map(|p| b[p]);
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'.')) {
            continue;
        }
        let mut j = e;
        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        if j < b.len() && b[j] == b'(' {
            out.push_str(&code[last..s]);
            out.push_str("__zroImport");
            last = e;
        }
    }
    out.push_str(&code[last..]);
    out
}

/// Match a path against a `*` / `?` glob.
fn glob_match(glob: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    let p: Vec<char> = glob.chars().collect();
    let t: Vec<char> = text.chars().collect();
    go(&p, &t)
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "html" | "htm" => "text/html; charset=utf-8",
        "json" | "map" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn respond(load: servo::WebResourceLoad, status: u16, mime: &str, body: Vec<u8>) {
    use http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
    let mut r = servo::WebResourceResponse::new(load.request().url.as_url().clone());
    r.status_code = http::StatusCode::from_u16(status).unwrap_or(http::StatusCode::OK);
    if let Ok(v) = HeaderValue::from_str(mime) {
        r.headers.insert(CONTENT_TYPE, v);
    }
    r.headers
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r.headers
        .insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    let mut sink = load.intercept(r);
    if !body.is_empty() {
        sink.send_body_data(body);
    }
    sink.finish();
}

impl Extensions {
    pub fn load(profile: Option<PathBuf>, installed: bool) -> Self {
        let mut list = vec![];
        let read_dir = profile.clone().or_else(crate::profile_path);
        let own = read_dir.as_ref().map(|p| p.join("extensions.json"));
        let saved: Option<Vec<Value>> = own
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok());
        // Extensions production zro has installed are offered here too, read
        // from their folders and never written. Ones removed from the Servo
        // preview stay removed.
        let removed: Vec<String> = read_dir
            .as_ref()
            .and_then(|p| std::fs::read(p.join("extension-state.json")).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| strings(&v["removed"]))
            .unwrap_or_default();
        let entries = if !installed {
            vec![]
        } else {
            let mut entries = saved.clone().unwrap_or_default();
            let prod = std::env::var_os("APPDATA").map(|a| {
                PathBuf::from(a)
                    .join("com.zro.browser")
                    .join("extensions")
                    .join("registry.json")
            });
            for m in prod
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| serde_json::from_slice::<Vec<Value>>(strip_bom(&b)).ok())
                .unwrap_or_default()
            {
                let id = m["id"].as_str().unwrap_or("");
                if !id.is_empty()
                    && !removed.iter().any(|r| r == id)
                    && !entries.iter().any(|e| e["id"] == id)
                {
                    entries.push(json!({"id":id,"folder":m["folder"],"enabled":true}));
                }
            }
            entries
        };
        for e in &entries {
            if let (Some(id), Some(folder)) = (e["id"].as_str(), e["folder"].as_str()) {
                if let Some(x) = Extension::load(
                    Some(id),
                    Path::new(folder),
                    e["enabled"].as_bool().unwrap_or(true),
                ) {
                    list.push(x);
                }
            }
        }
        // Extra unpacked folders for development, never saved.
        for folder in std::env::var("ZRO_SERVO_EXTENSIONS")
            .unwrap_or_default()
            .split(';')
            .filter(|s| !s.is_empty())
        {
            if let Some(x) = Extension::load(None, Path::new(folder), true) {
                if !list.iter().any(|e| e.id == x.id) {
                    list.push(x);
                }
            }
        }
        let this = Self {
            list: RefCell::new(list),
            secret: random_hex(16),
            entry: format!("__zro_in_{}", random_hex(6)),
            rt: format!("__zro_rt_{}", random_hex(6)),
            module_key: format!("__zro_mod_{}", random_hex(6)),
            read_dir,
            profile,
            ucm: Default::default(),
            scripts: Default::default(),
            store: Default::default(),
            inbox: Default::default(),
            hosts: Default::default(),
            contexts: Default::default(),
            tab_ids: Default::default(),
            next_tab: Cell::new(1),
            console: std::env::var_os("ZRO_SERVO_CONSOLE").is_some(),
            state: RefCell::new(json!({})),
            dnr: Default::default(),
            allow_all: Default::default(),
            blocked: Cell::new(0),
            grants: Default::default(),
        };
        if let Some(v) = this
            .read_dir
            .as_ref()
            .and_then(|p| std::fs::read(p.join("extension-state.json")).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(Value::is_object)
        {
            *this.state.borrow_mut() = v;
        }
        let ids: Vec<String> = this.list.borrow().iter().map(|e| e.id.clone()).collect();
        for id in ids {
            this.reload_dynamic(&id);
        }
        if installed
            && this.profile.is_some()
            && saved.as_ref().is_none_or(|s| s.len() != this.list.borrow().len())
        {
            this.save_list();
        }
        this
    }

    /// Whether this session keeps a profile (not `--private`).
    pub fn persistent(&self) -> bool {
        self.profile.is_some()
    }

    pub fn state_get(&self, path: &[&str]) -> Value {
        let state = self.state.borrow();
        let mut v = &*state;
        for k in path {
            v = &v[*k];
        }
        v.clone()
    }

    pub fn state_set(&self, path: &[&str], value: Value) {
        {
            let mut state = self.state.borrow_mut();
            let mut v = &mut *state;
            for k in &path[..path.len() - 1] {
                if !v[*k].is_object() {
                    v[*k] = json!({});
                }
                v = &mut v[*k];
            }
            v[path[path.len() - 1]] = value;
        }
        self.save_state();
    }

    fn save_state(&self) {
        if let Some(p) = &self.profile {
            let mut saved = self.state.borrow().clone();
            saved.as_object_mut().map(|o| o.remove("session"));
            let _ = std::fs::write(
                p.join("extension-state.json"),
                serde_json::to_vec(&saved).unwrap_or_default(),
            );
        }
    }

    /// Re-read scripts registered with `chrome.scripting`.
    pub fn reload_dynamic(&self, ext: &str) {
        let scripts = self.state_get(&["scripts", ext]);
        let mut list = self.list.borrow_mut();
        let Some(x) = list.iter_mut().find(|x| x.id == ext) else { return };
        x.groups.truncate(x.static_groups);
        x.groups
            .extend(scripts.as_array().into_iter().flatten().map(group));
    }

    pub fn save_list(&self) {
        if let Some(p) = &self.profile {
            let v: Vec<Value> = self
                .list
                .borrow()
                .iter()
                .filter(|e| !std::env::var("ZRO_SERVO_EXTENSIONS").unwrap_or_default().contains(&*e.dir.to_string_lossy()))
                .map(|e| json!({"id":e.id,"folder":e.dir,"enabled":e.enabled}))
                .collect();
            let _ = std::fs::write(
                p.join("extensions.json"),
                serde_json::to_vec_pretty(&v).unwrap_or_default(),
            );
        }
    }

    pub fn runtime(&self, mode: &str, cfg: &Value) -> String {
        RUNTIME
            .replace("__ZRO_SECRET__", &self.secret)
            .replace("__ZRO_ENTRY__", &self.entry)
            .replace("__ZRO_RT__", &self.rt)
            .replace("__ZRO_MOD__", &self.module_key)
            .replace("__ZRO_MODE__", mode)
            .replace("__ZRO_CFG__", &cfg.to_string())
    }

    /// The content manager, installing scripts on first use.
    pub fn install_once(&self, servo: &servo::Servo) -> Rc<UserContentManager> {
        let have = self.ucm.borrow().clone();
        have.unwrap_or_else(|| self.install(servo))
    }

    /// (Re)install the content scripts. Changes reach pages on their next
    /// load, as in Chrome.
    pub fn install(&self, servo: &servo::Servo) -> Rc<UserContentManager> {
        let ucm = self
            .ucm
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(UserContentManager::new(servo)))
            .clone();
        for old in self.scripts.borrow_mut().drain(..) {
            ucm.remove_script(old);
        }
        // Script names mark extension code in stack traces (see the
        // Trusted Types note in ext_runtime.js).
        let mut sources = vec![(self.runtime("content", &Value::Null), "zroext://runtime.js".to_string())];
        sources.extend(self.list.borrow().iter().filter_map(|e| {
            e.user_script(&self.rt).map(|s| (s, format!("zroext://{}/content.js", e.id)))
        }));
        sources.push((format!("delete window[{}];", json!(self.rt)), "zroext://runtime.js".into()));
        for (s, name) in sources {
            let script = Rc::new(UserScript::new(s, Some(PathBuf::from(name))));
            ucm.add_script(script.clone());
            self.scripts.borrow_mut().push(script);
        }
        ucm
    }

    /// Map `chrome-extension://<id>/<path>` to where it is served, and
    /// remember it as opened by zro.
    pub fn grant(&self, url: &str) -> Option<url::Url> {
        let mapped = match url.strip_prefix("chrome-extension://") {
            Some(rest) => {
                let (id, path) = rest.split_once('/').unwrap_or((rest, ""));
                format!("https://{id}{SUFFIX}/{path}")
            }
            None => url.to_string(),
        };
        let u = url::Url::parse(&mapped).ok()?;
        if u.host_str().is_some_and(|h| h.ends_with(SUFFIX)) {
            self.grants.borrow_mut().insert(u.to_string());
        }
        Some(u)
    }

    /// Call the page-side entry point.
    pub fn post(&self, view: &WebView, msg: &Value, code: Option<&str>) {
        let js = format!(
            "window[{}]?.({},{msg}{}{})",
            json!(self.entry),
            json!(self.secret),
            if code.is_some() { "," } else { "" },
            code.unwrap_or("")
        );
        view.evaluate_javascript(js, |_| {});
    }

    pub fn tab_id(&self, id: WebViewId) -> i64 {
        *self.tab_ids.borrow_mut().entry(id).or_insert_with(|| {
            let n = self.next_tab.get();
            self.next_tab.set(n + 1);
            n
        })
    }

    /// The extension whose origin this page belongs to, if any.
    pub fn context_of(&self, view: &WebView) -> Option<String> {
        if let Some(id) = self.contexts.borrow().get(&view.id()) {
            return Some(id.clone());
        }
        let url = view.url()?;
        let id = url.host_str()?.strip_suffix(SUFFIX)?.to_string();
        self.list.borrow().iter().any(|e| e.id == id).then_some(id)
    }

    /// Serve `https://<id>.zroext.invalid/<path>`. Web pages only get
    /// `web_accessible_resources`; extension pages get every file.
    pub fn serve(&self, view: &WebView, load: servo::WebResourceLoad) {
        let url = load.request().url.as_url().clone();
        let Some(id) = url
            .host_str()
            .and_then(|h| h.strip_suffix(SUFFIX))
            .map(str::to_owned)
        else {
            return respond(load, 404, "text/plain", vec![]);
        };
        let list = self.list.borrow();
        let Some(ext) = list.iter().find(|e| e.id == id && e.enabled) else {
            return respond(load, 404, "text/plain", vec![]);
        };
        let path = percent_decode(url.path());
        // A top-level extension page is privileged only when zro opened it
        // (toolbar, settings, the extension itself) or the tab is already
        // on that extension; web pages can't navigate into one.
        let privileged = self.context_of(view).as_deref() == Some(&*id)
            || (load.request().is_for_main_frame
                && self.grants.borrow_mut().remove(url.as_str()));
        if path == "/__zro/ext.js" {
            if !privileged {
                return respond(load, 403, "text/plain", vec![]);
            }
            let cfg = ext.content_config(false);
            return respond(load, 200, "text/javascript", self.runtime("page", &cfg).into_bytes());
        }
        if path == "/__zro/background.html" {
            // Extensions without a background still get an empty one when
            // content scripts need the extension origin (see `xfetch`).
            let script = match &ext.background {
                Some((script, _)) if script.ends_with(".html") => {
                    // Background pages are loaded directly.
                    return respond(load, 404, "text/plain", vec![]);
                }
                Some((script, module)) => format!(
                    "<script{} src=\"/{script}\"></script>",
                    if *module { " type=module" } else { "" }
                ),
                None => String::new(),
            };
            let html = format!(
                "<!doctype html><html><head><meta charset=utf-8><script src=\"/__zro/ext.js\"></script>{script}</head><body></body></html>"
            );
            return respond(load, 200, "text/html; charset=utf-8", html.into_bytes());
        }
        let rel = path.trim_start_matches('/');
        if rel.split(['/', '\\']).any(|c| c == ".." || c.contains(':')) {
            return respond(load, 403, "text/plain", vec![]);
        }
        if !privileged && !ext.accessible(rel) {
            return respond(load, 403, "text/plain", vec![]);
        }
        let file = ext.dir.join(rel);
        let Ok(mut body) = std::fs::read(&file) else {
            return respond(load, 404, "text/plain", vec![]);
        };
        let kind = mime(rel);
        // A module a content script imported: bind its `chrome`.
        let token = url
            .query_pairs()
            .find(|(k, _)| k == "zro-mod")
            .map(|(_, v)| v.into_owned())
            .filter(|t| t.len() == 32 && t.bytes().all(|c| c.is_ascii_hexdigit()));
        if let (Some(token), true) = (token, kind == "text/javascript") {
            let mut code = format!(
                "const chrome=globalThis[{}]?.({}),browser=chrome;\n",
                json!(self.module_key),
                json!(token)
            )
            .into_bytes();
            code.extend(body);
            body = code;
        }
        if kind.starts_with("text/html") && privileged {
            // Extension pages get the API before their own scripts.
            let text = String::from_utf8_lossy(&body);
            let tag = "<script src=\"/__zro/ext.js\"></script>";
            let lower = text.to_ascii_lowercase();
            body = match lower.find("<head") {
                Some(i) => {
                    let close = i + lower[i..].find('>').unwrap_or(5) + 1;
                    format!("{}{tag}{}", &text[..close], &text[close..])
                }
                None => format!("{tag}{text}"),
            }
            .into_bytes();
        }
        respond(load, 200, kind, body);
    }

    /// Serve an extension's own file for one of its redirect rules.
    pub fn serve_own(&self, id: &str, path: &str, load: servo::WebResourceLoad) {
        let list = self.list.borrow();
        let rel = path.trim_start_matches('/');
        let file = list
            .iter()
            .find(|e| e.id == id)
            .filter(|_| !rel.split(['/', '\\']).any(|c| c == ".." || c.contains(':')))
            .and_then(|e| std::fs::read(e.dir.join(rel)).ok());
        match file {
            Some(body) => respond(load, 200, mime(rel), body),
            None => {
                let url = load_url(&load);
                load.intercept(servo::WebResourceResponse::new(url)).cancel()
            }
        }
    }

    /// Drop a removed extension's storage and saved state.
    pub fn forget(&self, id: &str) {
        let mut store = self.store.borrow_mut();
        store.areas.retain(|(e, _), _| e != id);
        store.dirty.retain(|(e, _)| e != id);
        drop(store);
        for area in ["local", "sync"] {
            if let Some(p) = self.area_path(id, area) {
                let _ = std::fs::remove_file(p);
            }
        }
        for key in ["installed", "rulesets", "dynamic", "session", "scripts"] {
            if let Some(o) = self.state.borrow_mut()[key].as_object_mut() {
                o.remove(id);
            }
        }
        let mut removed = strings(&self.state_get(&["removed"]));
        if !removed.iter().any(|r| r == id) {
            removed.push(id.to_string());
        }
        self.state.borrow_mut()["removed"] = json!(removed);
        self.save_state();
    }

    fn area_path(&self, ext: &str, area: &str) -> Option<PathBuf> {
        area_file(self.profile.as_ref()?, ext, area)
    }

    fn area<'a>(
        &self,
        store: &'a mut Store,
        ext: &str,
        area: &str,
    ) -> &'a mut Map<String, Value> {
        let key = (ext.to_string(), area.to_string());
        let path = self.read_dir.as_ref().and_then(|d| area_file(d, ext, area));
        store.areas.entry(key).or_insert_with(|| {
            path.and_then(|p| std::fs::read(p).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        })
    }

    /// Run a storage operation. Returns the result and, for writes, the
    /// `onChanged` payload.
    pub fn storage(&self, ext: &str, d: &Value) -> (Value, Option<(String, Value)>) {
        let area_name = d["area"].as_str().unwrap_or("local");
        if !matches!(area_name, "local" | "sync" | "session" | "managed") {
            return (Value::Null, None);
        }
        let mut store = self.store.borrow_mut();
        let data = self.area(&mut store, ext, area_name);
        let keys = &d["keys"];
        let list = |keys: &Value| -> Vec<String> {
            match keys {
                Value::String(s) => vec![s.clone()],
                Value::Array(a) => a.iter().filter_map(|k| k.as_str().map(str::to_owned)).collect(),
                Value::Object(o) => o.keys().cloned().collect(),
                _ => vec![],
            }
        };
        let mut changes = Map::new();
        let result = match d["op"].as_str().unwrap_or("") {
            "get" => match keys {
                Value::Null => Value::Object(data.clone()),
                Value::Object(defaults) => Value::Object(
                    defaults
                        .iter()
                        .map(|(k, v)| (k.clone(), data.get(k).cloned().unwrap_or_else(|| v.clone())))
                        .collect(),
                ),
                k => Value::Object(
                    list(k)
                        .into_iter()
                        .filter_map(|k| data.get(&k).map(|v| (k, v.clone())))
                        .collect(),
                ),
            },
            "keys" => json!(data.keys().collect::<Vec<_>>()),
            "bytes" => {
                let sum: usize = data
                    .iter()
                    .filter(|(k, _)| keys.is_null() || list(keys).contains(k))
                    .map(|(k, v)| k.len() + v.to_string().len())
                    .sum();
                json!(sum)
            }
            "set" if area_name != "managed" => {
                for (k, v) in d["items"].as_object().into_iter().flatten() {
                    let old = data.insert(k.clone(), v.clone());
                    if old.as_ref() != Some(v) {
                        let mut c = json!({"newValue": v});
                        if let Some(o) = old {
                            c["oldValue"] = o;
                        }
                        changes.insert(k.clone(), c);
                    }
                }
                Value::Null
            }
            "remove" if area_name != "managed" => {
                for k in list(keys) {
                    if let Some(old) = data.remove(&k) {
                        changes.insert(k, json!({"oldValue": old}));
                    }
                }
                Value::Null
            }
            "clear" if area_name != "managed" => {
                for (k, old) in std::mem::take(data) {
                    changes.insert(k, json!({"oldValue": old}));
                }
                Value::Null
            }
            _ => Value::Null,
        };
        if changes.is_empty() {
            return (result, None);
        }
        store.dirty.insert((ext.to_string(), area_name.to_string()));
        (result, Some((area_name.to_string(), Value::Object(changes))))
    }

    /// Write changed storage areas to the profile.
    pub fn flush(&self) {
        let mut store = self.store.borrow_mut();
        for (ext, area) in std::mem::take(&mut store.dirty) {
            let Some(path) = self.area_path(&ext, &area) else { continue };
            if let Some(data) = store.areas.get(&(ext, area)) {
                let _ = std::fs::create_dir_all(path.parent().unwrap());
                let _ = std::fs::write(&path, serde_json::to_vec(data).unwrap_or_default());
            }
        }
    }
}

fn area_file(dir: &Path, ext: &str, area: &str) -> Option<PathBuf> {
    (area == "local" || area == "sync").then_some(())?;
    Some(dir.join("extension-storage").join(format!("{ext}.{area}.json")))
}

fn load_url(load: &servo::WebResourceLoad) -> url::Url {
    load.request().url.as_url().clone()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn re(p: &str) -> regex::Regex {
        regex::Regex::new(&pattern_regex(p).unwrap()).unwrap()
    }
    #[test]
    fn match_patterns() {
        assert!(re("*://*.roblox.com/*").is_match("https://www.roblox.com/games/1?x=2"));
        assert!(re("*://*.roblox.com/*").is_match("https://roblox.com/"));
        assert!(!re("*://*.roblox.com/*").is_match("https://notroblox.com/"));
        assert!(re("https://www.youtube.com/*").is_match("https://www.youtube.com/watch?v=1"));
        assert!(!re("https://www.youtube.com/embed/*").is_match("https://www.youtube.com/watch"));
        assert!(re("<all_urls>").is_match("http://localhost:8080/a"));
        assert!(re("http://localhost/*").is_match("http://localhost:8080/a"));
    }
    #[test]
    fn accessible_globs() {
        assert!(glob_match("public/Assets/*", "public/Assets/icon.png"));
        assert!(!glob_match("public/Assets/*", "background.js"));
        assert!(glob_match("intercept.js", "intercept.js"));
        assert!(!glob_match("a.js", "abjs"));
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
    }
    #[test]
    fn imports_are_routed() {
        assert_eq!(
            route_imports("await import(u); x.import(a); reimport(b); import {a} from 'b'; import (c)"),
            "await __zroImport(u); x.import(a); reimport(b); import {a} from 'b'; __zroImport (c)"
        );
    }
}
