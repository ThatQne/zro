//! Extension messaging, background pages and the `chrome.*` API calls that
//! need the browser (tabs, scripting, alarms, rules).
//!
//! Background pages start when something needs them (a message, an alarm,
//! first install) and close after 30 idle seconds, like Chrome's MV3
//! service workers, so extensions cost no memory while idle.

use super::*;
use crate::ext::{Extensions, SUFFIX};
use servo::WebViewId;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const IDLE: Duration = Duration::from_secs(30);
const NO_RECEIVER: &str = "Could not establish connection. Receiving end does not exist.";

pub struct Bg {
    pub view: WebView,
    ready: bool,
    queue: Vec<(Value, Option<String>)>,
    last: Instant,
}

pub enum Route {
    /// A reply for `view`'s request `i`.
    Reply { view: WebView, i: u64 },
    /// `scripting.executeScript` results for `view`'s request `i`.
    Exec { view: WebView, i: u64 },
}

pub struct Alarm {
    ext: String,
    name: String,
    when: f64,
    period: Option<f64>,
}

#[derive(Default)]
pub struct Host {
    pub bgs: HashMap<String, Bg>,
    pub routes: HashMap<u64, Route>,
    next: u64,
    pub alarms: Vec<Alarm>,
    started: HashSet<String>,
    pub badges: HashMap<String, String>,
    pub popups: HashMap<String, String>,
    pub engine_job: Option<std::sync::mpsc::Receiver<crate::dnr::Engine>>,
    pub dirty_rules: bool,
    /// When the shell started; background pages get their startup or
    /// install event a few seconds later, one at a time.
    boot: Option<Instant>,
    woken: HashSet<String>,
    /// The toolbar popup opens as a tab; to the extension, the tab that
    /// was active when it opened stays the active one.
    popup_target: Option<(String, WebViewId)>,
}

impl Host {
    pub fn new() -> Self {
        Self { dirty_rules: true, boot: Some(Instant::now()), ..Default::default() }
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64
}

impl Browser {
    fn route(&mut self, r: Route) -> u64 {
        self.host.next += 1;
        self.host.routes.insert(self.host.next, r);
        self.host.next
    }

    fn reply(&self, view: &WebView, i: u64, d: Value) {
        self.ext.post(view, &json!({"t":"reply","i":i,"d":d}), None);
    }

    pub fn tab_info(&self, i: usize) -> Value {
        let v = &self.tabs[i];
        let url = v.url().map(|u| toolbar::external(&u).to_string()).unwrap_or_default();
        json!({
            "id": self.ext.tab_id(v.id()), "index": i, "windowId": 1, "active": i == self.active,
            "highlighted": i == self.active, "selected": i == self.active, "pinned": false,
            "incognito": false, "discarded": false, "autoDiscardable": true, "groupId": -1,
            "url": url, "pendingUrl": url, "title": v.page_title().unwrap_or_default(),
            "status": if v.load_status() == servo::LoadStatus::Complete { "complete" } else { "loading" },
            "width": self.layout.size(&self.window).width, "height": self.layout.size(&self.window).height,
        })
    }

    fn tab_by_id(&self, id: &Value) -> Option<usize> {
        let id = id.as_i64()?;
        self.tabs
            .iter()
            .position(|v| self.ext.tab_id(v.id()) == id)
    }

    fn window_info(&self, populate: bool) -> Value {
        let size = self.window.inner_size();
        let mut w = json!({
            "id": 1, "focused": true, "top": 0, "left": 0, "width": size.width, "height": size.height,
            "incognito": false, "type": "normal", "alwaysOnTop": false,
            "state": if self.window.is_maximized() { "maximized" } else { "normal" },
        });
        if populate {
            w["tabs"] = json!((0..self.tabs.len()).map(|i| self.tab_info(i)).collect::<Vec<_>>());
        }
        w
    }

    /// Open a URL in a new tab through the UI, like a link.
    pub fn open_tab(&self, url: &str, background: bool) {
        self.ext.grant(url);
        self.emit("open-url", json!({"url": url, "background": background}));
    }

    fn ext_url(&self, ext: &str, url: &str) -> String {
        if url.starts_with("http://") || url.starts_with("https://") {
            url.to_string()
        } else if let Some(rest) = url.strip_prefix("chrome-extension://") {
            let (id, path) = rest.split_once('/').unwrap_or((rest, ""));
            format!("https://{id}{SUFFIX}/{path}")
        } else {
            format!("https://{ext}{SUFFIX}/{}", url.trim_start_matches('/'))
        }
    }

    fn bg_spawn(&mut self, ext: &str) -> bool {
        let list = self.ext.list.borrow();
        let Some(x) = list.iter().find(|e| e.id == ext && e.enabled) else {
            return false;
        };
        let url = match &x.background {
            Some((script, _)) if script.ends_with(".html") => format!("{}{script}", x.origin()),
            _ => format!("{}__zro/background.html", x.origin()),
        };
        drop(list);
        let Ok(url) = Url::parse(&url) else { return false };
        let view = WebViewBuilder::new(&self.servo, self.surface.clone())
            .delegate(self.delegate.clone())
            .url(url)
            .build();
        view.hide();
        self.ext.contexts.borrow_mut().insert(view.id(), ext.to_string());
        self.host.bgs.insert(
            ext.to_string(),
            Bg { view, ready: false, queue: vec![], last: Instant::now() },
        );
        true
    }

