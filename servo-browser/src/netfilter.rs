//! Extension network rules (see dnr.rs) applied on Servo's network runtime.
//!
//! Servo asks the embedder about every request before fetching it
//! (`WebResourceRequested`), answered on zro's main thread, which also paints
//! and waits for the display. Each request then waited up to a frame or two
//! before its fetch could start: ~30 ms per cached script on YouTube, one
//! script after another. The rules are plain data, so they are evaluated right
//! where the request is (`hook`), and only requests zro must answer itself
//! (its own pages, extension files) still go to the main thread.

use crate::dnr;
use net::request_interceptor::{InterceptDecision, set_intercept_hook};
use servo::{WebResourceRequest, WebViewId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, RwLock};

/// What `decide` needs, shared by the network runtime and the main thread.
#[derive(Default)]
struct Shared {
    engine: RwLock<Arc<dnr::Engine>>,
    /// Per tab: extensions whose allowAllRequests rule matched the page.
    allow_all: Mutex<HashMap<WebViewId, HashMap<u16, u32>>>,
    /// Per tab: the host of the page it shows, the initiator of requests
    /// that carry no referrer.
    pages: Mutex<HashMap<WebViewId, String>>,
    blocked: AtomicU64,
}

static SHARED: LazyLock<Shared> = LazyLock::new(Shared::default);
/// The UI webview, which answers all of its own requests (see toolbar.rs).
static UI_VIEW: OnceLock<WebViewId> = OnceLock::new();

pub fn set_engine(engine: dnr::Engine) {
    *SHARED.engine.write().unwrap() = Arc::new(engine);
}

pub fn rule_count() -> usize {
    SHARED.engine.read().unwrap().count
}

pub fn blocked() -> u64 {
    SHARED.blocked.load(Ordering::Relaxed)
}

pub fn set_ui_view(view: WebViewId) {
    let _ = UI_VIEW.set(view);
}

/// The tab now shows `host` (from `notify_url_changed`).
pub fn set_page(view: WebViewId, host: Option<&str>) {
    let mut pages = SHARED.pages.lock().unwrap();
    match host {
        Some(host) => pages.insert(view, host.to_owned()),
        None => pages.remove(&view),
    };
}

pub fn forget(view: WebViewId) {
    SHARED.pages.lock().unwrap().remove(&view);
    SHARED.allow_all.lock().unwrap().remove(&view);
}

/// Applies the rules to one page request. Counts blocks only when `count`.
pub fn decide(view: WebViewId, r: &WebResourceRequest, count: bool) -> dnr::Outcome {
    decide_parts(
        view,
        r.url.as_url(),
        &format!("{:?}", r.destination),
        r.is_for_main_frame,
        r.referrer_url.as_ref().map(|u| u.as_url()),
        r.method.as_str(),
        count,
    )
}

fn decide_parts(
    view: WebViewId,
    url: &url::Url,
    destination: &str,
    main: bool,
    referrer: Option<&url::Url>,
    method: &str,
    count: bool,
) -> dnr::Outcome {
    let engine = SHARED.engine.read().unwrap().clone();
    if engine.count == 0 || !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
        return dnr::Outcome::None;
    }
    let host = url.host_str().unwrap_or("").trim_end_matches('.');
    let kind = dnr::kind(destination, main);
    let referrer = referrer.and_then(|u| u.host_str().map(str::to_owned));
    let initiator = if main {
        referrer
    } else {
        referrer.or_else(|| SHARED.pages.lock().unwrap().get(&view).cloned())
    };
    let method = method.to_ascii_lowercase();
    let req = dnr::Request {
        url: url.as_str(),
        host,
        kind,
        initiator: initiator.as_deref(),
        method: &method,
    };
    let (outcome, allow_all) = if main {
        engine.check(&req, &HashMap::new())
    } else {
        let allow = SHARED.allow_all.lock().unwrap();
        let empty = HashMap::new();
        engine.check(&req, allow.get(&view).unwrap_or(&empty))
    };
    if main {
        let mut a = SHARED.allow_all.lock().unwrap();
        if allow_all.is_empty() {
            a.remove(&view);
        } else {
            a.insert(view, allow_all.into_iter().collect());
        }
    }
    if count && matches!(outcome, dnr::Outcome::Block | dnr::Outcome::ExtensionPath(..)) {
        SHARED.blocked.fetch_add(1, Ordering::Relaxed);
    }
    outcome
}

/// Installs `hook` as Servo's network-thread request hook.
pub fn install() {
    script::set_preconnect_handler(net::connector::preconnect);
    set_intercept_hook(Box::new(|view, r| {
        route(view, r.url.as_url(), |view| decide(view, r, false))
    }));
}

