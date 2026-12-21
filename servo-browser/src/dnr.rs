//! `declarativeNetRequest` for the Servo preview: static rulesets, dynamic
//! and session rules from every enabled extension, checked for each request
//! the engine makes.
//!
//! Memory: domains are kept as 64-bit hashes, not strings, and every rule is
//! reachable through one index (a `requestDomains` entry, else the longest
//! token its `urlFilter` guarantees), so a request only looks at rules that
//! can match it. uBlock Origin Lite's 18k default rules with 113k domains
//! take a few megabytes.

use serde_json::Value;
use std::collections::HashMap;

const MAIN_FRAME: u16 = 1;
const SUB_FRAME: u16 = 2;
const STYLESHEET: u16 = 4;
const SCRIPT: u16 = 8;
const IMAGE: u16 = 16;
const FONT: u16 = 32;
const OBJECT: u16 = 64;
const XHR: u16 = 128;
const PING: u16 = 256;
const CSP_REPORT: u16 = 512;
const MEDIA: u16 = 1024;
const WEBSOCKET: u16 = 2048;
const OTHER: u16 = 4096;
const ALL: u16 = 8191;

fn type_bit(name: &str) -> u16 {
    match name {
        "main_frame" => MAIN_FRAME,
        "sub_frame" => SUB_FRAME,
        "stylesheet" => STYLESHEET,
        "script" => SCRIPT,
        "image" => IMAGE,
        "font" => FONT,
        "object" => OBJECT,
        "xmlhttprequest" => XHR,
        "ping" => PING,
        "csp_report" => CSP_REPORT,
        "media" => MEDIA,
        "websocket" => WEBSOCKET,
        _ => OTHER,
    }
}

/// Resource type for a request, from the `Destination` debug name.
pub fn kind(destination: &str, main_frame: bool) -> u16 {
    match destination {
        "Document" if main_frame => MAIN_FRAME,
        "Document" | "IFrame" | "Frame" => SUB_FRAME,
        "Script" | "ServiceWorker" | "SharedWorker" | "Worker" | "AudioWorklet"
        | "PaintWorklet" | "Xslt" => SCRIPT,
        "Style" => STYLESHEET,
        "Image" => IMAGE,
        "Font" => FONT,
        "Object" | "Embed" => OBJECT,
        "Audio" | "Video" | "Track" => MEDIA,
        "Report" => CSP_REPORT,
        "None" => XHR,
        _ => OTHER,
    }
}

fn hash(s: &str) -> u64 {
    // FNV-1a; stable across runs, so rules and requests agree.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b.to_ascii_lowercase() as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hashes(v: &Value) -> Box<[u64]> {
    let mut out: Vec<u64> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d.as_str())
        .map(|d| hash(d.trim_start_matches('.')))
        .collect();
    out.sort_unstable();
    out.dedup();
    out.into_boxed_slice()
}

/// `host` or one of its parent domains is in `set` (sorted hashes).
fn in_domains(set: &[u64], host: &str) -> bool {
    let mut h = host;
    loop {
        if set.binary_search(&hash(h)).is_ok() {
            return true;
        }
        match h.find('.') {
            Some(i) => h = &h[i + 1..],
            None => return false,
        }
    }
}

pub fn site(host: &str) -> &str {
    // Shortest suffix that is a registrable domain.
    let mut starts: Vec<usize> = host.match_indices('.').map(|(i, _)| i + 1).collect();
    starts.insert(0, 0);
    for &start in starts.iter().rev() {
        let candidate = &host[start..];
        if candidate.contains('.') && servo::is_reg_domain(candidate) {
            return candidate;
        }
    }
    host
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    // Precedence at equal priority, lowest first.
    ModifyHeaders,
    Redirect,
    Upgrade,
    Block,
    AllowAll,
    Allow,
}

struct Rule {
    ext: u16,
    priority: u32,
    kind: Kind,
    redirect: Option<Box<Value>>,
    filter: Option<Box<str>>,
    regex: Option<regex::Regex>,
    case: bool,
    ex_req: Box<[u64]>,
    init: Box<[u64]>,
    ex_init: Box<[u64]>,
    types: u16,
    methods: Box<[Box<str>]>,
    ex_methods: Box<[Box<str>]>,
    /// 0 any, 1 first party, 2 third party.
    party: u8,
}