    /// Deliver to an extension's background page, starting it if needed.
    pub fn bg_post(&mut self, ext: &str, msg: Value, code: Option<String>) -> bool {
        if !self.host.bgs.contains_key(ext) && !self.bg_spawn(ext) {
            return false;
        }
        let bg = self.host.bgs.get_mut(ext).unwrap();
        bg.last = Instant::now();
        if bg.ready {
            self.ext.post(&bg.view, &msg, code.as_deref());
        } else {
            bg.queue.push((msg, code));
        }
        true
    }

    /// Events the extension's background listened to when it last ran.
    fn listens(&self, ext: &str, name: &str) -> bool {
        self.ext.state_get(&["listens", ext]).as_array().is_some_and(|l| l.iter().any(|n| n == name))
    }

    /// Tell background pages about an event. One that is asleep wakes only
    /// if it listens for it and, for page events, may see that page.
    pub fn bg_event(&mut self, name: &str, args: Value) {
        let url = args[0]["url"].as_str().or(args[2]["url"].as_str()).map(str::to_owned);
        let targets: Vec<String> = self
            .ext
            .list
            .borrow()
            .iter()
            .filter(|x| x.enabled && x.background.is_some())
            .filter(|x| {
                self.host.bgs.contains_key(&x.id)
                    || (url.as_deref().is_none_or(|u| x.sees(u)) && self.listens(&x.id, name))
            })
            .map(|x| x.id.clone())
            .collect();
        for ext in targets {
            let msg = json!({"t":"event","e":ext,"name":name,"args":args});
            self.bg_post(&ext, msg, None);
        }
    }

    fn broadcast(&self, ext: &str, msg: &Value) {
        let hosts = self.ext.hosts.borrow();
        let views: Vec<&WebView> = self
            .tabs
            .iter()
            .chain(self.host.bgs.get(ext).map(|b| &b.view))
            .filter(|v| hosts.get(ext).is_some_and(|h| h.contains(&v.id())))
            .collect();
        for v in views {
            self.ext.post(v, msg, None);
        }
    }

    /// First start of a background page this session: `onInstalled` on the
    /// first run of a version, else `onStartup`.
    fn bg_ready(&mut self, ext: &str, view: &WebView, listens: &Value) {
        if listens.is_array() && self.ext.state_get(&["listens", ext]) != *listens {
            self.ext.state_set(&["listens", ext], listens.clone());
        }
        let Some(bg) = self.host.bgs.get_mut(ext).filter(|b| b.view.id() == view.id()) else {
            return;
        };
        bg.ready = true;
        bg.last = Instant::now();
        let view = bg.view.clone();
        let queue = std::mem::take(&mut bg.queue);
        if self.host.started.insert(ext.to_string()) {
            let version = self
                .ext
                .list
                .borrow()
                .iter()
                .find(|e| e.id == ext)
                .map(|e| e.version.clone())
                .unwrap_or_default();
            let seen = self.ext.state_get(&["installed", ext]);
            let event = match seen.as_str() {
                // A private session isn't a new install of anything.
                _ if !self.ext.persistent() => ("runtime.onStartup", json!([])),
                None => ("runtime.onInstalled", json!([{"reason":"install"}])),
                Some(v) if v != version => (
                    "runtime.onInstalled",
                    json!([{"reason":"update","previousVersion":v}]),
                ),
                _ => ("runtime.onStartup", json!([])),
            };
            self.ext.state_set(&["installed", ext], json!(version));
            self.ext.post(
                &view,
                &json!({"t":"event","e":ext,"name":event.0,"args":event.1}),
                None,
            );
        }
        for (msg, code) in queue {
            self.ext.post(&view, &msg, code.as_deref());
        }
    }