/// Where one request is answered: on the main thread (zro's own pages,
/// extension files, the UI, which answers all of its requests itself) or
/// right here, by the rules.
fn route(
    view: Option<WebViewId>,
    url: &url::Url,
    decide: impl FnOnce(WebViewId) -> dnr::Outcome,
) -> InterceptDecision {
    let Some(ui) = UI_VIEW.get() else {
        return InterceptDecision::Embedder;
    };
    if view == Some(*ui) || url.host_str().is_some_and(|h| h.ends_with(".invalid")) {
        return InterceptDecision::Embedder;
    }
    // Requests without a tab reach Servo's own delegate, which zro does not
    // filter either.
    let Some(view) = view else {
        return InterceptDecision::Pass;
    };
    match decide(view) {
        dnr::Outcome::None => InterceptDecision::Pass,
        dnr::Outcome::Block => {
            SHARED.blocked.fetch_add(1, Ordering::Relaxed);
            InterceptDecision::Block
        }
        dnr::Outcome::Redirect(to) => InterceptDecision::Redirect(to),
        // Served from the extension's files by the main thread, which
        // decides again (and counts it).
        dnr::Outcome::ExtensionPath(..) => InterceptDecision::Embedder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use servo_base::id::{BrowsingContextId, PipelineNamespace, TEST_NAMESPACE};

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }
    fn is(d: InterceptDecision) -> &'static str {
        match d {
            InterceptDecision::Embedder => "embedder",
            InterceptDecision::Pass => "pass",
            InterceptDecision::Block => "block",
            InterceptDecision::Redirect(_) => "redirect",
        }
    }

    #[test]
    fn routes_and_decides_off_the_main_thread() {
        PipelineNamespace::install(TEST_NAMESPACE);
        let ui = WebViewId::mock_for_testing(BrowsingContextId::new());
        let tab = WebViewId::mock_for_testing(BrowsingContextId::new());
        let page = |u: &str, dest: &str, main: bool, referrer: Option<&str>| {
            let r = referrer.map(url);
            let u = url(u);
            is(route(Some(tab), &u, |v| {
                decide_parts(v, &u, dest, main, r.as_ref(), "GET", false)
            }))
        };
        // Until the UI exists nothing is decided here.
        assert_eq!(page("https://a.com/x.js", "Script", false, None), "embedder");
        set_ui_view(ui);
        let ui_req = url("https://cdn.example/icon.png");
        assert_eq!(is(route(Some(ui), &ui_req, |_| unreachable!())), "embedder");
        assert_eq!(is(route(Some(tab), &url("https://zro-new.invalid/"), |_| unreachable!())), "embedder");
        assert_eq!(is(route(Some(tab), &url("https://x.zroext.invalid/p.html"), |_| unreachable!())), "embedder");
        // No rules: everything passes.
        assert_eq!(page("https://tracker.net/t.js", "Script", false, Some("https://site.com/")), "pass");

        set_engine(dnr::Engine::build(vec![
            (
                "a".into(),
                vec![
                    json!({"id":1,"priority":1,"action":{"type":"block"},"condition":{"requestDomains":["tracker.net"]}}),
                    json!({"id":2,"priority":1,"action":{"type":"redirect","redirect":{"extensionPath":"/noop.js"}},"condition":{"urlFilter":"||cdn.ads.com/lib.js","resourceTypes":["script"]}}),
                    json!({"id":3,"priority":1,"action":{"type":"block"},"condition":{"urlFilter":"/pixel.gif","domainType":"thirdParty"}}),
                    json!({"id":4,"priority":9,"action":{"type":"allowAllRequests"},"condition":{"requestDomains":["trusted.org"],"resourceTypes":["main_frame"]}}),
                ],
            ),
        ]));
        let before = blocked();
        assert_eq!(page("https://x.tracker.net/a.js", "Script", false, Some("https://site.com/")), "block");
        assert_eq!(blocked(), before + 1);
        assert_eq!(page("https://cdn.ads.com/lib.js", "Script", false, Some("https://site.com/")), "embedder");
        assert_eq!(blocked(), before + 1, "extension files are counted by the main thread");
        assert_eq!(page("https://ok.com/a.js", "Script", false, Some("https://site.com/")), "pass");
        // Without a referrer the tab's page is the initiator.
        set_page(tab, Some("img.cdn.com"));
        assert_eq!(page("https://img.cdn.com/pixel.gif", "Image", false, None), "pass");
        set_page(tab, Some("site.com"));
        assert_eq!(page("https://img.cdn.com/pixel.gif", "Image", false, None), "block");
        // allowAllRequests on the page's main-frame request covers its subresources.
        assert_eq!(page("https://trusted.org/", "Document", true, None), "pass");
        assert_eq!(page("https://x.tracker.net/a.js", "Script", false, Some("https://trusted.org/")), "pass");
        forget(tab);
        assert_eq!(page("https://x.tracker.net/a.js", "Script", false, Some("https://trusted.org/")), "block");
        // Main thread fallback counts what it blocks.
        let before = blocked();
        let u = url("https://x.tracker.net/b.js");
        let r = url("https://site.com/");
        assert_eq!(decide_parts(tab, &u, "Script", false, Some(&r), "GET", true), dnr::Outcome::Block);
        assert_eq!(blocked(), before + 1);
        assert_eq!(rule_count(), 4);
    }
}