pub struct Request<'a> {
    pub url: &'a str,
    pub host: &'a str,
    pub kind: u16,
    pub initiator: Option<&'a str>,
    pub method: &'a str,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    None,
    Block,
    /// Serve a file from this extension instead.
    ExtensionPath(String, String),
    Redirect(String),
}

#[derive(Default)]
pub struct Engine {
    exts: Vec<String>,
    rules: Vec<Rule>,
    by_domain: HashMap<u64, Vec<u32>>,
    by_token: HashMap<u64, Vec<u32>>,
    generic: Vec<u32>,
    pub count: usize,
}

fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'%'
}

/// The longest token every URL matching `filter` must contain whole.
fn best_token(filter: &str) -> Option<String> {
    let f = filter.as_bytes();
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < f.len() {
        if !is_token(f[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < f.len() && is_token(f[i]) {
            i += 1;
        }
        let before = start > 0 && f[start - 1] != b'*';
        let after = i < f.len() && f[i] != b'*';
        // `||` and `|` anchors make the token start at a boundary.
        let anchored_start = start >= 1 && f[start - 1] == b'|';
        if (before || anchored_start) && after && i - start >= 2 {
            if best.is_none_or(|(s, e)| i - start > e - s) {
                best = Some((start, i));
            }
        }
    }
    best.map(|(s, e)| filter[s..e].to_ascii_lowercase())
}

fn is_separator(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
}

/// Match a DNR `urlFilter` body (anchors removed) at `url[at..]`.
fn match_here(p: &[u8], u: &[u8], end_anchor: bool) -> bool {
    match p.split_first() {
        None => !end_anchor || u.is_empty(),
        Some((b'*', rest)) => (0..=u.len()).any(|i| match_here(rest, &u[i..], end_anchor)),
        Some((b'^', rest)) => match u.split_first() {
            None => match_here(rest, u, end_anchor),
            Some((&c, tail)) => is_separator(c) && match_here(rest, tail, end_anchor),
        },
        Some((&c, rest)) => {
            u.first().is_some_and(|&x| x == c) && match_here(rest, &u[1..], end_anchor)
        }
    }
}

fn url_filter_matches(filter: &str, url: &str, host_start: usize, host_end: usize) -> bool {
    let (domain, f) = match filter.strip_prefix("||") {
        Some(f) => (true, f),
        None => (false, filter),
    };
    let (start, f) = match f.strip_prefix('|') {
        Some(f) if !domain => (true, f),
        _ => (false, f),
    };
    let (end, f) = match f.strip_suffix('|') {
        Some(f) => (true, f),
        None => (false, f),
    };
    let p = f.as_bytes();
    let u = url.as_bytes();
    if domain {
        let mut at = host_start;
        loop {
            if match_here(p, &u[at..], end) {
                return true;
            }
            match url[at..host_end].find('.') {
                Some(i) => at += i + 1,
                None => return false,
            }
        }
    }
    if start {
        return match_here(p, u, end);
    }
    (0..=u.len()).any(|i| match_here(p, &u[i..], end))
}

impl Engine {
    /// Build from `(extension id, rules)`.
    pub fn build(sources: Vec<(String, Vec<Value>)>) -> Self {
        let mut e = Engine::default();
        for (ext, rules) in sources {
            let ext_index = e.exts.len() as u16;
            e.exts.push(ext);
            for r in rules {
                e.add(ext_index, &r);
            }
        }
        e.count = e.rules.len();
        e
    }

    fn add(&mut self, ext: u16, r: &Value) {
        let c = &r["condition"];
        let a = &r["action"];
        let kind = match a["type"].as_str().unwrap_or("") {
            "block" => Kind::Block,
            "allow" => Kind::Allow,
            "allowAllRequests" => Kind::AllowAll,
            "upgradeScheme" => Kind::Upgrade,
            "redirect" => Kind::Redirect,
            "modifyHeaders" => Kind::ModifyHeaders,
            _ => return,
        };
        if kind == Kind::ModifyHeaders {
            // Responses can't be rewritten from the embedder in Servo 0.9.
            return;
        }
        let regex = match c["regexFilter"].as_str() {
            Some(re) => {
                let case = c["isUrlFilterCaseSensitive"].as_bool().unwrap_or(false);
                match regex::RegexBuilder::new(re)
                    .case_insensitive(!case)
                    .size_limit(1 << 20)
                    .build()
                {
                    Ok(re) => Some(re),
                    Err(_) => return,
                }
            }
            None => None,
        };
        let case = c["isUrlFilterCaseSensitive"].as_bool().unwrap_or(false);
        let filter = c["urlFilter"].as_str().map(|f| {
            if case {
                f.into()
            } else {
                f.to_ascii_lowercase().into_boxed_str()
            }
        });
        let types = match (c["resourceTypes"].as_array(), c["excludedResourceTypes"].as_array()) {
            (Some(t), _) => t.iter().filter_map(|t| t.as_str()).map(type_bit).fold(0, |a, b| a | b),
            (None, Some(x)) => {
                ALL & !x.iter().filter_map(|t| t.as_str()).map(type_bit).fold(0, |a, b| a | b)
            }
            // Without resource types a rule matches everything but the
            // top-level document, unless it allows a frame.
            (None, None) if kind == Kind::AllowAll => MAIN_FRAME | SUB_FRAME,
            (None, None) => ALL & !MAIN_FRAME,
        };
        let names = |k: &str| -> Box<[Box<str>]> {
            c[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str())
                .map(|m| m.to_ascii_lowercase().into_boxed_str())
                .collect()
        };
        let domains: Vec<&str> = c["requestDomains"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d.as_str())
            .collect();
        let rule = Rule {
            ext,
            priority: r["priority"].as_u64().unwrap_or(1) as u32,
            kind,
            redirect: (kind == Kind::Redirect).then(|| Box::new(a["redirect"].clone())),
            filter,
            regex,
            case,
            ex_req: hashes(&c["excludedRequestDomains"]),
            init: hashes(&c["initiatorDomains"]),
            ex_init: hashes(&c["excludedInitiatorDomains"]),
            types,
            methods: names("requestMethods"),
            ex_methods: names("excludedRequestMethods"),
            party: match c["domainType"].as_str() {
                Some("firstParty") => 1,
                Some("thirdParty") => 2,
                _ => 0,
            },
        };
        let index = self.rules.len() as u32;
        if !domains.is_empty() {
            for d in domains {
                self.by_domain
                    .entry(hash(d.trim_start_matches('.')))
                    .or_default()
                    .push(index);
            }
        } else if let Some(token) = rule.filter.as_deref().and_then(best_token) {
            self.by_token.entry(hash(&token)).or_default().push(index);
        } else {
            self.generic.push(index);
        }
        self.rules.push(rule);
    }

    fn rule_matches(&self, r: &Rule, req: &Request, lower: &str, host_start: usize) -> bool {
        if r.types & req.kind == 0 {
            return false;
        }
        if !r.methods.is_empty() && !r.methods.iter().any(|m| m.eq_ignore_ascii_case(req.method)) {
            return false;
        }
        if r.ex_methods.iter().any(|m| m.eq_ignore_ascii_case(req.method)) {
            return false;
        }
        if !r.ex_req.is_empty() && in_domains(&r.ex_req, req.host) {
            return false;
        }
        let initiator = req.initiator.unwrap_or("");
        if !r.init.is_empty() && (initiator.is_empty() || !in_domains(&r.init, initiator)) {
            return false;
        }
        if !r.ex_init.is_empty() && !initiator.is_empty() && in_domains(&r.ex_init, initiator) {
            return false;
        }
        if r.party != 0 {
            let third = !initiator.is_empty() && site(initiator) != site(req.host);
            if (r.party == 2) != third {
                return false;
            }
        }
        let text = if r.case { req.url } else { lower };
        if let Some(f) = &r.filter {
            let host_end = host_start + req.host.len();
            if !url_filter_matches(f, text, host_start, host_end) {
                return false;
            }
        }
        if let Some(re) = &r.regex {
            if !re.is_match(req.url) {
                return false;
            }
        }
        true
    }

    /// Best rule per extension: higher priority first, then Chrome's
    /// precedence (allow, allowAllRequests, block, upgradeScheme, redirect).
    pub fn check(&self, req: &Request, allowed: &HashMap<u16, u32>) -> (Outcome, Vec<(u16, u32)>) {
        if self.rules.is_empty() {
            return (Outcome::None, vec![]);
        }
        let lower = req.url.to_ascii_lowercase();
        let host_start = lower.find("://").map(|i| i + 3).unwrap_or(0);
        let mut best: HashMap<u16, (u32, Kind, u32)> = HashMap::new();
        let mut consider = |i: u32| {
            let r = &self.rules[i as usize];
            if allowed.get(&r.ext).is_some_and(|p| r.priority <= *p) {
                return;
            }
            let rank = (r.priority, r.kind);
            if best
                .get(&r.ext)
                .is_some_and(|&(p, k, _)| (p, k) >= rank)
            {
                return;
            }
            if self.rule_matches(r, req, &lower, host_start) {
                best.insert(r.ext, (r.priority, r.kind, i));
            }
        };
        let mut h = req.host;
        loop {
            if let Some(list) = self.by_domain.get(&hash(h)) {
                list.iter().for_each(|&i| consider(i));
            }
            match h.find('.') {
                Some(i) => h = &h[i + 1..],
                None => break,
            }
        }
        let b = lower.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if !is_token(b[i]) {
                i += 1;
                continue;
            }
            let s = i;
            while i < b.len() && is_token(b[i]) {
                i += 1;
            }
            if let Some(list) = self.by_token.get(&hash(&lower[s..i])) {
                list.iter().for_each(|&i| consider(i));
            }
        }
        self.generic.iter().for_each(|&i| consider(i));

        let mut allow_all = vec![];
        let mut outcome = Outcome::None;
        let mut picks: Vec<_> = best.into_iter().collect();
        picks.sort_by_key(|(ext, _)| *ext);
        for (ext, (priority, kind, index)) in picks {
            match kind {
                Kind::AllowAll => allow_all.push((ext, priority)),
                Kind::Block => outcome = Outcome::Block,
                Kind::Upgrade if outcome == Outcome::None => {
                    if let Some(rest) = req.url.strip_prefix("http://") {
                        outcome = Outcome::Redirect(format!("https://{rest}"));
                    }
                }
                Kind::Redirect if outcome == Outcome::None => {
                    let r = &self.rules[index as usize];
                    if let Some(o) = self.redirect(r, req) {
                        outcome = o;
                    }
                }
                _ => {}
            }
        }
        (outcome, allow_all)
    }

    fn redirect(&self, r: &Rule, req: &Request) -> Option<Outcome> {
        let d = r.redirect.as_deref()?;
        if let Some(path) = d["extensionPath"].as_str() {
            return Some(Outcome::ExtensionPath(
                self.exts[r.ext as usize].clone(),
                path.to_string(),
            ));
        }
        if let Some(url) = d["url"].as_str() {
            return Some(Outcome::Redirect(url.to_string()));
        }
        if let (Some(sub), Some(re)) = (d["regexSubstitution"].as_str(), &r.regex) {
            let caps = re.captures(req.url)?;
            let mut out = String::new();
            let mut chars = sub.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    if let Some(n) = chars.peek().and_then(|d| d.to_digit(10)) {
                        chars.next();
                        out.push_str(caps.get(n as usize).map_or("", |m| m.as_str()));
                        continue;
                    }
                }
                out.push(c);
            }
            return Some(Outcome::Redirect(out));
        }
        let t = &d["transform"];
        if t.is_object() {
            let mut u = url::Url::parse(req.url).ok()?;
            if let Some(s) = t["scheme"].as_str() {
                let _ = u.set_scheme(s);
            }
            if let Some(h) = t["host"].as_str() {
                let _ = u.set_host(Some(h));
            }
            if let Some(p) = t["port"].as_str() {
                let _ = u.set_port(p.parse().ok());
            }
            if let Some(p) = t["path"].as_str() {
                u.set_path(p);
            }
            if let Some(q) = t["query"].as_str() {
                u.set_query((!q.is_empty()).then(|| q.trim_start_matches('?')));
            }
            let qt = &t["queryTransform"];
            if qt.is_object() {
                let remove: Vec<&str> = qt["removeParams"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str())
                    .collect();
                let mut pairs: Vec<(String, String)> = u
                    .query_pairs()
                    .filter(|(k, _)| !remove.contains(&k.as_ref()))
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
                for p in qt["addOrReplaceParams"].as_array().into_iter().flatten() {
                    let (Some(k), Some(v)) = (p["key"].as_str(), p["value"].as_str()) else {
                        continue;
                    };
                    match pairs.iter_mut().find(|(pk, _)| pk == k) {
                        Some(pair) => pair.1 = v.to_string(),
                        None if !p["replaceOnly"].as_bool().unwrap_or(false) => {
                            pairs.push((k.to_string(), v.to_string()))
                        }
                        None => {}
                    }
                }
                if pairs.is_empty() {
                    u.set_query(None);
                } else {
                    u.query_pairs_mut().clear().extend_pairs(pairs);
                }
            }
            if let Some(f) = t["fragment"].as_str() {
                u.set_fragment((!f.is_empty()).then(|| f.trim_start_matches('#')));
            }
            if u.as_str() == req.url {
                return None;
            }
            return Some(Outcome::Redirect(u.into()));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn req<'a>(url: &'a str, host: &'a str, kind: u16, init: Option<&'a str>) -> Request<'a> {
        Request { url, host, kind, initiator: init, method: "get" }
    }
    #[test]
    fn url_filters() {
        let u = "https://ads.example.com/banner/1.js?x=1";
        let hs = 8;
        let he = hs + "ads.example.com".len();
        assert!(url_filter_matches("||example.com^", u, hs, he));
        assert!(url_filter_matches("||ads.example.com/banner/", u, hs, he));
        assert!(!url_filter_matches("||ample.com^", u, hs, he));
        assert!(url_filter_matches("/banner/*.js", u, hs, he));
        assert!(url_filter_matches("|https://ads.", u, hs, he));
        assert!(!url_filter_matches("|http://", u, hs, he));
        assert!(url_filter_matches("x=1|", u, hs, he));
        assert!(url_filter_matches("1.js^", u, hs, he));
        assert_eq!(best_token("||example.com^").as_deref(), Some("example"));
        assert_eq!(best_token("/ad*"), None);
    }
    #[test]
    fn precedence_and_domains() {
        let e = Engine::build(vec![(
            "a".into(),
            vec![
                json!({"id":1,"priority":1,"action":{"type":"block"},"condition":{"requestDomains":["tracker.net"]}}),
                json!({"id":2,"priority":1,"action":{"type":"allow"},"condition":{"urlFilter":"||tracker.net/ok^"}}),
                json!({"id":3,"priority":1,"action":{"type":"block"},"condition":{"urlFilter":"/pixel.gif","domainType":"thirdParty"}}),
                json!({"id":4,"priority":1,"action":{"type":"redirect","redirect":{"extensionPath":"/noop.js"}},"condition":{"urlFilter":"||cdn.ads.com/lib.js","resourceTypes":["script"]}}),
            ],
        )]);
        let none = HashMap::new();
        let check = |u: &str, h: &str, k: u16, i: Option<&str>| e.check(&req(u, h, k, i), &none).0;
        assert_eq!(check("https://x.tracker.net/a.js", "x.tracker.net", SCRIPT, Some("site.com")), Outcome::Block);
        assert_eq!(check("https://tracker.net/ok/1", "tracker.net", SCRIPT, Some("site.com")), Outcome::None);
        assert_eq!(check("https://tracker.net/a", "tracker.net", MAIN_FRAME, None), Outcome::None);
        assert_eq!(check("https://img.cdn.com/pixel.gif", "img.cdn.com", IMAGE, Some("site.com")), Outcome::Block);
        assert_eq!(check("https://img.site.com/pixel.gif", "img.site.com", IMAGE, Some("www.site.com")), Outcome::None);
        assert_eq!(
            check("https://cdn.ads.com/lib.js", "cdn.ads.com", SCRIPT, Some("site.com")),
            Outcome::ExtensionPath("a".into(), "/noop.js".into())
        );
    }
    #[test]
    fn transform_removes_params() {
        let e = Engine::build(vec![(
            "a".into(),
            vec![json!({"id":1,"priority":1,"action":{"type":"redirect","redirect":{"transform":{"queryTransform":{"removeParams":["utm_source"]}}}},"condition":{"urlFilter":"utm_source=","resourceTypes":["main_frame"]}})],
        )]);
        let r = e.check(&req("https://news.com/a?utm_source=x&id=2", "news.com", MAIN_FRAME, None), &HashMap::new()).0;
        assert_eq!(r, Outcome::Redirect("https://news.com/a?id=2".into()));
    }
}