    /// Run due alarms, close idle background pages, save storage. Returns
    /// when to look again.
    pub fn ext_tick(&mut self) -> Option<Instant> {
        let now = now_ms();
        // Wake each background once after startup, like Chrome starting
        // service workers for onInstalled/onStartup, so extensions can set
        // up rules and scripts. Idle ones close again after 30 seconds.
        let mut wake_at = None;
        if let Some(boot) = self.host.boot {
            if boot.elapsed() > Duration::from_secs(3) {
                // Only backgrounds that must run now: a new or updated
                // install (onInstalled), or one listening for onStartup.
                let persistent = self.ext.persistent();
                let next = self
                    .ext
                    .list
                    .borrow()
                    .iter()
                    .filter(|x| x.enabled && x.background.is_some())
                    .filter(|x| {
                        let seen = self.ext.state_get(&["installed", &x.id]);
                        (persistent && seen.as_str() != Some(x.version.as_str()))
                            || self.listens(&x.id, "runtime.onStartup")
                    })
                    .map(|x| x.id.clone())
                    .find(|id| !self.host.woken.contains(id));
                match next {
                    Some(id) => {
                        self.host.woken.insert(id.clone());
                        if !self.host.bgs.contains_key(&id) {
                            self.bg_spawn(&id);
                        }
                        wake_at = Some(Instant::now() + Duration::from_millis(400));
                    }
                    None => self.host.boot = None,
                }
            } else {
                wake_at = Some(boot + Duration::from_millis(3050));
            }
        }
        let due: Vec<usize> = (0..self.host.alarms.len())
            .filter(|&i| self.host.alarms[i].when <= now)
            .collect();
        for i in due.into_iter().rev() {
            let a = &self.host.alarms[i];
            let (ext, info) = (
                a.ext.clone(),
                json!({"name":a.name,"scheduledTime":a.when,"periodInMinutes":a.period}),
            );
            match a.period {
                Some(p) => self.host.alarms[i].when = now + p.max(0.5) * 60000.,
                None => {
                    self.host.alarms.remove(i);
                }
            }
            self.bg_post(
                &ext,
                json!({"t":"event","e":ext,"name":"alarms.onAlarm","args":[info]}),
                None,
            );
        }
        let busy: HashSet<WebViewId> = self
            .host
            .routes
            .values()
            .map(|r| match r {
                Route::Reply { view, .. } | Route::Exec { view, .. } => view.id(),
            })
            .collect();
        let idle: Vec<String> = self
            .host
            .bgs
            .iter()
            .filter(|(_, b)| b.last.elapsed() > IDLE && !busy.contains(&b.view.id()))
            .map(|(k, _)| k.clone())
            .collect();
        for ext in idle {
            if let Some(bg) = self.host.bgs.remove(&ext) {
                self.ext.contexts.borrow_mut().remove(&bg.view.id());
                if let Some(h) = self.ext.hosts.borrow_mut().get_mut(&ext) {
                    h.remove(&bg.view.id());
                }
            }
        }
        self.ext.flush();
        if let Some(rx) = &self.host.engine_job {
            if let Ok(engine) = rx.try_recv() {
                eprintln!("Extension rules ready: {}", engine.count);
                crate::netfilter::set_engine(engine);
                self.host.engine_job = None;
            }
        }
        if self.host.dirty_rules && self.host.engine_job.is_none() {
            self.host.dirty_rules = false;
            self.host.engine_job = Some(self.ext.build_rules());
        }
        let next_alarm = self
            .host
            .alarms
            .iter()
            .map(|a| a.when)
            .fold(f64::INFINITY, f64::min);
        let mut next = self
            .host
            .bgs
            .values()
            .map(|b| b.last + IDLE + Duration::from_millis(200))
            .min();
        if next_alarm.is_finite() {
            let t = Instant::now() + Duration::from_millis((next_alarm - now).max(0.) as u64);
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        if self.host.engine_job.is_some() {
            let t = Instant::now() + Duration::from_millis(100);
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        if let Some(t) = wake_at {
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        next
    }

    pub fn ext_process(&mut self) {
        for (view, m) in self.ext.inbox.take() {
            self.ext_message(view, m);
        }
    }

    fn ext_message(&mut self, view: WebView, m: Value) {
        let Some(e) = m["e"].as_str().map(str::to_owned) else { return };
        let i = m["i"].as_u64().unwrap_or(0);
        let privileged = self.ext.context_of(&view).as_deref() == Some(&*e);
        if let Some(bg) = self.host.bgs.get_mut(&e) {
            bg.last = Instant::now();
        }
        match m["k"].as_str().unwrap_or("") {
            "hello" => {
                self.ext
                    .hosts
                    .borrow_mut()
                    .entry(e)
                    .or_default()
                    .insert(view.id());
            }
            "ready" if privileged => self.bg_ready(&e, &view, &m["d"]["listens"]),
            "inject" => {
                let g = m["d"]["g"].as_u64().unwrap_or(0) as usize;
                let list = self.ext.list.borrow();
                let Some(x) = list.iter().find(|x| x.id == e && x.enabled) else { return };
                let Some((code, css, at, world)) = x.group_code(g) else { return };
                let msg = json!({"t":"run","e":e,"at":at,"w":world,"css":css});
                self.ext.post(&view, &msg, Some(&code));
            }
            "storage" => {
                let (result, changes) = self.ext.storage(&e, &m["d"]);
                self.reply(&view, i, result);
                if let Some((area, changes)) = changes {
                    self.broadcast(&e, &json!({"t":"storage","e":e,"area":area,"changes":changes}));
                }
            }
            "msg" => {
                let sender = self.sender(&view, &e);
                // From the background itself there is no other listener here
                // (Chrome would also reach open popups and options pages).
                if self.host.bgs.get(&e).is_some_and(|b| b.view.id() == view.id()) {
                    return self.reply(&view, i, json!({"err": NO_RECEIVER}));
                }
                let has_bg = self.ext.list.borrow().iter().any(|x| x.id == e && x.background.is_some());
                if !has_bg {
                    return self.reply(&view, i, json!({"err": NO_RECEIVER}));
                }
                let r = self.route(Route::Reply { view: view.clone(), i });
                let msg = json!({"t":"msg","e":e,"i":r,"msg":m["d"]["msg"],"sender":sender});
                if !self.bg_post(&e, msg, None) {
                    self.host.routes.remove(&r);
                    self.reply(&view, i, json!({"err": NO_RECEIVER}));
                }
            }
            "xfetch" => {
                let ok = m["d"]["url"]
                    .as_str()
                    .and_then(|u| Url::parse(u).ok())
                    .is_some_and(|u| matches!(u.scheme(), "http" | "https"));
                if !ok {
                    return self.reply(&view, i, json!({"err": "blocked"}));
                }
                let r = self.route(Route::Reply { view: view.clone(), i });
                if !self.bg_post(&e, json!({"t":"xfetch","e":e,"i":r,"req":m["d"]}), None) {
                    self.host.routes.remove(&r);
                    self.reply(&view, i, json!({"err": "blocked"}));
                }
            }
            "reply" => match self.host.routes.remove(&i) {
                Some(Route::Reply { view, i }) => {
                    let d = &m["d"];
                    let d = if let Some(err) = d["err"].as_str() {
                        json!({"err": err})
                    } else {
                        json!({"v": d["v"].clone()})
                    };
                    self.reply(&view, i, d);
                }
                Some(Route::Exec { view, i }) => {
                    let d = &m["d"];
                    let d = match d["err"].as_str() {
                        Some(err) => json!({"err": err}),
                        None => json!({"v":[{"frameId":0,"documentId":"0","result":d["v"]}]}),
                    };
                    self.reply(&view, i, d);
                }
                None => {}
            },
            "api" if privileged => {
                let name = m["d"]["n"].as_str().unwrap_or("").to_string();
                let args = m["d"]["a"].clone();
                match self.ext_api(&view, &e, i, &name, &args) {
                    Some(Ok(v)) => self.reply(&view, i, json!({"v": v})),
                    Some(Err(err)) => self.reply(&view, i, json!({"err": err})),
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn sender(&self, view: &WebView, ext: &str) -> Value {
        let url = view.url().map(|u| u.to_string()).unwrap_or_default();
        let mut s = json!({"id": ext, "url": url, "origin": view.url().map(|u| u.origin().ascii_serialization()), "frameId": 0});
        if let Some(i) = self.tabs.iter().position(|t| t.id() == view.id()) {
            s["tab"] = self.tab_info(i);
        }
        s
    }

    /// `chrome.*` calls from extension pages. `None` means the reply comes
    /// later through a route.
    fn ext_api(
        &mut self,
        view: &WebView,
        ext: &str,
        i: u64,
        name: &str,
        a: &Value,
    ) -> Option<Result<Value, String>> {
        let arg = |n: usize| &a[n];
        Some(Ok(match name {
            "tabs.query" => {
                let q = arg(0);
                let patterns: Vec<String> = match &q["url"] {
                    Value::String(s) => vec![s.clone()],
                    Value::Array(v) => v.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
                    _ => vec![],
                };
                let popup = self.host.popup_target.as_ref().filter(|(url, _)| {
                    view.url().is_some_and(|u| u.as_str().starts_with(url.as_str()))
                });
                let active_id = match popup.and_then(|(_, t)| self.tabs.iter().position(|v| v.id() == *t)) {
                    Some(i) => Some(i),
                    None => (!self.tabs.is_empty()).then_some(self.active),
                };
                let res: Vec<regex::Regex> = patterns
                    .iter()
                    .filter_map(|p| crate::ext::pattern_regex(p))
                    .filter_map(|r| regex::Regex::new(&r).ok())
                    .collect();
                let list: Vec<Value> = (0..self.tabs.len())
                    .map(|i| {
                        let mut t = self.tab_info(i);
                        let on = Some(i) == active_id;
                        t["active"] = json!(on);
                        t["highlighted"] = json!(on);
                        t["selected"] = json!(on);
                        t
                    })
                    .filter(|t| q["active"].as_bool().is_none_or(|a| t["active"] == a))
                    .filter(|t| q["highlighted"].as_bool().is_none_or(|a| t["active"] == a))
                    .filter(|t| q["status"].as_str().is_none_or(|s| t["status"] == s))
                    .filter(|_| q["windowId"].as_i64().is_none_or(|w| w == 1 || w == -2))
                    .filter(|t| {
                        res.is_empty() || res.iter().any(|r| r.is_match(t["url"].as_str().unwrap_or("")))
                    })
                    .collect();
                json!(list)
            }
            "tabs.get" => match self.tab_by_id(arg(0)) {
                Some(i) => self.tab_info(i),
                None => return Some(Err(format!("No tab with id: {}", arg(0)))),
            },
            "tabs.getCurrent" => match self.tabs.iter().position(|t| t.id() == view.id()) {
                Some(i) => self.tab_info(i),
                None => Value::Null,
            },
            "tabs.create" | "windows.create" => {
                let urls: Vec<String> = match &arg(0)["url"] {
                    Value::String(s) => vec![s.clone()],
                    Value::Array(v) => v.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
                    _ => vec!["zro://newtab".into()],
                };
                let background = arg(0)["active"] == false || arg(0)["focused"] == false;
                for u in &urls {
                    let u = if u == "zro://newtab" { u.clone() } else { self.ext_url(ext, u) };
                    self.open_tab(&u, background);
                }
                if name == "windows.create" {
                    self.window_info(false)
                } else {
                    json!({"id":-1,"index":self.tabs.len(),"windowId":1,"active":!background,"url":urls[0],"pendingUrl":urls[0],"status":"loading"})
                }
            }
            "tabs.update" => {
                let (target, props) = if a[0].is_object() { (None, arg(0)) } else { (Some(arg(0)), arg(1)) };
                let idx = match target {
                    Some(id) if !id.is_null() => self.tab_by_id(id),
                    _ => (!self.tabs.is_empty()).then_some(self.active),
                };
                let Some(idx) = idx else { return Some(Err("No tab".into())) };
                if let Some(u) = props["url"].as_str() {
                    if let Ok(u) = Url::parse(&self.ext_url(ext, u)) {
                        self.tabs[idx].load(u);
                    }
                }
                self.tab_info(idx)
            }
            "tabs.reload" => {
                let idx = if a[0].is_number() { self.tab_by_id(arg(0)) } else { Some(self.active) };
                if let Some(v) = idx.and_then(|i| self.tabs.get(i)) {
                    v.reload();
                }
                Value::Null
            }
            "tabs.sendMessage" => {
                let Some(idx) = self.tab_by_id(arg(0)) else { return Some(Err(NO_RECEIVER.into())) };
                let target = self.tabs[idx].clone();
                let hosted = self.ext.hosts.borrow().get(ext).is_some_and(|h| h.contains(&target.id()));
                if !hosted {
                    return Some(Err(NO_RECEIVER.into()));
                }
                let r = self.route(Route::Reply { view: view.clone(), i });
                let sender = json!({"id": ext, "url": format!("https://{ext}{SUFFIX}/"), "origin": format!("https://{ext}{SUFFIX}")});
                self.ext.post(&target, &json!({"t":"msg","e":ext,"i":r,"msg":arg(1),"sender":sender}), None);
                return None;
            }
            "scripting.executeScript" | "scripting.insertCSS" => {
                let inj = arg(0);
                let Some(idx) = self.tab_by_id(&inj["target"]["tabId"]) else {
                    return Some(Err("No tab with that id".into()));
                };
                let target = self.tabs[idx].clone();
                let list = self.ext.list.borrow();
                let Some(x) = list.iter().find(|x| x.id == ext) else { return Some(Ok(Value::Null)) };
                let files: Vec<String> = inj["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f.as_str())
                    .map(|f| String::from_utf8_lossy(&std::fs::read(x.dir.join(f.trim_start_matches('/'))).unwrap_or_default()).into_owned())
                    .collect();
                let code = if name == "scripting.insertCSS" {
                    let css = inj["css"].as_str().map(str::to_owned).unwrap_or_else(|| files.join("\n"));
                    format!("function(){{const s=document.createElement('style');s.textContent={};(document.head||document.documentElement).appendChild(s);}}", json!(css))
                } else if let Some(func) = inj["func"].as_str().or(inj["function"].as_str()) {
                    format!("function(chrome,browser){{return ({func}).apply(null,{});}}", if inj["args"].is_array() { inj["args"].clone() } else { json!([]) })
                } else {
                    format!("function(chrome,browser){{\n{}\n}}", files.join("\n;\n"))
                };
                let cfg = x.content_config(false);
                drop(list);
                let r = self.route(Route::Exec { view: view.clone(), i });
                self.ext.post(&target, &json!({"t":"exec","e":ext,"i":r,"cfg":cfg}), Some(&code));
                return None;
            }
            "scripting.removeCSS" => Value::Null,
            "scripting.registerContentScripts" | "scripting.updateContentScripts" => {
                let old = self.ext.state_get(&["scripts", ext]).as_array().cloned().unwrap_or_default();
                let mut saved = old.clone();
                for s in arg(0).as_array().into_iter().flatten() {
                    let mut s = s.clone();
                    if name.ends_with("updateContentScripts") {
                        // Updates only change the fields they name.
                        if let (Some(prev), Some(obj)) = (old.iter().find(|o| o["id"] == s["id"]), s.as_object()) {
                            let mut merged = prev.clone();
                            for (k, v) in obj {
                                merged[k] = v.clone();
                            }
                            s = merged;
                        }
                    }
                    saved.retain(|o| o["id"] != s["id"]);
                    saved.push(s);
                }
                if saved != old {
                    self.ext.state_set(&["scripts", ext], json!(saved));
                    self.ext.reload_dynamic(ext);
                    self.ext.install(&self.servo);
                }
                Value::Null
            }
            "scripting.getRegisteredContentScripts" => {
                let saved = self.ext.state_get(&["scripts", ext]);
                let ids: Vec<&Value> = arg(0)["ids"].as_array().map(|v| v.iter().collect()).unwrap_or_default();
                json!(saved.as_array().into_iter().flatten().filter(|s| ids.is_empty() || ids.contains(&&s["id"])).collect::<Vec<_>>())
            }
            "scripting.unregisterContentScripts" => {
                let ids: Vec<Value> = arg(0)["ids"].as_array().cloned().unwrap_or_default();
                let old: Vec<Value> = self.ext.state_get(&["scripts", ext]).as_array().cloned().unwrap_or_default();
                let saved: Vec<Value> = old.iter()
                    .filter(|s| !ids.is_empty() && !ids.contains(&s["id"])).cloned().collect();
                if saved != old {
                    self.ext.state_set(&["scripts", ext], json!(saved));
                    self.ext.reload_dynamic(ext);
                    self.ext.install(&self.servo);
                }
                Value::Null
            }
            "alarms.create" => {
                let (name_v, info) = if a[0].is_string() { (arg(0).as_str().unwrap_or(""), arg(1)) } else { ("", arg(0)) };
                let now = now_ms();
                let period = info["periodInMinutes"].as_f64();
                let when = info["when"].as_f64().unwrap_or_else(|| {
                    now + info["delayInMinutes"].as_f64().or(period).unwrap_or(1.).max(0.5) * 60000.
                });
                self.host.alarms.retain(|x| !(x.ext == ext && x.name == name_v));
                self.host.alarms.push(Alarm { ext: ext.into(), name: name_v.into(), when, period });
                Value::Null
            }
            "alarms.get" | "alarms.getAll" => {
                let want = arg(0).as_str().unwrap_or("");
                let list: Vec<Value> = self.host.alarms.iter()
                    .filter(|x| x.ext == ext && (name == "alarms.getAll" || x.name == want))
                    .map(|x| json!({"name":x.name,"scheduledTime":x.when,"periodInMinutes":x.period}))
                    .collect();
                if name == "alarms.get" { list.into_iter().next().unwrap_or(Value::Null) } else { json!(list) }
            }
            "alarms.clear" | "alarms.clearAll" => {
                let want = arg(0).as_str().unwrap_or("").to_string();
                let before = self.host.alarms.len();
                self.host.alarms.retain(|x| !(x.ext == ext && (name == "alarms.clearAll" || x.name == want)));
                json!(self.host.alarms.len() != before)
            }
            "declarativeNetRequest.updateEnabledRulesets" => {
                let mut on: Vec<String> = self.ext.enabled_rulesets(ext);
                for id in arg(0)["disableRulesetIds"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
                    on.retain(|x| x != id);
                }
                for id in arg(0)["enableRulesetIds"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
                    if !on.iter().any(|x| x == id) {
                        on.push(id.to_string());
                    }
                }
                if on != self.ext.enabled_rulesets(ext) {
                    self.ext.state_set(&["rulesets", ext], json!(on));
                    self.host.dirty_rules = true;
                }
                Value::Null
            }
            "declarativeNetRequest.getEnabledRulesets" => json!(self.ext.enabled_rulesets(ext)),
            "declarativeNetRequest.updateDynamicRules" | "declarativeNetRequest.updateSessionRules" => {
                let key = if name.ends_with("DynamicRules") { "dynamic" } else { "session" };
                let remove: Vec<Value> = arg(0)["removeRuleIds"].as_array().cloned().unwrap_or_default();
                let old: Vec<Value> = self.ext.state_get(&[key, ext]).as_array().cloned().unwrap_or_default();
                let mut rules = old.clone();
                rules.retain(|r| !remove.contains(&r["id"]));
                for r in arg(0)["addRules"].as_array().into_iter().flatten() {
                    rules.retain(|o| o["id"] != r["id"]);
                    rules.push(r.clone());
                }
                if rules != old {
                    self.ext.state_set(&[key, ext], json!(rules));
                    self.host.dirty_rules = true;
                }
                Value::Null
            }
            "declarativeNetRequest.getDynamicRules" | "declarativeNetRequest.getSessionRules" => {
                let key = if name.ends_with("DynamicRules") { "dynamic" } else { "session" };
                let ids: Vec<Value> = arg(0)["ruleIds"].as_array().cloned().unwrap_or_default();
                json!(self.ext.state_get(&[key, ext]).as_array().into_iter().flatten()
                    .filter(|r| ids.is_empty() || ids.contains(&r["id"])).collect::<Vec<_>>())
            }
            "declarativeNetRequest.isRegexSupported" => json!({"isSupported": true}),
            "declarativeNetRequest.getAvailableStaticRuleCount" => json!(300000),
            "declarativeNetRequest.getMatchedRules" => json!({"rulesMatchedInfo": []}),
            "declarativeNetRequest.getDisabledRuleIds" => json!([]),
            "declarativeNetRequest.testMatchOutcome" => json!({"matchedRules": []}),
            "action.setBadgeText" => {
                self.host.badges.insert(ext.into(), arg(0)["text"].as_str().unwrap_or("").into());
                Value::Null
            }
            "action.getBadgeText" => json!(self.host.badges.get(ext).cloned().unwrap_or_default()),
            "action.setPopup" => {
                self.host.popups.insert(ext.into(), arg(0)["popup"].as_str().unwrap_or("").into());
                Value::Null
            }
            "action.getPopup" => {
                let p = self.host.popups.get(ext).cloned().or_else(|| {
                    self.ext.list.borrow().iter().find(|x| x.id == ext).and_then(|x| x.popup.clone())
                });
                json!(p.map(|p| self.ext_url(ext, &p)).unwrap_or_default())
            }
            "action.isEnabled" => json!(true),
            "action.getUserSettings" => json!({"isOnToolbar": true}),
            "action.getTitle" => json!(""),
            "action.getBadgeBackgroundColor" => json!([0, 0, 0, 0]),
            "action.openPopup" => {
                self.open_popup(ext);
                Value::Null
            }
            "runtime.openOptionsPage" => {
                let page = self.ext.list.borrow().iter().find(|x| x.id == ext).and_then(|x| x.options.clone());
                if let Some(p) = page {
                    let u = self.ext_url(ext, &p);
                    self.open_tab(&u, false);
                }
                Value::Null
            }
            "runtime.requestUpdateCheck" => json!({"status":"no_update"}),
            "runtime.getContexts" => json!([]),
            "permissions.contains" | "permissions.request" => json!(true),
            "permissions.remove" => json!(false),
            "permissions.getAll" => {
                let list = self.ext.list.borrow();
                let m = list.iter().find(|x| x.id == ext).map(|x| x.manifest.clone()).unwrap_or_default();
                json!({"permissions": m["permissions"], "origins": m["host_permissions"]})
            }
            "management.getSelf" | "management.getAll" => {
                let list = self.ext.list.borrow();
                let me = list.iter().find(|x| x.id == ext).map(|x| json!({
                    "id": x.id, "name": x.name, "version": x.version, "enabled": x.enabled,
                    "type": "extension", "installType": "normal", "mayDisable": true,
                    "description": x.manifest["description"], "offlineEnabled": true,
                }));
                if name == "management.getAll" { json!([me]) } else { me.unwrap_or_default() }
            }
            "windows.get" | "windows.getCurrent" | "windows.getLastFocused" => {
                let opt = if name == "windows.get" { arg(1) } else { arg(0) };
                self.window_info(opt["populate"] == true)
            }
            "windows.getAll" => json!([self.window_info(arg(0)["populate"] == true)]),
            "identity.getAuthToken" | "identity.launchWebAuthFlow" | "identity.getProfileUserInfo" => {
                return Some(Err("Signing in through extensions is not available in the Servo preview".into()))
            }
            "tabs.captureVisibleTab" => return Some(Err("Tab capture is not available in the Servo preview".into())),
            "cookies.getAll" => json!([]),
            "cookies.getAllCookieStores" => json!([{"id":"0","tabIds":[]}]),
            "notifications.create" => {
                let id = if a[0].is_string() { arg(0).clone() } else { json!(format!("n{i}")) };
                id
            }
            "notifications.getAll" => json!({}),
            "notifications.clear" => json!(true),
            "offscreen.hasDocument" => json!(false),
            "webNavigation.getFrame" | "webNavigation.getAllFrames" => {
                let idx = self.tab_by_id(&arg(0)["tabId"]);
                let frame = idx.map(|i| json!({"frameId":0,"parentFrameId":-1,"url":self.tab_info(i)["url"],"errorOccurred":false}));
                if name.ends_with("AllFrames") { json!(frame.into_iter().collect::<Vec<_>>()) } else { frame.unwrap_or_default() }
            }
            "idle.queryState" => json!("active"),
            "commands.getAll" => json!([]),
            "tabs.getZoom" => json!(1.0),
            "tabs.detectLanguage" => json!("und"),
            "userScripts.getScripts" => json!([]),
            _ => Value::Null,
        }))
    }

    /// The extension's toolbar popup, in a tab of its own for now.
    pub fn open_popup(&mut self, ext: &str) {
        let popup = self.host.popups.get(ext).cloned().filter(|p| !p.is_empty()).or_else(|| {
            self.ext.list.borrow().iter().find(|x| x.id == ext).and_then(|x| x.popup.clone())
        });
        match popup {
            Some(p) => {
                let u = self.ext_url(ext, &p);
                if let Some(v) = self.tabs.get(self.active) {
                    let base = u.split(['?', '#']).next().unwrap_or(&u).to_string();
                    self.host.popup_target = Some((base, v.id()));
                }
                self.open_tab(&u, false);
            }
            None => {
                // No popup: Chrome fires action.onClicked with the active tab.
                let tab = (!self.tabs.is_empty()).then(|| self.tab_info(self.active));
                let msg = json!({"t":"event","e":ext,"name":"action.onClicked","args":[tab]});
                self.bg_post(ext, msg, None);
            }
        }
    }

    pub fn page_event(&mut self, id: WebViewId, event: &str) {
        let Some(i) = self.tabs.iter().position(|v| v.id() == id) else { return };
        let tab = self.tab_info(i);
        let tab_id = tab["id"].clone();
        let url = tab["url"].clone();
        match event {
            "page-loading" => {
                for h in self.ext.hosts.borrow_mut().values_mut() {
                    h.remove(&id);
                }
                self.bg_event("webNavigation.onBeforeNavigate", json!([{"tabId":tab_id,"url":url,"frameId":0,"parentFrameId":-1,"timeStamp":now_ms()}]));
                self.bg_event("tabs.onUpdated", json!([tab_id, {"status":"loading","url":url}, tab]));
            }
            "page-loaded" => {
                self.bg_event("webNavigation.onCompleted", json!([{"tabId":tab_id,"url":url,"frameId":0,"timeStamp":now_ms()}]));
                self.bg_event("tabs.onUpdated", json!([tab_id, {"status":"complete"}, tab]));
            }
            "page-title" => self.bg_event("tabs.onUpdated", json!([tab_id, {"title":tab["title"]}, tab])),
            _ => {}
        }
    }

    /// Commands from the React UI that need an answer.
    pub fn ui_call(&mut self, cmd: &str, args: &Value) -> Result<Value, String> {
        let id = args["extId"].as_str().unwrap_or("").to_string();
        match cmd {
            "list_extensions" => Ok(json!(self.ext.list.borrow().iter().map(|x| json!({
                "id": x.id, "name": x.name, "enabled": x.enabled, "version": x.version,
                "popup": x.popup, "options": x.options, "side_panel": Value::Null,
                "has_icon": x.icon.is_some(), "unpacked": false,
            })).collect::<Vec<_>>())),
            "get_extension_icon" => {
                let list = self.ext.list.borrow();
                let Some(x) = list.iter().find(|x| x.id == id) else { return Ok(Value::Null) };
                let Some(icon) = &x.icon else { return Ok(Value::Null) };
                let bytes = std::fs::read(x.dir.join(icon)).map_err(|e| e.to_string())?;
                let kind = if icon.ends_with(".svg") { "image/svg+xml" } else if icon.ends_with(".jpg") || icon.ends_with(".jpeg") { "image/jpeg" } else { "image/png" };
                Ok(json!(format!("data:{kind};base64,{}", base64(&bytes))))
            }
            "open_extension_popup" => {
                self.open_popup(&id);
                Ok(Value::Null)
            }
            "set_extension_enabled" => {
                let enabled = args["enabled"].as_bool().unwrap_or(true);
                if let Some(x) = self.ext.list.borrow_mut().iter_mut().find(|x| x.id == id) {
                    x.enabled = enabled;
                }
                if !enabled {
                    if let Some(bg) = self.host.bgs.remove(&id) {
                        self.ext.contexts.borrow_mut().remove(&bg.view.id());
                    }
                }
                self.ext.save_list();
                self.ext.install(&self.servo);
                self.host.dirty_rules = true;
                Ok(Value::Null)
            }
            "remove_extension" => {
                // The settings UI asks for confirmation before calling this.
                // Only the Servo preview's list changes; the folder and the
                // production install are left alone.
                let before = self.ext.list.borrow().len();
                self.ext.list.borrow_mut().retain(|x| x.id != id);
                self.host.bgs.remove(&id);
                self.host.alarms.retain(|a| a.ext != id);
                self.ext.forget(&id);
                self.ext.save_list();
                self.ext.install(&self.servo);
                self.host.dirty_rules = true;
                Ok(json!(self.ext.list.borrow().len() != before))
            }
            "reload_extension" => {
                let mut list = self.ext.list.borrow_mut();
                let Some(pos) = list.iter().position(|x| x.id == id) else { return Err("Extension not found".into()) };
                let old = &list[pos];
                let fresh = crate::ext::Extension::load(Some(&id), &old.dir.clone(), old.enabled).ok_or("Could not read manifest.json")?;
                let info = json!({"id": fresh.id, "name": fresh.name, "enabled": fresh.enabled, "version": fresh.version,
                    "popup": fresh.popup, "options": fresh.options, "has_icon": fresh.icon.is_some(), "unpacked": false});
                list[pos] = fresh;
                drop(list);
                self.ext.reload_dynamic(&id);
                self.host.bgs.remove(&id);
                self.ext.install(&self.servo);
                self.host.dirty_rules = true;
                Ok(info)
            }
            "get_shield_stats" => Ok(json!({
                "blocked": crate::netfilter::blocked(), "scrubbed": 0,
                "ready": self.host.engine_job.is_none(), "rules": crate::netfilter::rule_count(),
            })),
            "get_resource_sample" => Ok(crate::memory_sample()),
            _ => Err(format!("{cmd} is unavailable in the Servo preview")),
        }
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

impl Extensions {
    pub fn enabled_rulesets(&self, ext: &str) -> Vec<String> {
        if let Some(v) = self.state_get(&["rulesets", ext]).as_array() {
            return v.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect();
        }
        self.list
            .borrow()
            .iter()
            .find(|x| x.id == ext)
            .map(|x| {
                x.manifest["declarative_net_request"]["rule_resources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["enabled"].as_bool().unwrap_or(false))
                    .filter_map(|r| r["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Parse and index every enabled extension's rules off the UI thread.
    pub fn build_rules(&self) -> std::sync::mpsc::Receiver<crate::dnr::Engine> {
        let mut jobs: Vec<(String, Vec<PathBuf>, Vec<Value>)> = vec![];
        for x in self.list.borrow().iter().filter(|x| x.enabled) {
            let on = self.enabled_rulesets(&x.id);
            let files: Vec<PathBuf> = x.manifest["declarative_net_request"]["rule_resources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["id"].as_str().is_some_and(|id| on.iter().any(|o| o == id)))
                .filter_map(|r| r["path"].as_str())
                .map(|p| x.dir.join(p.trim_start_matches('/')))
                .collect();
            let mut extra = vec![];
            for key in ["dynamic", "session"] {
                extra.extend(self.state_get(&[key, &x.id]).as_array().cloned().unwrap_or_default());
            }
            if !files.is_empty() || !extra.is_empty() {
                jobs.push((x.id.clone(), files, extra));
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let sources = jobs
                .into_iter()
                .map(|(id, files, mut rules)| {
                    for f in files {
                        if let Some(list) = std::fs::read(&f)
                            .ok()
                            .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
                        {
                            rules.extend(list);
                        }
                    }
                    (id, rules)
                })
                .collect();
            let _ = tx.send(crate::dnr::Engine::build(sources));
        });
        rx
    }
}
