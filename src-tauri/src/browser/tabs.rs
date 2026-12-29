//! Per-tab webview lifecycle: creation (with popup/download/zoom wiring),
//! switching (park + hide), closing, navigation and back/forward history.

use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewBuilder, WebviewUrl,
};

use super::downloads::handle_download;
use super::layout::{compute_rect, parked_rect, sync_bounds};
use super::perf::PERF_INIT_SCRIPT;
use super::{active_webview, BrowserState, TabInfo};

// WebView2 construction pumps native messages. A spare and a foreground
// creation must not enter that nested loop concurrently.
static CREATE_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Launch an external-protocol URI (roblox-player:, steam:, mailto:, …) via
/// the OS shell, from zro's own process. The shell resolves and starts the
/// handler outside any WebView2/zro process job, so the launched app is NOT
/// killed when zro exits — unlike WebView2's built-in launch.
#[cfg(windows)]
fn shell_open_detached(uri: &str) {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = HSTRING::from(uri);
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// A page's NewWindowRequested callback does not expose the mouse button or
/// modifier that opened the link. The callback is synchronous with the input
/// gesture, though, so the native key state still tells us whether this was a
/// browser-style background-tab gesture.
#[cfg(windows)]
fn background_tab_gesture() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MBUTTON};
    unsafe {
        GetAsyncKeyState(VK_MBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
    }
}

#[cfg(not(windows))]
fn background_tab_gesture() -> bool {
    false
}

/// Per-tab URL trail backing our own back/forward when the renderer's session
/// history is gone (e.g. lazily restored tabs).
#[derive(Clone)]
pub(crate) struct TabHistory {
    urls: Vec<String>,
    current: usize,
    skip_next: bool,
    renderer_backed: bool,
}

impl TabHistory {
    fn new(url: String) -> Self {
        Self {
            urls: vec![url],
            current: 0,
            skip_next: false,
            renderer_backed: true,
        }
    }
    fn push(&mut self, url: String) {
        if self.skip_next {
            self.skip_next = false;
            if self.urls.get(self.current) == Some(&url) {
                return;
            }
        }
        if self
            .urls
            .get(self.current)
            .map(|u| u == &url)
            .unwrap_or(false)
        {
            return;
        }
        self.urls.truncate(self.current + 1);
        self.urls.push(url);
        self.current = self.urls.len() - 1;
    }
    fn back(&mut self) -> Option<String> {
        if self.current == 0 {
            return None;
        }
        self.current -= 1;
        self.skip_next = true;
        Some(self.urls[self.current].clone())
    }
    fn forward(&mut self) -> Option<String> {
        if self.current + 1 >= self.urls.len() {
            return None;
        }
        self.current += 1;
        self.skip_next = true;
        Some(self.urls[self.current].clone())
    }
}

/// Navigate the active tab's webview (used by the AI agent).
pub(crate) fn navigate_wv(app: &AppHandle, url: &str) -> Result<(), String> {
    let parsed = url.parse::<url::Url>().map_err(|e| e.to_string())?;
    let parsed = super::new_tab::navigation_url(app, parsed)?;
    match active_webview(app) {
        Some(wv) => wv.navigate(parsed).map_err(|e: tauri::Error| e.to_string()),
        None => Err("no active tab".into()),
    }
}

// ── Renderer freeze (RAM tier between "live" and "hibernated") ────────────────

/// Freeze a hidden webview's renderer via WebView2 TrySuspend — the same
/// mechanism as Chromium's tab freezing. DOM, scroll, form state and session
/// history all survive; scripts/timers stop and the renderer's memory becomes
/// reclaimable by the OS. Pages playing audio are skipped. Failure is normal
/// (webview still visible, navigation in flight, DevTools open) — the sweep
/// simply retries later.
#[cfg(windows)]
pub(crate) fn suspend_webview(app: &AppHandle, label: &str, wv: &tauri::Webview) {
    suspend_webview_hiding(app, label, wv, false);
}

/// The freeze primitive. `hide_first` = also make the webview invisible, but
/// only AFTER the audio check passes — the whole-app freeze paths (minimize,
/// machine-idle watchdog) used to `wv.hide()` unconditionally BEFORE the
/// audio check ever ran, which blanked the ACTIVE tab mid-video: watching a
/// video is exactly "no mouse, no keyboard", so 3 idle minutes in, the
/// watchdog hid the visible webview and the window turned see-through.
#[cfg(windows)]
pub(crate) fn suspend_webview_hiding(
    app: &AppHandle,
    label: &str,
    wv: &tauri::Webview,
    hide_first: bool,
) {
    suspend_webview_covering(app, label, wv, hide_first, false);
}

/// When each webview last had audio playing (label → instant). The freeze
/// paths check IsDocumentPlayingAudio at the moment they run — but a playlist
/// (YouTube Music) is briefly SILENT between tracks, and a sweep landing in
/// that gap froze the tab mid-album. Any audio-state change stamps this map;
/// a webview audible within the grace window is treated as still playing.
#[cfg(windows)]
static LAST_AUDIBLE: std::sync::LazyLock<
    Mutex<std::collections::HashMap<String, std::time::Instant>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
#[cfg(windows)]
const AUDIBLE_GRACE: std::time::Duration = std::time::Duration::from_secs(90);

#[cfg(windows)]
pub(crate) fn note_audio_activity(label: &str) {
    LAST_AUDIBLE
        .lock()
        .unwrap()
        .insert(label.to_string(), std::time::Instant::now());
}

#[cfg(windows)]
pub(crate) fn recently_audible(label: &str) -> bool {
    LAST_AUDIBLE
        .lock()
        .unwrap()
        .get(label)
        .map(|t| t.elapsed() < AUDIBLE_GRACE)
        .unwrap_or(false)
}

/// `cover_hole` = this is the VISIBLE (active) webview being hidden while the
/// window may still be on screen — mark `page_hidden` and re-solidify the UI
/// region so the transparent window never shows the desktop through the hole.
/// Only set once the audio check passes (a playing page is never hidden).
#[cfg(windows)]
pub(crate) fn suspend_webview_covering(
    app: &AppHandle,
    label: &str,
    wv: &tauri::Webview,
    hide_first: bool,
    cover_hole: bool,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, ICoreWebView2_8,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;

    // Playlist between-tracks gap: audio is off RIGHT NOW but was playing
    // seconds ago — freezing here kills the next track. Skip; retry later.
    if recently_audible(label) {
        return;
    }

    let app = app.clone();
    let label = label.to_string();
    let _ = wv.with_webview(move |pwv| unsafe {
        if app.state::<Mutex<BrowserState>>().lock().unwrap().playing_media.contains(&label) {
            return;
        }
        // The UI may have restored/switched tabs since this work was queued.
        // Never apply a stale background/minimize hide to an active page.
        if !MINIMIZED.load(std::sync::atomic::Ordering::SeqCst)
            && !IDLE_ACTIVE_FROZEN.load(std::sync::atomic::Ordering::SeqCst)
        {
            let state = app.state::<Mutex<BrowserState>>();
            let s = state.lock().unwrap();
            if s.active_tab_id
                .as_ref()
                .map(|id| s.labels.get(id).unwrap_or(id))
                == Some(&label)
            {
                return;
            }
        }
        let controller = pwv.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        if let Ok(wv8) = core.cast::<ICoreWebView2_8>() {
            let mut playing = windows_core::BOOL::default();
            let _ = wv8.IsDocumentPlayingAudio(&mut playing);
            if playing.as_bool() {
                return; // playing media stays visible AND unfrozen
            }
        }
        if hide_first {
            let _ = controller.SetIsVisible(false); // TrySuspend needs invisible
            if cover_hole {
                {
                    let state = app.state::<Mutex<BrowserState>>();
                    state.lock().unwrap().page_hidden = true;
                }
                crate::browser::overlay::update_ui_region(&app);
            }
        }
        // Also ask Chromium to shed caches for this background webview
        if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        let Ok(wv3) = core.cast::<ICoreWebView2_3>() else {
            return;
        };
        let mut already = windows_core::BOOL::default();
        if wv3.IsSuspended(&mut already).is_ok() && already.as_bool() {
            return;
        }
        let resume_core = wv3.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(
            move |err: windows_core::Result<()>, ok: bool| {
                if err.is_ok() && ok {
                    let state = app.state::<Mutex<BrowserState>>();
                    let mut s = state.lock().unwrap();
                    let active = s
                        .active_tab_id
                        .as_ref()
                        .map(|id| s.labels.get(id).unwrap_or(id))
                        == Some(&label);
                    if s.playing_media.contains(&label) || active
                        && !MINIMIZED.load(std::sync::atomic::Ordering::SeqCst)
                        && !IDLE_ACTIVE_FROZEN.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        drop(s);
                        let _ = resume_core.Resume();
                    } else {
                        s.suspended.insert(label.clone());
                    }
                }
                Ok(())
            },
        ));
        let _ = wv3.TrySuspend(&handler);
    });
}

/// Undo a freeze before a webview must work again. Showing a suspended
/// webview auto-resumes it, but navigation / history calls against a frozen
/// renderer can fail — so every activation path calls this first.
#[cfg(windows)]
pub(crate) fn resume_webview(app: &AppHandle, label: &str, wv: &tauri::Webview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    {
        let state = app.state::<Mutex<BrowserState>>();
        let mut s = state.lock().unwrap();
        s.suspended.remove(label);
        // Every activation path resumes first — any pending "active page
        // hidden" cover must lift so the content hole reopens.
        s.page_hidden = false;
    }
    let _ = wv.with_webview(|pwv| unsafe {
        let Ok(core) = pwv.controller().CoreWebView2() else {
            return;
        };
        if let Ok(wv3) = core.cast::<ICoreWebView2_3>() {
            let mut sus = windows_core::BOOL::default();
            if wv3.IsSuspended(&mut sus).is_ok() && sus.as_bool() {
                let _ = wv3.Resume();
            }
        }
        if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        }
    });
}

/// Lighter than a freeze: tell Chromium this webview should shed caches NOW.
/// Used the moment a tab is parked — the freeze sweep only reaches it after
/// a minute of idling, this claws back memory immediately.
/// Audio-exempt: dropping a PLAYING tab's caches (music in a background tab
/// is the normal case) flushes its media buffers → audible stutter on every
/// tab switch.
#[cfg(windows)]
pub(crate) fn shed_memory(wv: &tauri::Webview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_8, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use windows_core::Interface;
    let _ = wv.with_webview(|pwv| unsafe {
        if let Ok(core) = pwv.controller().CoreWebView2() {
            if let Ok(wv8) = core.cast::<ICoreWebView2_8>() {
                let mut playing = windows_core::BOOL::default();
                let _ = wv8.IsDocumentPlayingAudio(&mut playing);
                if playing.as_bool() {
                    return;
                }
            }
            if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
                let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn suspend_webview(_app: &AppHandle, _label: &str, _wv: &tauri::Webview) {}
#[cfg(not(windows))]
pub(crate) fn suspend_webview_hiding(
    _app: &AppHandle,
    _label: &str,
    _wv: &tauri::Webview,
    _hide: bool,
) {
}
#[cfg(not(windows))]
pub(crate) fn resume_webview(_app: &AppHandle, _label: &str, _wv: &tauri::Webview) {}
#[cfg(not(windows))]
pub(crate) fn shed_memory(_wv: &tauri::Webview) {}

// ── Whole-app freeze on minimize ─────────────────────────────────────────────
// Minimized = the user is elsewhere. Freeze EVERY page renderer (active tab
// included, audio-playing pages excluded by suspend_webview) so a minimized
// zro costs close to nothing. Restore thaws the active tab.

static MINIMIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn on_minimized(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    if MINIMIZED.swap(true, Ordering::SeqCst) {
        return; // already handled
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Grace period: a quick minimize/restore shouldn't churn renderers
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        if !MINIMIZED.load(Ordering::SeqCst) {
            return;
        }
        for (label, wv) in app.webviews() {
            if label == "main" || label.starts_with("ext") {
                continue;
            }
            // Hide happens INSIDE, after the audio check — media keeps playing
            suspend_webview_hiding(&app, &label, &wv, true);
        }
    });
}

pub(crate) fn on_restored(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    if !MINIMIZED.swap(false, Ordering::SeqCst) {
        return; // plain resize, not a restore
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        thaw_active_tab(&app);
    });
}

/// Focus = the user is definitively here. Clears ANY stuck freeze state
/// (minimize flag that never saw its restore event, idle-watchdog freeze
/// waiting on its next poll tick) and brings the active tab back instantly.
/// This is the self-heal for "came back and the window was see-through".
pub(crate) fn on_user_active(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    // Only REAL input counts. Hiding the focused page webview (idle freeze)
    // re-activates the main window — a synthetic Focused(true) with no user
    // behind it. Thawing on that re-showed the page, the watchdog re-froze it
    // 3 seconds later, and the window flashed in a loop until the user came
    // back. A genuine return always has fresh input (the click/keystroke that
    // focused the window), so gate on input recency instead of the event.
    #[cfg(windows)]
    if system_idle_ms() > 5_000 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GA_ROOT};
        let Some(main) = app.get_window("main") else {
            return;
        };
        let Ok(hwnd) = main.hwnd() else {
            return;
        };
        if GetAncestor(GetForegroundWindow(), GA_ROOT) != hwnd {
            return;
        }
    }
    let was_min = MINIMIZED.swap(false, Ordering::SeqCst);
    #[cfg(windows)]
    let was_idle = IDLE_FROZEN.swap(false, Ordering::SeqCst)
        | IDLE_ACTIVE_FROZEN.swap(false, Ordering::SeqCst);
    #[cfg(not(windows))]
    let was_idle = false;
    // Only thaw after a freeze. Ordinary focus changes need a stacking
    // repair, without another show/bounds cycle.
    if was_min || was_idle {
        thaw_active_tab(app);
    } else {
        // Raising chrome repairs stacking without showing/resizing the page
        // again, which can itself trigger another native focus notification.
        // No re-stacking on every child-focus bounce. Actual tab/layout/
        // overlay changes already repair their own regions.
    }
}

pub(crate) fn queue_activation(app: &AppHandle) {
    static PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        on_user_active(&app);
        super::extensions::dismiss_popup_on_outside_click(&app);
        PENDING.store(false, Ordering::SeqCst);
    });
}

/// Resume + show the active tab's renderer and put it back at its layout rect.
/// Shared by minimize-restore and the idle watchdog — both freeze the active
/// tab and need to bring exactly it back when the user returns.
pub(crate) fn thaw_active_tab(app: &AppHandle) {
    let state = app.state::<Mutex<BrowserState>>();
    let (id, layout) = {
        let mut s = state.lock().unwrap();
        if s.active_tab_id.as_ref().is_some_and(|id| !s.labels.contains_key(id)) {
            return;
        }
        s.page_hidden = false; // re-open the content hole
        (s.active_tab_id.clone(), s.layout)
    };
    let Some(id) = id else { return };
    let Some(wv) = crate::browser::tab_webview(app, &id) else {
        return;
    };
    resume_webview(app, &crate::browser::tab_label(app, &id), &wv);
    if let Some(main) = app.get_window("main") {
        if let Ok(rect) = compute_rect(&main, layout) {
            let _ = wv.set_bounds(rect);
        }
    }
    let _ = wv.show();
    super::overlay::update_ui_region(app);
}

// ── Idle watchdog: machine left unattended → freeze EVERY renderer ────────────
// The all-night fan problem. Minimize freezes the app, but a page left open and
// focused (or just behind another window) keeps its renderer running rAF /
// video / timers forever. This watches the OS-wide last-input time and, once
// the whole machine has been idle past the threshold, freezes every page —
// the active tab included (audio-playing pages are still skipped inside
// suspend_webview). The first keypress/mouse move thaws the active tab.

#[cfg(windows)]
static IDLE_FROZEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The ACTIVE tab froze too (long-idle stage). Separate flag so the visible
/// page only ever blanks after a genuinely long absence, never mid-reading.
#[cfg(windows)]
static IDLE_ACTIVE_FROZEN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Idle threshold in ms; frontend Performance setting can retune it. 0 = off.
#[cfg(windows)]
static IDLE_FREEZE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(180_000);
/// The visible tab is what the user is (maybe) READING — sitting still for a
/// few minutes is normal use, and freezing it blanks the page until the next
/// watchdog tick ("pages keep freezing and unresponsive"). It only freezes
/// after a long absence; background pages still freeze at the user's setting,
/// which is where the overnight-fans CPU actually lived.
#[cfg(windows)]
const ACTIVE_FREEZE_FLOOR_MS: u64 = 900_000; // 15 min

/// True while the machine-idle freeze is engaged — the cookie snapshotter and
/// any other periodic work skips its beat, since nothing is changing.
pub(crate) fn is_idle_frozen() -> bool {
    #[cfg(windows)]
    {
        IDLE_FROZEN.load(std::sync::atomic::Ordering::SeqCst)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
pub fn set_idle_freeze_min(minutes: u64) {
    #[cfg(windows)]
    {
        let ms = minutes.saturating_mul(60_000);
        IDLE_FREEZE_MS.store(ms, std::sync::atomic::Ordering::SeqCst);
    }
    #[cfg(not(windows))]
    let _ = minutes;
}

#[cfg(windows)]
pub(crate) fn system_idle_ms() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            GetTickCount().wrapping_sub(lii.dwTime) as u64
        } else {
            0
        }
    }
}

/// Freeze background page renderers (stage 1 — the active tab stays live).
/// Audio pages are skipped inside suspend_webview. Runs on the main thread —
/// WebView2 calls require it.
#[cfg(windows)]
fn freeze_background_pages(app: &AppHandle) {
    let active_label = {
        let state = app.state::<Mutex<BrowserState>>();
        let id = state.lock().unwrap().active_tab_id.clone();
        id.map(|id| crate::browser::tab_label(app, &id))
    };
    for (label, wv) in app.webviews() {
        if label == "main" || label.starts_with("ext") {
            continue;
        }
        if active_label.as_deref() == Some(label.as_str()) {
            continue;
        }
        // Audio check runs BEFORE any hide — a page playing a video/music
        // stays visible and live (this is what used to blank videos mid-watch)
        suspend_webview_hiding(app, &label, &wv, true);
    }
}

/// Stage 2 (long absence): freeze the ACTIVE tab too. Same audio exemption —
/// an unattended video keeps playing.
#[cfg(windows)]
fn freeze_active_page(app: &AppHandle) {
    let state = app.state::<Mutex<BrowserState>>();
    let Some(id) = state.lock().unwrap().active_tab_id.clone() else {
        return;
    };
    let Some(wv) = crate::browser::tab_webview(app, &id) else {
        return;
    };
    let label = crate::browser::tab_label(app, &id);
    // cover_hole: the window may still be on screen — solidify the region so
    // the hidden page never reads as a transparent window
    suspend_webview_covering(app, &label, &wv, true, true);
}

/// Is zro the window the user is actually in front of? Raw Win32 (thread-safe,
/// unlike tao's window methods) — GetForegroundWindow catches "behind another
/// app" and IsIconic catches "minimized", the two cases where zro's tabs should
/// cost nothing. When a page webview (child HWND) holds focus the foreground is
/// still the main top-level window, so this stays correct.
#[cfg(windows)]
fn zro_in_front(app: &AppHandle) -> Option<(bool, bool)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
    let hwnd = app.get_window("main").and_then(|w| w.hwnd().ok())?;
    unsafe {
        let minimized = IsIconic(hwnd).as_bool();
        let in_front = GetForegroundWindow() == hwnd;
        Some((in_front, minimized))
    }
}

#[tauri::command]
pub async fn browser_window_active(app: AppHandle) -> bool {
    #[cfg(windows)]
    {
        zro_in_front(&app).is_some_and(|(front, minimized)| front && !minimized)
    }
    #[cfg(not(windows))]
    {
        app.get_window("main")
            .is_some_and(|w| w.is_focused().unwrap_or(false))
    }
}

#[cfg(windows)]
pub(crate) fn idle_watch(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let any_frozen =
                IDLE_FROZEN.load(Ordering::SeqCst) || IDLE_ACTIVE_FROZEN.load(Ordering::SeqCst);
            // Poll fast while frozen (first input thaws in ~3s); a lean 6s
            // otherwise — checking foreground + last-input is nearly free.
            let nap = if any_frozen { 3 } else { 6 };
            tokio::time::sleep(std::time::Duration::from_secs(nap)).await;

            let bg_frozen = IDLE_FROZEN.load(Ordering::SeqCst);
            let act_frozen = IDLE_ACTIVE_FROZEN.load(Ordering::SeqCst);
            let (in_front, minimized) = zro_in_front(&app).unwrap_or((true, false));

            // Ordinary Alt+Tab is not a renderer lifecycle event. Freezing all
            // background webviews on every focus loss piles TrySuspend/hide
            // work onto the UI thread when the user cycles quickly, and an
            // out-of-order completion can hide the newly active tab. Actual
            // minimization has its own 3-second freeze path; machine-idle work
            // remains below.
            if !in_front {
                let _ = minimized; // on_minimized owns this case
                continue;
            }

            // ── zro is in front → the user is here.
            let threshold = IDLE_FREEZE_MS.load(Ordering::SeqCst);
            let idle = if threshold == 0 { 0 } else { system_idle_ms() };

            // Thaw if we were frozen (from blur or idle) and the user is active.
            if threshold == 0 || idle < threshold {
                if bg_frozen || act_frozen {
                    IDLE_FROZEN.store(false, Ordering::SeqCst);
                    IDLE_ACTIVE_FROZEN.store(false, Ordering::SeqCst);
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || thaw_active_tab(&a));
                }
                continue;
            }

            // Whole machine idle past the threshold (user away, zro still front)
            if !bg_frozen {
                IDLE_FROZEN.store(true, Ordering::SeqCst);
                let a = app.clone();
                let _ = app.run_on_main_thread(move || freeze_background_pages(&a));
            }
            if idle >= threshold.max(ACTIVE_FREEZE_FLOOR_MS) && !act_frozen {
                IDLE_ACTIVE_FROZEN.store(true, Ordering::SeqCst);
                let a = app.clone();
                let _ = app.run_on_main_thread(move || freeze_active_page(&a));
            }
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn idle_watch(_app: &AppHandle) {}

/// Confirm actual suspension to the scheduler, rather than reporting success
/// merely because TrySuspend was queued. Audio/visibility refusals are normal.
#[tauri::command]
pub async fn suspend_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
) -> Result<(), String> {
    let label = {
        let s = state.lock().unwrap();
        if s.active_tab_id.as_deref() == Some(&id) {
            return Err("won't freeze the active tab".into());
        }
        s.labels.get(&id).cloned().unwrap_or_else(|| id.clone())
    };
    let wv = app.get_webview(&label).ok_or("no webview")?;
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_3, ICoreWebView2_8};
        use windows_core::Interface;
        if recently_audible(&label) {
            return Err("recent audio playback".into());
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        wv.with_webview(move |pwv| unsafe {
            let setup = (|| -> Result<_, String> {
                let s = app.state::<Mutex<BrowserState>>();
                let s = s.lock().unwrap();
                if s.active_tab_id.as_deref() == Some(&id) || s.playing_media.contains(&label) {
                    return Err("tab is active or playing media".into());
                }
                drop(s);
                let core = pwv.controller().CoreWebView2().map_err(|e| e.to_string())?;
                if let Ok(audio) = core.cast::<ICoreWebView2_8>() {
                    let mut playing = windows_core::BOOL::default();
                    audio
                        .IsDocumentPlayingAudio(&mut playing)
                        .map_err(|e| e.to_string())?;
                    if playing.as_bool() {
                        return Err("audio playback".into());
                    }
                }
                core.cast::<ICoreWebView2_3>().map_err(|e| e.to_string())
            })();
            let core = match setup {
                Ok(core) => core,
                Err(err) => {
                    let _ = tx.send(Err(err));
                    return;
                }
            };
            let mut already = windows_core::BOOL::default();
            if core.IsSuspended(&mut already).is_ok() && already.as_bool() {
                let _ = tx.send(Ok(()));
                return;
            }
            let mut tx = Some(tx);
            let resume_core = core.clone();
            let handler =
                webview2_com::TrySuspendCompletedHandler::create(Box::new(move |err, ok| {
                    let result = if err.is_ok() && ok {
                        let state = app.state::<Mutex<BrowserState>>();
                        let mut s = state.lock().unwrap();
                        if s.active_tab_id.as_deref() == Some(&id) || s.playing_media.contains(&label) {
                            drop(s);
                            // Activation won while the completion was pending.
                            let _ = resume_core.Resume();
                            Err("tab became active".into())
                        } else if s.labels.get(&id) != Some(&label) {
                            Err("tab closed or replaced".into())
                        } else {
                            s.suspended.insert(label.clone());
                            drop(s);
                            use webview2_com::Microsoft::Web::WebView2::Win32::{
                                ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
                            };
                            if let Ok(target) = resume_core.cast::<ICoreWebView2_19>() {
                                let _ = target.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                            }
                            Ok(())
                        }
                    } else {
                        Err("renderer declined suspension".into())
                    };
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(result);
                    }
                    Ok(())
                }));
            let _ = core.TrySuspend(&handler);
        })
        .map_err(|e| e.to_string())?;
        return tokio::time::timeout(std::time::Duration::from_secs(2), rx)
            .await
            .map_err(|_| "suspension timed out".to_string())?
            .map_err(|_| "suspension unavailable".to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = wv;
        Err("suspension unavailable".into())
    }
}

// ── WebView2 configuration (autofill, shortcut interception) ─────────────────

/// Windows-only per-webview setup: enable password autosave + autofill,
/// track SPA navigations (SourceChanged — YouTube & co. never fire page_load
/// when moving between videos), live titles, element fullscreen, and
/// intercept browser shortcuts while the PAGE has focus.
///
/// `id` is the webview LABEL — every emit resolves it to the owning tab id at
/// event time (warm spares change owners after creation; unadopted spares
/// resolve to None and stay silent).
#[cfg(windows)]
fn configure_webview(app: &AppHandle, wv: &tauri::Webview, id: &str) {
    use webview2_com::take_pwstr;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile6, ICoreWebView2_13, ICoreWebView2_18, ICoreWebView2_8,
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    };
    use webview2_com::{
        AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
        DocumentTitleChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
        IsMutedChangedEventHandler, SourceChangedEventHandler,
    };
    use windows_core::{Interface, BOOL, PWSTR};

    let app = app.clone();
    let id = id.to_string();
    let _ = wv.with_webview(move |pwv| unsafe {
        let controller = pwv.controller();
        if let Ok(core) = controller.CoreWebView2() {
            super::search::configure_native(&core);
            let app_links = app.clone();
            let message_label = id.clone();
            let handler = webview2_com::WebMessageReceivedEventHandler::create(Box::new(move |sender, args| {
                if let Some(args) = args {
                    let mut message = PWSTR::null();
                    if args.TryGetWebMessageAsString(&mut message).is_ok() {
                        let text = take_pwstr(message);
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                            if value["type"] == "zro-extension-review" {
                                if let Some(id) = super::tab_of_label(&app_links, &message_label) {
                                    let _ = app_links.emit("extension-review", id);
                                }
                                return Ok(());
                            } else if value["type"] == "zro-media" {
                                let Some(playing) = value["playing"].as_bool() else { return Ok(()) };
                                let id = {
                                    let state = app_links.state::<Mutex<BrowserState>>();
                                    let mut s = state.lock().unwrap();
                                    let Some(id) = s.label_owner.get(&message_label).cloned() else { return Ok(()) };
                                    let changed = if playing { s.playing_media.insert(message_label.clone()) }
                                        else { s.playing_media.remove(&message_label) };
                                    if !changed { return Ok(()) }
                                    id
                                };
                                let _ = app_links.emit("page-media", serde_json::json!({ "id": id, "playing": playing }));
                                return Ok(());
                            } else if value["type"] == "zro-find" {
                                if let Some(core) = sender { super::search::native_message(&core, &value); }
                                return Ok(());
                            } else if value["type"] == "zro-image-context" {
                                let src = value["src"].as_str().unwrap_or("");
                                if src.len() <= 16000000 && ["https:","http:","data:","blob:"].iter().any(|s|src.starts_with(s)) {
                                    app_links.state::<Mutex<BrowserState>>().lock().unwrap().page_menu_ctx = super::PageMenuCtx {
                                        src:src.into(),link:value["link"].as_str().unwrap_or("").into(),page_url:value["page_url"].as_str().unwrap_or("").into(),is_image:value["media_kind"]=="image",media_kind:value["media_kind"].as_str().unwrap_or("image").into(),..Default::default()
                                    };
                                    let a = app_links.clone();
                                    tauri::async_runtime::spawn(async move { let a2=a.clone();let _=a.run_on_main_thread(move||super::menus::show_page_menu_now(&a2)); });
                                }
                                return Ok(());
                            } else if crate::browser::new_tab::handle_message(&app_links, &message_label, &value) {
                                return Ok(());
                            } else if value["type"] == "zro-background-link" {
                                if let Some(url) = value["url"].as_str().and_then(|u| url::Url::parse(u).ok()) {
                                    if matches!(url.scheme(), "http" | "https") {
                                        let _ = app_links.emit("open-url", serde_json::json!({ "url": url.as_str(), "background": true }));
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(())
            }));
            let mut message_token = 0;
            let _ = core.add_WebMessageReceived(&handler, &mut message_token);
            // Keep the runtime's real UA and native UserAgentData together.
            // Fabricated fullVersionList values and per-resource hint rewrites
            // made documents and API requests report different browser builds.
            // The isolated CRX download override below is not applied to sites.
            // Custom right-click menu: suppress WebView2's built-in context menu,
            // capture what was clicked (link / image / selection), and pop our
            // own native menu — the same OS-popup style as the sidebar menus.
            {
                use webview2_com::ContextMenuRequestedEventHandler;
                use webview2_com::Microsoft::Web::WebView2::Win32::{
                    ICoreWebView2_11, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
                    COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE,
                };
                if let Ok(wv11) = core.cast::<ICoreWebView2_11>() {
                    let app_cm = app.clone();
                    let mut tok_cm = std::mem::zeroed();
                    let handler = ContextMenuRequestedEventHandler::create(Box::new(
                        move |_sender, args| {
                            let Some(args) = args else { return Ok(()) };
                            let mut ctx = crate::browser::PageMenuCtx::default();
                            let Ok(target) = args.ContextMenuTarget() else { return Ok(()) };
                            let mut b = BOOL::default();
                            if target.IsEditable(&mut b).is_ok() { ctx.is_editable = b.as_bool(); }
                            // Editable fields keep WebView2's own menu — it has
                            // cut/copy/paste/undo we don't reimplement here.
                            // Everything else → our custom menu; block the built-in.
                            let _ = args.SetHandled(true);
                            let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
                            let _ = target.Kind(&mut kind);
                            ctx.is_image = kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE;
                            if target.HasLinkUri(&mut b).is_ok() && b.as_bool() {
                                let mut p = PWSTR::null();
                                if target.LinkUri(&mut p).is_ok() { ctx.link = take_pwstr(p); }
                            }
                            if target.HasSourceUri(&mut b).is_ok() && b.as_bool() {
                                let mut p = PWSTR::null();
                                if target.SourceUri(&mut p).is_ok() { ctx.src = take_pwstr(p); }
                            }
                            // Linked images and images in rich editors may be
                            // reported as links/editable targets rather than IMAGE.
                            let source_path = ctx.src.split('?').next().unwrap_or("").to_ascii_lowercase();
                            ctx.is_image |= ctx.src.starts_with("data:image/") ||
                                [".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif", ".svg"].iter().any(|ext| source_path.ends_with(ext));
                            if ctx.is_editable && !ctx.is_image { let _ = args.SetHandled(false); return Ok(()); }
                            let mut ps = PWSTR::null();
                            if target.SelectionText(&mut ps).is_ok() { ctx.selection = take_pwstr(ps); }
                            let mut pu = PWSTR::null();
                            if target.PageUri(&mut pu).is_ok() { ctx.page_url = take_pwstr(pu); }
                            {
                                let state = app_cm.state::<Mutex<BrowserState>>();
                                state.lock().unwrap().page_menu_ctx = ctx;
                            }
                            // Pop the menu on the next main-loop turn — never
                            // inside this callback (popup_menu runs a modal loop).
                            let a = app_cm.clone();
                            tauri::async_runtime::spawn(async move {
                                let a2 = a.clone();
                                let _ = a.run_on_main_thread(move || crate::browser::menus::show_page_menu_now(&a2));
                            });
                            Ok(())
                        },
                    ));
                    let _ = wv11.add_ContextMenuRequested(&handler, &mut tok_cm);
                }
            }

            // Download progress: Tauri's DownloadEvent only reports start/finish,
            // so real %/speed needs WebView2 directly. On DownloadStarting we grab
            // the DownloadOperation and subscribe to BytesReceivedChanged; that
            // callback's `sender` IS the operation, so we read bytes + uri off it
            // and emit a "progress" event the panel matches to its row by url.
            {
                use webview2_com::{
                    BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
                    StateChangedEventHandler,
                };
                use webview2_com::Microsoft::Web::WebView2::Win32::{
                    ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
                    COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
                    COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
                };
                if let Ok(wv4) = core.cast::<ICoreWebView2_4>() {
                    let app_dl = app.clone();
                    let mut tok_dl = std::mem::zeroed();
                    let handler = DownloadStartingEventHandler::create(Box::new(
                        move |_sender, args| {
                            let Some(args) = args else { return Ok(()) };
                            let mut cancelled = BOOL::default();
                            if args.Cancel(&mut cancelled).is_ok() && cancelled.as_bool() { return Ok(()); }
                            let Ok(op) = args.DownloadOperation() else { return Ok(()) };
                            let last_progress = std::cell::Cell::new(None::<std::time::Instant>);
                            let app_p = app_dl.clone();
                            let mut tok_b = std::mem::zeroed();
                            let prog = BytesReceivedChangedEventHandler::create(Box::new(
                                move |sender, _| {
                                    let Some(op) = sender else { return Ok(()) };
                                    if last_progress.get().is_some_and(|t| t.elapsed().as_millis() < 100) {
                                        return Ok(());
                                    }
                                    last_progress.set(Some(std::time::Instant::now()));
                                    let mut received: i64 = 0;
                                    let _ = op.BytesReceived(&mut received);
                                    let mut total: i64 = 0;
                                    let _ = op.TotalBytesToReceive(&mut total);
                                    let mut pu = PWSTR::null();
                                    let uri = if op.Uri(&mut pu).is_ok() { take_pwstr(pu) } else { String::new() };
                                    // Path, not just URL: a redirected download
                                    // reports a different final URL, and the old
                                    // url-or-newest-active matching sprayed one
                                    // download's bytes onto another row.
                                    let mut pp = PWSTR::null();
                                    let path = if op.ResultFilePath(&mut pp).is_ok() { take_pwstr(pp) } else { String::new() };
                                    let _ = app_p.emit(
                                        "download-event",
                                        serde_json::json!({
                                            "kind": "progress",
                                            "uri": uri,
                                            "path": path,
                                            "received": received,
                                            "total": total,
                                        }),
                                    );
                                    Ok(())
                                },
                            ));
                            let _ = op.add_BytesReceivedChanged(&prog, &mut tok_b);
                            // The op holds the only ref while it downloads; keep the
                            // handler alive for that lifetime (a few bytes per file).
                            // COM event registration retains the handler.

                            // Completion, from the horse's mouth. Tauri's
                            // DownloadEvent::Finished only carries a URL, and the
                            // matcher fell back to "newest active row" when it
                            // didn't match — so with two downloads running, one
                            // finishing settled the WRONG row and left the other
                            // stuck on "downloading" and un-clearable. The
                            // operation knows its own ResultFilePath, which is
                            // unique per download, so it settles exactly its row.
                            let app_s = app_dl.clone();
                            let mut tok_s = std::mem::zeroed();
                            let state_h = StateChangedEventHandler::create(Box::new(
                                move |sender, _| {
                                    let Some(op) = sender else { return Ok(()) };
                                    let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
                                    if op.State(&mut st).is_err() {
                                        return Ok(());
                                    }
                                    if st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                                        return Ok(()); // paused/resumed — still live
                                    }
                                    let mut pp = PWSTR::null();
                                    let path = if op.ResultFilePath(&mut pp).is_ok() {
                                        take_pwstr(pp)
                                    } else {
                                        String::new()
                                    };
                                    if path.is_empty() {
                                        return Ok(());
                                    }
                                    let ok = st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                                    let reason = if ok {
                                        None
                                    } else {
                                        let mut r = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                                        let _ = op.InterruptReason(&mut r);
                                        Some(format!("interrupted ({})", r.0))
                                    };
                                    if let Some(id) =
                                        crate::browser::downloads::id_for_path(&app_s, &path)
                                    {
                                        crate::browser::downloads::forget_op(id);
                                    }
                                    crate::browser::downloads::finish_by_path(
                                        &app_s, &path, ok, reason,
                                    );
                                    Ok(())
                                },
                            ));
                            let _ = op.add_StateChanged(&state_h, &mut tok_s);

                            // Hand the live operation to the control commands
                            // (cancel/pause/resume). Resolved by destination
                            // path — by now wry's Requested hook has already
                            // rewritten it to our unique Downloads-folder path.
                            let mut pp = PWSTR::null();
                            if op.ResultFilePath(&mut pp).is_ok() {
                                let path = take_pwstr(pp);
                                if let Some(id) =
                                    crate::browser::downloads::id_for_path(&app_dl, &path)
                                {
                                    crate::browser::downloads::remember_op(id, op.clone());
                                }
                            }
                            crate::browser::downloads::settle_operation(&app_dl, &op);
                            Ok(())
                        },
                    ));
                    let _ = wv4.add_DownloadStarting(&handler, &mut tok_dl);
                }
            }

            // Top-frame URL cache — the Shields request handler needs the page
            // origin (first-party check) on EVERY request. Calling Source() (a
            // COM round trip) per request was pure overhead on request-heavy
            // sites; instead SourceChanged writes the current URL here once per
            // navigation and the request handler just reads it.
            let top_url = std::sync::Arc::new(std::sync::Mutex::new(std::sync::Arc::<str>::from("")));

            // One request handler does two jobs. A single "*" filter routes
            // every request through it (many small filters would each fire the
            // same handler anyway), and the handler URL-gates each job:
            //   1. Chrome Web Store CRX endpoints — rewrite the UA (Google
            //      rejects non-Chrome UAs, breaking extension installs). Never
            //      global: global UA games break Google sign-in.
            //   2. Everything else — run it through Shields (adblock-rust) and
            //      drop known ads/trackers before they hit the network. The top
            //      document is never blocked (ctx_to_type returns None for it).
            {
                use webview2_com::WebResourceRequestedEventHandler;
                use webview2_com::Microsoft::Web::WebView2::Win32::{
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
                    ICoreWebView2_2,
                };
                use windows_core::{HSTRING, Interface, PWSTR};

                // EVERY filtered request DEFERS in the network stack until this
                // handler runs on the host's UI thread — the SAME thread that
                // pumps the chrome UI and every other tab. A burst of them at
                // page-load time starves input, so the whole app freezes while
                // a page loads. Two defenses: (a) register only the contexts
                // that actually carry trackers — script / xhr / fetch /
                // websocket / ping — and let the high-volume IMAGE and MEDIA
                // streams (hundreds per page on image/video sites, ~zero
                // tracker value vs the script that summons them) go straight
                // through; (b) the handler itself is now allocation-light and
                // early-outs when blocking is idle. Documents (main frame) are
                // never intercepted — they're not in this list.
                for ctx in [
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
                ] {
                    let _ = core.AddWebResourceRequestedFilter(&HSTRING::from("*"), ctx);
                }
                // CRX downloads aren't in the contexts above — keep the UA
                // rewrite alive with narrow URL filters (any context).
                for url in [
                    "https://clients2.google.com/service/update2/crx*",
                    "https://update.googleapis.com/service/update2/crx*",
                ] {
                    let _ = core.AddWebResourceRequestedFilter(
                        &HSTRING::from(url),
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    );
                }
                let mut tok_wr = std::mem::zeroed();
                let top_url_wr = top_url.clone();
                let wr_handler = WebResourceRequestedEventHandler::create(Box::new(
                    move |sender, args| {
                        let _timing = super::resources::span("request-callback");
                        let Some(args) = args else { return Ok(()) };
                        let Ok(req) = args.Request() else { return Ok(()) };
                        let mut uri = PWSTR::null();
                        let url = if req.Uri(&mut uri).is_ok() { take_pwstr(uri) } else { return Ok(()) };

                        // (1) Chrome Web Store CRX — UA rewrite, then done
                        if url.starts_with("https://clients2.google.com/service/update2/crx")
                            || url.starts_with("https://update.googleapis.com/service/update2/crx")
                        {
                            if let Ok(headers) = req.Headers() {
                                let _ = headers.SetHeader(
                                    &HSTRING::from("User-Agent"),
                                    &HSTRING::from(crate::browser::downloads::CHROME_UA),
                                );
                                let _ = headers.SetHeader(
                                    &HSTRING::from("sec-ch-ua"),
                                    &HSTRING::from(r#""Chromium";v="126", "Google Chrome";v="126", "Not/A)Brand";v="8""#),
                                );
                            }
                            return Ok(());
                        }

                        // Shields — nothing to do when blocking is off/loading.
                        // Native client hints are left intact for every site.
                        if !crate::browser::shields::ads_active() {
                            return Ok(());
                        }
                        // Never block the main frame
                        let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                        let _ = args.ResourceContext(&mut ctx);
                        let Some(rtype) = crate::browser::shields::ctx_to_type(ctx.0) else { return Ok(()) };
                        // First-party origin from the cache (no COM Source() per
                        // request); fall back to Source() only until the first
                        // SourceChanged fills the cache.
                        let source = {
                            let cached = top_url_wr.lock().unwrap().clone();
                            if !cached.is_empty() {
                                cached
                            } else if let Some(core) = &sender {
                                let mut s = PWSTR::null();
                                if core.Source(&mut s).is_ok() { take_pwstr(s).into() } else { cached }
                            } else {
                                cached
                            }
                        };
                        if crate::browser::shields::should_block(&url, &source, rtype) {
                            if let Some(core) = &sender {
                                if let Ok(env) = core.cast::<ICoreWebView2_2>().and_then(|c| c.Environment()) {
                                    if let Ok(resp) = env.CreateWebResourceResponse(
                                        None,
                                        403,
                                        &HSTRING::from("Blocked by zro Shields"),
                                        &HSTRING::from(""),
                                    ) {
                                        let _ = args.SetResponse(&resp);
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                ));
                let _ = core.add_WebResourceRequested(&wr_handler, &mut tok_wr);
            }

            // Shields pillars 3+4: HTTPS upgrade + tracking-param stripping.
            // At navigation start, rewrite the target (http→https, drop utm_*/
            // fbclid/… ) and, if it changed, cancel + re-navigate to the clean
            // URL. The rewritten URL is already https and param-free, so its own
            // NavigationStarting won't rewrite again — no loop.
            {
                use webview2_com::NavigationStartingEventHandler;
                use windows_core::PWSTR;
                use std::sync::atomic::Ordering;

                let mut tok_ns = std::mem::zeroed();
                let navigation_app = app.clone();
                let navigation_label = id.clone();
                let generation = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                let ns_handler = NavigationStartingEventHandler::create(Box::new(
                    move |_sender, args| {
                        let Some(args) = args else { return Ok(()) };
                        let serial = generation.fetch_add(1, Ordering::SeqCst)+1;
                        let mut uri = PWSTR::null();
                        if args.Uri(&mut uri).is_err() {
                            return Ok(());
                        }
                        let url = take_pwstr(uri);
                        // The bundled page is served by Tauri's local protocol,
                        // not an internet host. Never rewrite that protocol.
                        if super::new_tab::is_document_url(&url) {
                            return Ok(());
                        }
                        if let Some(clean) = crate::browser::shields::rewrite_navigation(&url) {
                            let _ = args.SetCancel(true);
                            // Navigate only after the canceled callback unwinds.
                            // Re-entering COM here can strand the renderer.
                            let a = navigation_app.clone();
                            let l = navigation_label.clone();
                            let generation = generation.clone();
                            tauri::async_runtime::spawn(async move {
                                if generation.load(Ordering::SeqCst) != serial { return; }
                                if let Some(wv) = a.get_webview(&l) {
                                    if let Ok(target) = clean.parse() { let _ = wv.navigate(target); }
                                }
                            });
                        }
                        Ok(())
                    },
                ));
                let _ = core.add_NavigationStarting(&ns_handler, &mut tok_ns);
            }

            // Failure events must stop spinners; render-process crashes can
            // recover without restarting the browser's chrome process.
            {
                let a = app.clone(); let l = id.clone(); let mut token = 0;
                let completed = webview2_com::NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut ok = BOOL::default(); let _ = args.IsSuccess(&mut ok);
                        let mut status = webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS::default();
                        let _ = args.WebErrorStatus(&mut status);
                        if !ok.as_bool() && status != webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                            if let Some(id) = super::tab_of_label(&a,&l) {
                                a.state::<Mutex<BrowserState>>().lock().unwrap().nav_started.remove(&id);
                                let _ = a.emit("page-load-failed",serde_json::json!({"id":id,"status":status.0}));
                            }
                        }
                    }
                    Ok(())
                }));
                let _ = core.add_NavigationCompleted(&completed,&mut token);
                let a = app.clone(); let l = id.clone(); let mut token = 0;
                let last = std::sync::Arc::new(Mutex::new(None::<std::time::Instant>));
                let failed = webview2_com::ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    let _ = args.ProcessFailedKind(&mut kind);
                    let Some(id) = super::tab_of_label(&a,&l) else { return Ok(()) };
                    eprintln!("[renderer] process failure kind={}",kind.0);
                    let _ = a.emit("page-load-failed",serde_json::json!({"id":id,"renderer":true}));
                    if kind == webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                        let mut previous = last.lock().unwrap();
                        if previous.is_some_and(|t| t.elapsed().as_secs()<30) { return Ok(()); }
                        *previous=Some(std::time::Instant::now());
                        let a=a.clone();let l=l.clone();
                        tauri::async_runtime::spawn(async move { if let Some(wv)=a.get_webview(&l) { let _=wv.reload(); } });
                    }
                    Ok(())
                }));
                let _ = core.add_ProcessFailed(&failed,&mut token);
            }

            // Password autosave + general autofill (stored by WebView2 in the
            // user data folder, encrypted at rest by the OS via DPAPI)
            if let Ok(wv13) = core.cast::<ICoreWebView2_13>() {
                if let Ok(profile) = wv13.Profile() {
                    if let Ok(p6) = profile.cast::<ICoreWebView2Profile6>() {
                        let _ = p6.SetIsPasswordAutosaveEnabled(true);
                        let _ = p6.SetIsGeneralAutofillEnabled(true);
                    }
                }
            }

            // SPA navigations: pushState/replaceState/fragment moves change the
            // source WITHOUT a page load — this is the only reliable URL signal
            let app_src = app.clone();
            let id_src = id.clone();
            let top_url_src = top_url.clone();
            let mut tok = std::mem::zeroed();
            let src_handler = SourceChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(core) = sender {
                    let mut uri = PWSTR::null();
                    if core.Source(&mut uri).is_ok() {
                        let source_url = take_pwstr(uri);
                        if !source_url.is_empty() {
                            let url = if super::new_tab::is_document_url(&source_url) {
                                super::new_tab::URL.to_string()
                            } else {
                                source_url
                            };
                            // Refresh the Shields first-party cache (always, even
                            // for an unadopted spare) before the tab-scoped emit.
                            *top_url_src.lock().unwrap() = std::sync::Arc::from(url.as_str());
                            if let Some(tab_id) = crate::browser::tab_of_label(&app_src, &id_src) {
                                if url == "about:blank" && app_src.state::<Mutex<BrowserState>>()
                                    .lock().unwrap().tabs.get(&tab_id)
                                    .is_some_and(|tab| tab.url == super::new_tab::URL) {
                                    return Ok(());
                                }
                                if url == super::new_tab::URL {
                                    // App asset URLs are an implementation
                                    // detail; keep the stable logical URL in
                                    // tab state and frontend events.
                                    {
                                        let state = app_src.state::<Mutex<BrowserState>>();
                                        let mut s = state.lock().unwrap();
                                        if let Some(tab) = s.tabs.get_mut(&tab_id) { tab.url = url.clone(); }
                                    }
                                    super::new_tab::ensure_ready(&app_src, &tab_id);
                                }
                                // Own the logical trail natively, including SPA
                                // transitions. UI metadata requests can lag or fail.
                                if url != "about:blank" {
                                    let state=app_src.state::<Mutex<BrowserState>>();
                                    let mut s=state.lock().unwrap();
                                    if let Some(tab)=s.tabs.get_mut(&tab_id){tab.url=url.clone();}
                                    if let Some(h)=s.histories.get_mut(&tab_id){h.push(url.clone());}
                                }
                                let _ = app_src.emit("page-navigated", serde_json::json!({ "id": tab_id, "url": url }));
                            }
                        }
                    }
                }
                Ok(())
            }));
            let _ = core.add_SourceChanged(&src_handler, &mut tok);

            // Live document titles (SPAs update titles without loads too)
            let app_title = app.clone();
            let id_title = id.clone();
            let mut tok2 = std::mem::zeroed();
            let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
                let Some(tab_id) = crate::browser::tab_of_label(&app_title, &id_title) else { return Ok(()) };
                if let Some(core) = sender {
                    let mut t = PWSTR::null();
                    if core.DocumentTitle(&mut t).is_ok() {
                        let title = take_pwstr(t);
                        if !title.is_empty() {
                            let _ = app_title.emit("page-title", serde_json::json!({ "id": tab_id, "title": title }));
                        }
                    }
                }
                Ok(())
            }));
            let _ = core.add_DocumentTitleChanged(&title_handler, &mut tok2);

            // Audio state (tab mute button): IsDocumentPlayingAudioChanged +
            // IsMutedChanged both funnel into one "page-audio" event
            if let Ok(wv8) = core.cast::<ICoreWebView2_8>() {
                fn emit_audio(app: &AppHandle, label: &str, sender: &Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2>) {
                    use windows_core::Interface;
                    let Some(id) = crate::browser::tab_of_label(app, label) else { return };
                    let Some(core) = sender else { return };
                    let Ok(wv8) = core.cast::<ICoreWebView2_8>() else { return };
                    let (mut playing, mut muted) = (BOOL::default(), BOOL::default());
                    unsafe {
                        let _ = wv8.IsDocumentPlayingAudio(&mut playing);
                        let _ = wv8.IsMuted(&mut muted);
                    }
                    let _ = app.emit("page-audio", serde_json::json!({
                        "id": id, "audible": playing.as_bool(), "muted": muted.as_bool(),
                    }));
                }
                // Pause Shields interception while this page audibly plays:
                // streaming media chunks arrive over xhr/fetch, and every
                // filtered request DEFERS through the host UI thread — when
                // that thread is starved (a game pegging the CPU), the
                // deferred chunks arrive late and the audio underruns. The
                // two narrow CRX filters stay; blocking resumes on stop.
                let filters_paused =
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

                let app_a = app.clone();
                let id_a = id.clone();
                let paused_a = filters_paused.clone();
                let mut tok_a = std::mem::zeroed();
                let audio_handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                    move |sender, _| {
                        if let Some(core) = &sender {
                            let mut playing = BOOL::default();
                            let known = core
                                .cast::<ICoreWebView2_8>()
                                .and_then(|w| w.IsDocumentPlayingAudio(&mut playing))
                                .is_ok();
                            if known {
                                use webview2_com::Microsoft::Web::WebView2::Win32::{
                                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
                                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
                                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
                                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
                                };
                                use windows_core::HSTRING;
                                let pause = playing.as_bool();
                                let was = paused_a.swap(pause, std::sync::atomic::Ordering::SeqCst);
                                if pause != was {
                                    for ctx in [
                                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
                                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
                                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
                                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
                                    ] {
                                        if pause {
                                            let _ = core.RemoveWebResourceRequestedFilter(
                                                &HSTRING::from("*"),
                                                ctx,
                                            );
                                        } else {
                                            let _ = core.AddWebResourceRequestedFilter(
                                                &HSTRING::from("*"),
                                                ctx,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        // Any audio START/STOP means media was active this
                        // instant — stamp the grace window so the freeze
                        // sweeps don't kill a playlist in a between-track gap.
                        note_audio_activity(&id_a);
                        emit_audio(&app_a, &id_a, &sender);
                        Ok(())
                    },
                ));
                let _ = wv8.add_IsDocumentPlayingAudioChanged(&audio_handler, &mut tok_a);

                let app_m = app.clone();
                let id_m = id.clone();
                let mut tok_m = std::mem::zeroed();
                let muted_handler = IsMutedChangedEventHandler::create(Box::new(
                    move |sender, _| { emit_audio(&app_m, &id_m, &sender); Ok(()) },
                ));
                let _ = wv8.add_IsMutedChanged(&muted_handler, &mut tok_m);
            }

            // Element fullscreen (video players): page takes the whole window
            let app_fs = app.clone();
            let label_fs = id.clone();
            let mut tok3 = std::mem::zeroed();
            let fs_handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
                let is_active = {
                    let state = app_fs.state::<Mutex<BrowserState>>();
                    let s = state.lock().unwrap();
                    s.active_tab_id.as_ref().map(|id| s.labels.get(id).unwrap_or(id)) == Some(&label_fs)
                };
                if !is_active { return Ok(()); }
                if let Some(core) = sender {
                    let mut fs = BOOL::default();
                    if core.ContainsFullScreenElement(&mut fs).is_ok() {
                        let app = app_fs.clone();
                        let fullscreen = fs.as_bool();
                        tauri::async_runtime::spawn(async move {
                            crate::browser::overlay::set_fullscreen(&app, fullscreen);
                        });
                    }
                }
                Ok(())
            }));
            let _ = core.add_ContainsFullScreenElementChanged(&fs_handler, &mut tok3);

            // External app protocols (roblox-player:, steam:, ms-*, tel:, …).
            // WebView2's DEFAULT launch spawns the target from the WebView2
            // browser process, which lives in WebView2's process job — so when
            // zro exits, the OS tears the job down and kills the game with it.
            // Cancel the default and relaunch the URI from OUR process via the
            // shell instead: the shell parents it outside any zro/WebView2 job,
            // so it survives zro closing.
            if let Ok(wv18) = core.cast::<ICoreWebView2_18>() {
                use webview2_com::LaunchingExternalUriSchemeEventHandler;
                let mut tok_ext = std::mem::zeroed();
                let ext_handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(
                    move |_sender, args| {
                        let Some(args) = args else { return Ok(()) };
                        let mut uri = PWSTR::null();
                        if args.Uri(&mut uri).is_err() { return Ok(()) }
                        let url = take_pwstr(uri);
                        // Take over the launch ourselves (detached from the job).
                        let _ = args.SetCancel(true);
                        if !url.is_empty() {
                            shell_open_detached(&url);
                        }
                        Ok(())
                    },
                ));
                let _ = wv18.add_LaunchingExternalUriScheme(&ext_handler, &mut tok_ext);
            }
        }

        // Browser shortcuts while page focused
        let mut token = std::mem::zeroed();
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_ctl, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            let _ = args.KeyEventKind(&mut kind);
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                return Ok(());
            }
            let mut vk: u32 = 0;
            let _ = args.VirtualKey(&mut vk);

            let ctrl = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) as u16 & 0x8000 != 0;
            let shift = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) as u16 & 0x8000 != 0;

            // F5 works without Ctrl
            if !ctrl && vk == 0x74 {
                let _ = args.SetHandled(true);
                let _ = app.emit("shortcut", serde_json::json!({ "combo": "reload" }));
                return Ok(());
            }
            if !ctrl { return Ok(()); }

            let combo = match (vk, shift) {
                (0x7B, true) => Some("disable-custom-css"), // Ctrl+Shift+F12: recovery
                (0x54, false) => Some("new-tab"),        // Ctrl+T
                (0x54, true)  => Some("reopen-tab"),     // Ctrl+Shift+T
                (0x4E, false) => Some("new-tab"),        // Ctrl+N
                (0x57, false) => Some("close-tab"),      // Ctrl+W
                (0x48, false) => Some("history"),        // Ctrl+H
                (0x4A, false) => Some("downloads"),      // Ctrl+J
                (0x4C, false) => Some("focus-url"),      // Ctrl+L
                (0x45, false) => Some("focus-url"),      // Ctrl+E
                (0x46, false) => Some("find"),           // Ctrl+F (suppress native find bar)
                (0x52, false) => Some("reload"),         // Ctrl+R
                (0x52, true)  => Some("hard-reload"),    // Ctrl+Shift+R
                (0x09, false) => Some("next-tab"),       // Ctrl+Tab
                (0x09, true)  => Some("prev-tab"),       // Ctrl+Shift+Tab
                (0x22, false) => Some("next-tab"),       // Ctrl+PgDn
                (0x21, false) => Some("prev-tab"),       // Ctrl+PgUp
                (0x28, false) => Some("next-tab"),       // Ctrl+Down
                (0x26, false) => Some("prev-tab"),       // Ctrl+Up
                (0xBC, false) => Some("settings"),       // Ctrl+,
                (0x31..=0x39, false) => Some(match vk {  // Ctrl+1..9
                    0x31 => "tab-1", 0x32 => "tab-2", 0x33 => "tab-3",
                    0x34 => "tab-4", 0x35 => "tab-5", 0x36 => "tab-6",
                    0x37 => "tab-7", 0x38 => "tab-8", _ => "tab-9",
                }),
                _ => None,
            };
            if let Some(c) = combo {
                let _ = args.SetHandled(true);
                let _ = app.emit("shortcut", serde_json::json!({ "combo": c }));
            }
            Ok(())
        }));
        let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
    });
}

#[cfg(not(windows))]
fn configure_webview(_app: &AppHandle, _wv: &tauri::Webview, _id: &str) {}

// ── Commands ──────────────────────────────────────────────────────────────────

/// Named profiles = separate WebView2 user data folders (cookies, logins,
/// storage, extensions all isolated). "default"/None = the main profile dir,
/// untouched so existing state survives. Names are sanitized to a-z0-9- so a
/// profile id can never traverse out of the profiles dir.
pub(super) fn profile_dir(app: &AppHandle, profile: &str) -> Option<std::path::PathBuf> {
    let clean: String = profile
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if clean.is_empty() || clean == "default" {
        return None;
    }
    let dir = app.path().app_data_dir().ok()?.join("profiles").join(clean);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Sign-in flows that must open as a REAL popup window even without explicit
/// size — the opener page waits for a postMessage from it.
fn is_auth_url(url: &str) -> bool {
    let Ok(u) = url.parse::<url::Url>() else {
        return false;
    };
    let host = u.host_str().unwrap_or("");
    let path = u.path();
    // Google's GSI opens several accounts.google.com pages — all popups
    if host == "accounts.google.com" {
        return true;
    }
    let auth_host = matches!(
        host,
        "appleid.apple.com"
            | "login.microsoftonline.com"
            | "login.live.com"
            | "id.twitch.tv"
            | "discord.com"
            | "www.facebook.com"
            | "github.com"
    );
    (auth_host
        && (path.contains("oauth")
            || path.contains("signin")
            || path.contains("authorize")
            || path.contains("dialog")))
        || path.contains("/oauth")
}

/// Build a page webview with the full wiring (popups, downloads, load events,
/// shortcut interception). `label` is the webview label — for a cold-created
/// tab it equals the tab id; for a warm spare it's `spare-N` and every event
/// resolves its owner through the label map at fire time.
fn spawn_webview(
    app: &AppHandle,
    label: String,
    parsed: url::Url,
    data_dir: Option<std::path::PathBuf>,
    pos: LogicalPosition<f64>,
    size: LogicalSize<f64>,
) -> Result<tauri::Webview, String> {
    let _timing = super::resources::span("webview-create");
    let main = app.get_window("main").ok_or("no main window")?;
    let label_pl = label.clone();
    let app_popup = app.clone();
    let app_dl = app.clone();
    let initial_url = if parsed.as_str() == super::new_tab::URL {
        WebviewUrl::App(super::new_tab::ASSET.into())
    } else {
        WebviewUrl::External(parsed)
    };
    let mut builder = WebviewBuilder::new(&label, initial_url)
        // Dark render surface: no white flash between navigations, and the
        // repaint lag during live window resize blends into the dark UI
        .background_color(tauri::webview::Color(12, 12, 12, 255))
        // Never grab keyboard focus at construction — the spare rebuild and
        // background pre-wakes run while the user may be TYPING in the URL
        // bar (its blur closes the smartbar). Foreground activations call
        // set_focus explicitly.
        .focused(false)
        // HTML5 drag and drop. wry's file-drop handler registers its OWN
        // IDropTarget on the webview HWND and turns AllowExternalDrop off;
        // Chromium runs page drags through the OS drag loop, so every
        // dragstart got routed to a target that only understands CF_HDROP and
        // refused the drop. Result: Trello cards, kanban boards and any other
        // native-DnD UI would pick up but never move, and drag-to-upload zones
        // never fired. We don't consume Tauri's drag-drop events anywhere, so
        // handing drag back to WebView2 costs nothing and fixes both.
        .disable_drag_drop_handler()
        // Ctrl+scroll / Ctrl+± / Ctrl+0 page zoom (wry disables it by default)
        .zoom_hotkeys_enabled(true)
        // Chrome-extension support (ICoreWebView2Profile7). MUST match the
        // main window's browserExtensionsEnabled in tauri.conf.json — WebView2
        // rejects webviews whose environment options differ within one user
        // data folder.
        .browser_extensions_enabled(true)
        // window.open / target=_blank. wry DENIES all of these when no
        // handler is set. Two flavors:
        //  - sized window.open() or a sign-in host → REAL popup window
        //    (WebView2 default impl). OAuth needs window.opener +
        //    postMessage back to the page — opening it as a tab breaks
        //    Google sign-in (gsi/transform dead page, duplicate tabs).
        //  - plain target=_blank links → new tab.
        .on_new_window(move |url, features| {
            let u = url.to_string();
            // window.open() to an external app protocol (roblox-player://,
            // steam://, ms-…): launch it detached and open NO window. The old
            // "sized → Allow" path made WebView2 spawn a launcher popup that
            // immediately self-closed — and that close was taking the main
            // window down with it.
            let lower = u.to_ascii_lowercase();
            let is_web = lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("chrome-extension://")
                || lower.starts_with("about:")
                || lower.starts_with("blob:")
                || lower.starts_with("data:")
                || lower.starts_with("javascript:");
            if !is_web && !u.is_empty() {
                shell_open_detached(&u);
                return tauri::webview::NewWindowResponse::Deny;
            }
            if features.size().is_some() || is_auth_url(&u) {
                return tauri::webview::NewWindowResponse::Allow;
            }
            let background = background_tab_gesture();
            let _ = app_popup.emit(
                "open-url",
                serde_json::json!({ "url": u, "background": background }),
            );
            tauri::webview::NewWindowResponse::Deny
        })
        .on_download(move |_wv, event| handle_download(&app_dl, event))
        .initialization_script(PERF_INIT_SCRIPT)
        .initialization_script(include_str!("youtube_navigation.js"))
        .initialization_script(include_str!("store_buttons.js"))
        .initialization_script(include_str!("roblox_catalog.js"))
        .initialization_script(include_str!("media_activity.js"))
        .on_page_load(move |wv, payload| {
            use tauri::webview::PageLoadEvent;
            let eurl = payload.url().to_string();
            let app = wv.app_handle();
            // Unadopted spares stay silent — their warmup load must not
            // reach the frontend, history or nav timing
            let Some(tab_id) = crate::browser::tab_of_label(app, &label_pl) else {
                return;
            };
            if eurl == "about:blank"
                && app
                    .state::<Mutex<BrowserState>>()
                    .lock()
                    .unwrap()
                    .tabs
                    .get(&tab_id)
                    .is_some_and(|tab| tab.url == super::new_tab::URL)
            {
                return;
            }
            if super::new_tab::is_document_url(&eurl) {
                // Normal load completion is not proof the local UI mounted.
                // Keep snapshot restore/loading completion behind its ready check.
                super::new_tab::ensure_ready(app, &tab_id);
                return;
            }
            match payload.event() {
                PageLoadEvent::Finished => {
                    let snapshot = {
                        let state = app.state::<Mutex<BrowserState>>();
                        let mut s = state.lock().unwrap();
                        s.sleep_snapshots.remove(&tab_id)
                    };
                    if let Some(snapshot) = snapshot {
                        if snapshot["url"].as_str() == Some(eurl.as_str()) {
                            let script =
                                format!("{}({});", include_str!("sleep_restore.js"), snapshot);
                            let _ = wv.eval(script);
                        }
                    }
                    let ms = {
                        let state = app.state::<Mutex<BrowserState>>();
                        let mut s = state.lock().unwrap();
                        s.nav_started
                            .remove(&tab_id)
                            .map(|t| t.elapsed().as_millis())
                    };
                    if app.state::<Mutex<BrowserState>>().lock().unwrap().active_tab_id.as_ref() == Some(&tab_id) {
                        crate::browser::overlay::update_ui_region(app);
                    }
                    let _ = wv.emit(
                        "page-loaded",
                        serde_json::json!({ "id": tab_id, "url": eurl, "loadMs": ms }),
                    );
                }
                PageLoadEvent::Started => {
                    let started = std::time::Instant::now();
                    let is_active = {
                        let state = app.state::<Mutex<BrowserState>>();
                        let mut s = state.lock().unwrap();
                        s.sleep_protected.remove(&tab_id);
                        s.playing_media.remove(wv.label());
                        s.nav_started.insert(tab_id.clone(), started);
                        s.active_tab_id.as_deref() == Some(tab_id.as_str())
                    };
                    // A fresh page paint can flash ABOVE the chrome before the
                    // UI thread services the region — the sidebar/URL bar
                    // appear "covered until it loads". Re-assert chrome-on-top
                    // repeatedly through the load (Chromium re-creates its
                    // composition windows mid-load, which re-stacks them above
                    // the UI), not just once at the start.
                    if is_active {
                        let app2 = app.clone();
                        let loading_id = tab_id.clone();
                        tauri::async_runtime::spawn(async move {
                            crate::browser::overlay::update_ui_region(&app2);
                            for ms in [250u64, 700, 1500, 3000] {
                                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                                let active = {
                                    let state = app2.state::<Mutex<BrowserState>>();
                                    let s = state.lock().unwrap();
                                    s.active_tab_id.as_ref() == Some(&loading_id)
                                        && s.nav_started.get(&loading_id) == Some(&started)
                                };
                                if !active {
                                    break;
                                }
                                sync_bounds(&app2);
                            }
                        });
                    }
                    let _ = wv.emit("page-loading", serde_json::json!({ "id": tab_id }));
                }
            }
        });

    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir);
    }

    // Anti-fingerprinting: inject the farble script at document-create (before
    // page JS). Baked at build time from the current setting — toggling it
    // applies to newly loaded tabs.
    if crate::browser::shields::anti_fp_on() {
        builder = builder.initialization_script(crate::browser::shields::FARBLE_JS);
    }

    // Search is injected on Ctrl+F/AI use. Arcade is mounted by ensure_ready
    // only on the local new-tab document, not parsed in every website/frame.

    let wv = main
        .add_child(builder, pos, size)
        .map_err(|e: tauri::Error| {
            eprintln!("[tab] add_child failed for {label}: {e}");
            e.to_string()
        })?;

    configure_webview(app, &wv, &label);
    Ok(wv)
}

/// Shared tail of a foreground tab activation: park the previous tab's
/// webview, place this one at the content rect, register state, then enforce
/// bounds shortly after (WebView2 sometimes ignores the initial position).
fn finish_foreground(
    app: &AppHandle,
    state: &tauri::State<'_, Mutex<BrowserState>>,
    id: &str,
    url: &str,
    wv: &tauri::Webview,
    prev_active: Option<String>,
    layout: super::layout::Layout,
    main: &tauri::Window,
) {
    // Show the incoming webview BEFORE parking the old one — a hide-first
    // order leaves one uncovered frame where the UI shell (or desktop)
    // shows through as a flicker.
    if let Ok(rect) = compute_rect(main, layout) {
        let _ = wv.set_bounds(rect);
    }
    let _ = wv.show();
    let _ = wv.set_focus();
    if let Some(prev) = prev_active {
        if prev != id {
            if let Some(prev_wv) = crate::browser::tab_webview(app, &prev) {
                let _ = prev_wv.set_bounds(parked_rect(main, layout));
                let _ = prev_wv.hide();
            }
        }
    }
    {
        let mut s = state.lock().unwrap();
        s.histories
            .entry(id.to_string())
            .or_insert_with(|| TabHistory::new(url.to_string()));
        s.tabs.insert(
            id.to_string(),
            TabInfo {
                id: id.to_string(),
                url: url.to_string(),
                title: "New Tab".into(),
                favicon: None,
                is_loading: true,
            },
        );
        s.active_tab_id = Some(id.to_string());
        s.page_hidden = false;
    }
    // New children stack above the UI webview — re-assert chrome-on-top
    super::overlay::update_ui_region(app);
    let app2 = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        sync_bounds(&app2);
    });
}

/// Keep one pre-built webview idling offscreen, pre-navigated to the new-tab
/// page — Ctrl+T adopts it instead of paying webview construction + first
/// navigation (the "instant new tab"). Rebuilt after every adoption.
pub(crate) fn release_spare(app: &AppHandle) {
    let label = {
        let state = app.state::<Mutex<BrowserState>>();
        let mut s = state.lock().unwrap();
        s.spare_url = None;
        s.spare.take()
    };
    if let Some(label) = label {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.close();
        }
        app.state::<Mutex<BrowserState>>()
            .lock()
            .unwrap()
            .suspended
            .remove(&label);
    }
}

pub(crate) fn ensure_spare(app: &AppHandle) {
    const SPARE_WARM_URL: &str = super::new_tab::URL;
    static BUILDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    if !super::resources::background_allowed() || BUILDING.swap(true, Ordering::SeqCst) {
        return;
    }
    struct Flight;
    impl Drop for Flight {
        fn drop(&mut self) {
            BUILDING.store(false, Ordering::SeqCst);
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _flight = Flight;
        super::session_cookies::wait_restored().await;
        // Don't compete with a startup restore / the adoption's own first
        // paint — the spare is a background nicety
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        // Wait for an input LULL before building: add_child blocks the main
        // thread for the whole webview construction (seconds under memory
        // pressure), and this rebuild fires right after every new tab /
        // hibernated-tab wake — landing it mid-typing/mid-scroll was the
        // "new tab lags for a couple seconds, even the sidebar freezes"
        // report. Built only once the user pauses, the same block is
        // invisible. No spare yet = clicks fall back to cold create, which
        // is just the pre-spare behavior.
        // …and for a NAVIGATION lull: the rebuild fires right after every
        // Ctrl+T adoption, which is exactly when the new tab starts LOADING.
        // The user goes hands-off to watch the page load → the input check
        // passes → add_child lands its main-thread block mid-load, stalling
        // the deferred request callbacks ("takes a while, then loads fast").
        // Wait until no page has been loading for a bit (stale entries — a
        // load that never fires Finished — stop counting after 30s).
        loop {
            if !super::resources::background_allowed() {
                return;
            }
            #[cfg(windows)]
            let input_lull = system_idle_ms() >= 2_000;
            #[cfg(not(windows))]
            let input_lull = true;
            let nav_quiet = {
                let state = app.state::<Mutex<BrowserState>>();
                let s = state.lock().unwrap();
                s.nav_started.values().all(|t| t.elapsed().as_secs() >= 30)
            };
            if input_lull && nav_quiet {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let Ok(creation) = CREATE_GATE.try_lock() else {
            return;
        };
        let state = app.state::<Mutex<BrowserState>>();
        let label = {
            let mut s = state.lock().unwrap();
            if s.spare.is_some() {
                return;
            }
            s.spare_seq += 1;
            format!("spare-{}", s.spare_seq)
        };
        let Ok(parsed) = SPARE_WARM_URL.parse::<url::Url>() else {
            return;
        };
        let size = {
            let layout = state.lock().unwrap().layout;
            app.get_window("main")
                .and_then(|m| compute_rect(&m, layout).ok())
                .and_then(|r| match r.size {
                    tauri::Size::Logical(s) => Some(s),
                    _ => None,
                })
                .unwrap_or_else(|| LogicalSize::new(1000.0, 700.0))
        };
        match spawn_webview(
            &app,
            label.clone(),
            parsed,
            None,
            LogicalPosition::new(-32000.0, 0.0),
            size,
        ) {
            Ok(wv) => {
                if !super::resources::background_allowed() {
                    let _ = wv.close();
                    return;
                }
                let _ = wv.hide();
                {
                    let mut s = state.lock().unwrap();
                    s.spare = Some(label.clone());
                    s.spare_url = Some(SPARE_WARM_URL.into());
                }
                drop(_flight); // adoption can request a replacement during the settling delay
                drop(creation);
                // Warm != expensive: once the page has settled, freeze the
                // spare's renderer. Adoption thaws it — still instant, but the
                // idle cost drops from a full renderer to a few tens of MB.
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                let still_spare = {
                    let state = app.state::<Mutex<BrowserState>>();
                    let s = state.lock().unwrap();
                    s.spare.as_deref() == Some(label.as_str())
                };
                if still_spare {
                    if let Some(wv) = app.get_webview(&label) {
                        suspend_webview(&app, &label, &wv);
                    }
                }
            }
            Err(e) => eprintln!("[spare] build failed: {e}"),
        }
    });
}

#[tauri::command]
pub async fn create_browser_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
    url: String,
    profile: Option<String>,
    background: Option<bool>,
) -> Result<(), String> {
    let parsed = url.parse::<url::Url>().map_err(|e| e.to_string())?;
    let background = background.unwrap_or(false);

    // Session cookies must be back in the jar before the first navigation —
    // otherwise a restored YouTube/Gmail tab loads without them once, and the
    // site overwrites the restored state (theatre mode reads `wide` on load).
    super::session_cookies::wait_restored().await;

    let _creation = CREATE_GATE.lock().await;

    // Idempotency: webview for this tab already exists → just activate it
    // (or do nothing for a background pre-wake)
    if crate::browser::tab_webview(&app, &id).is_some() {
        if !background {
            switch_browser_tab(app, state, id).await?;
        }
        return Ok(());
    }

    let (layout, prev_active) = {
        let s = state.lock().unwrap();
        (s.layout, s.active_tab_id.clone())
    };

    let main = app.get_window("main").ok_or("no main window")?;
    let rect = compute_rect(&main, layout)?;
    let (pos, size) = match (rect.position, rect.size) {
        (tauri::Position::Logical(p), tauri::Size::Logical(s)) => (p, s),
        _ => (
            LogicalPosition::new(layout.x, layout.y),
            LogicalSize::new(800.0, 600.0),
        ),
    };

    let data_dir = match profile.as_deref() {
        None | Some("default") => None,
        Some(name) if !name.is_empty() && name.len() <= 100
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') =>
            Some(profile_dir(&app, name).ok_or("Profile directory unavailable")?),
        Some(_) => return Err("Invalid browser profile".into()),
    };

    // ── Warm-spare adoption: instant new tab ─────────────────────────────
    // Default profile + foreground only (spares live in the default data
    // directory; background pre-wakes aren't latency-sensitive).
    if data_dir.is_none() && !background && !state.lock().unwrap().sleep_snapshots.contains_key(&id)
    {
        let adopt = {
            let mut s = state.lock().unwrap();
            s.spare.take().map(|l| (l, s.spare_url.take()))
        };
        if let Some((label, spare_url)) = adopt {
            if let Some(wv) = app.get_webview(&label) {
                // The idle spare is kept frozen — thaw before it goes live
                resume_webview(&app, &label, &wv);
                {
                    let mut s = state.lock().unwrap();
                    s.labels.insert(id.clone(), label.clone());
                    s.label_owner.insert(label, id.clone());
                }
                let already_there = spare_url.as_deref() == Some(parsed.as_str());
                if !already_there {
                    // Kill the new-tab-page flash: the spare idles on the warm
                    // URL — wipe it to the dark surface in place, THEN
                    // navigate. The user sees dark → target, never Google.
                    let target = super::new_tab::navigation_url(&app, parsed.clone())?;
                    if let Err(e) = wv.navigate(target) {
                        eprintln!("[spare-adopt] navigate failed for {id}: {e}");
                    }
                    // No timer-based Navigate retry: fast pages and downloads
                    // have already completed by then, causing duplicate work.
                }
                finish_foreground(&app, &state, &id, &url, &wv, prev_active, layout, &main);
                if let Some(h) = state.lock().unwrap().histories.get_mut(&id) {
                    h.renderer_backed = false;
                }
                if already_there {
                    // Spare already sits on this page — no load event will
                    // fire, so close the frontend's loading state ourselves
                    if parsed.as_str() == super::new_tab::URL {
                        super::new_tab::ensure_ready(&app, &id);
                    } else {
                        let _ = app.emit(
                            "page-loaded",
                            serde_json::json!({ "id": id, "url": parsed.as_str() }),
                        );
                    }
                }
                ensure_spare(&app);
                return Ok(());
            }
            // Spare's webview died — fall through to a cold create
        }
    }

    // ── Cold create ──────────────────────────────────────────────────────
    // Background pre-wake (hover on a sleeping tab): build parked + hidden so
    // it never flashes over the active page; switch later just shows it.
    let spawn_pos = if background {
        LogicalPosition::new(-32000.0, 0.0)
    } else {
        pos
    };
    let wv = spawn_webview(&app, id.clone(), parsed, data_dir.clone(), spawn_pos, size)?;

    {
        let mut s = state.lock().unwrap();
        if let Some(dir) = data_dir {
            s.profile_dirs.insert(id.clone(), dir);
        }
        s.labels.insert(id.clone(), id.clone());
        s.label_owner.insert(id.clone(), id.clone());
    }

    if background {
        let _ = wv.hide();
        let mut s = state.lock().unwrap();
        s.histories
            .entry(id.clone())
            .or_insert_with(|| TabHistory::new(url.clone()));
        s.tabs.entry(id.clone()).or_insert_with(|| TabInfo {
            id: id.clone(),
            url: url.clone(),
            title: "New Tab".into(),
            favicon: None,
            is_loading: true,
        });
        drop(s);
        if url == super::new_tab::URL {
            super::new_tab::ensure_ready(&app, &id);
        }
        return Ok(());
    }

    finish_foreground(&app, &state, &id, &url, &wv, prev_active, layout, &main);
    if url == super::new_tab::URL {
        super::new_tab::ensure_ready(&app, &id);
    }
    Ok(())
}

/// Snapshot a supported long-idle background document, then close its WebView.
/// Releases this view's resources, but a shared renderer process may remain.
/// Keeps the tab entry and URL trail; waking uses the lazy-restore path.
#[tauri::command]
pub async fn hibernate_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
) -> Result<(), String> {
    {
        let mut s = state.lock().unwrap();
        if s.sleep_protected.contains(&id) || s.playing_media.contains(s.labels.get(&id).unwrap_or(&id)) {
            return Err("page state requires light sleep".into());
        }
        if s.active_tab_id.as_deref() == Some(&id) || !s.sleep_capturing.insert(id.clone()) {
            return Err("tab is active or already saving state".into());
        }
    }
    // ExecuteScript requires a running renderer. Resume without showing it
    // or changing global active-page visibility.
    if let Some(wv) = crate::browser::tab_webview(&app, &id) {
        #[cfg(windows)]
        let _ = wv.with_webview(|pwv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
            use windows_core::Interface;
            if let Ok(core) = pwv
                .controller()
                .CoreWebView2()
                .and_then(|c| c.cast::<ICoreWebView2_3>())
            {
                let _ = core.Resume();
            }
        });
    }
    let _timing = super::resources::span("sleep-snapshot");
    let capture = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        crate::agent::eval::eval_in(&app, Some(&id), include_str!("sleep_capture.js").into()),
    )
    .await;
    let snapshot = capture
        .ok()
        .and_then(Result::ok)
        .filter(|raw| raw.len() <= 65536)
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .filter(|s| s["url"].is_string() && s["forms"].is_array() && s["scrollers"].is_array());
    let label = {
        let mut s = state.lock().unwrap();
        s.sleep_capturing.remove(&id);
        if s.active_tab_id.as_deref() == Some(&id) || s.playing_media.contains(s.labels.get(&id).unwrap_or(&id)) {
            return Err("won't hibernate an active or playing tab".into());
        }
        if !s.tabs.contains_key(&id) {
            return Err("tab closed".into());
        }
        let Some(snapshot) = snapshot else {
            s.sleep_protected.insert(id.clone());
            drop(s);
            if let Some(wv) = crate::browser::tab_webview(&app, &id) {
                suspend_webview(&app, &crate::browser::tab_label(&app, &id), &wv);
            }
            return Err("page state requires light sleep".into());
        };
        s.sleep_snapshots.insert(id.clone(), snapshot);
        if let Some(h) = s.histories.get_mut(&id) {
            h.renderer_backed = false;
        }
        let label = s.labels.remove(&id).unwrap_or_else(|| id.clone());
        s.label_owner.remove(&label);
        s.suspended.remove(&label);
        s.playing_media.remove(&label);
        s.profile_dirs.remove(&label);
        s.nav_started.remove(&id);
        label
    };
    #[cfg(windows)]
    LAST_AUDIBLE.lock().unwrap().remove(&label);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }
    Ok(())
}

/// Switch = move webviews, NO navigation → no page reload, state preserved.
/// Returns false when this tab has no webview yet (restored from a previous
/// session) — the frontend then lazily creates it.
#[tauri::command]
pub async fn switch_browser_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
) -> Result<bool, String> {
    let _timing = super::resources::span("tab-switch-native");
    let Some(incoming) = crate::browser::tab_webview(&app, &id) else {
        return Ok(false);
    };

    let (prev, layout) = {
        let mut s = state.lock().unwrap();
        let prev = s.active_tab_id.replace(id.clone());
        (prev, s.layout)
    };

    let main = app.get_window("main");
    // Incoming FIRST, outgoing after — the reverse order uncovers the UI
    // shell for a frame (visible flicker on every switch).
    let rect = main.as_ref().and_then(|m| compute_rect(m, layout).ok());
    {
        let wv = &incoming;
        // Frozen renderer (background freeze) → thaw before it's shown
        resume_webview(&app, wv.label(), wv);
        if let Some(main_rect) = rect.as_ref() { let _ = wv.set_bounds(main_rect.clone()); }
        let _ = wv.show();
        let _ = wv.set_focus();
    }
    if let Some(prev) = prev {
        if prev != id {
            if let (Some(rect), Some(wv)) = (rect, crate::browser::tab_webview(&app, &prev)) {
                let _ = wv.set_bounds(tauri::Rect {
                    position: LogicalPosition::new(-32000.0, 0.0).into(),
                    size: rect.size,
                });
                // Hidden = Chromium stops compositing it → GPU/CPU freed for
                // the foreground tab (audio keeps playing, like normal browsers)
                let _ = wv.hide();
                // Retain hot caches for rapid return visits. The idle
                // suspension path lowers memory after the grace period.
            }
        }
    }
    // Re-assert chrome-on-top + hole (rounded corners come from the UI region)
    super::overlay::update_ui_region(&app);
    Ok(true)
}

#[tauri::command]
pub async fn close_browser_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
) -> Result<Option<String>, String> {
    // Destroy this tab's webview entirely — frees its renderer process
    let label = {
        let mut s = state.lock().unwrap();
        let label = s.labels.remove(&id).unwrap_or_else(|| id.clone());
        s.label_owner.remove(&label);
        s.suspended.remove(&label);
        s.playing_media.remove(&label);
        s.profile_dirs.remove(&label);
        s.nav_started.remove(&id);
        label
    };
    #[cfg(windows)]
    LAST_AUDIBLE.lock().unwrap().remove(&label);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }

    let next_id = {
        let mut s = state.lock().unwrap();
        s.tabs.remove(&id);
        s.sleep_snapshots.remove(&id);
        s.sleep_protected.remove(&id);
        s.histories.remove(&id);
        if s.active_tab_id.as_deref() == Some(&id) {
            s.active_tab_id = s.tabs.keys().next().cloned();
        }
        s.active_tab_id.clone()
    };

    // Bring the next tab's webview into view
    if next_id.is_some() {
        sync_bounds(&app);
        if let Some(wv) = active_webview(&app) {
            let _ = wv.set_focus();
        }
    }

    Ok(next_id)
}

#[tauri::command]
pub async fn navigate_tab(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
    url: String,
) -> Result<(), String> {
    let parsed = url.parse::<url::Url>().map_err(|e| e.to_string())?;
    let parsed = super::new_tab::navigation_url(&app, parsed)?;
    {
        let mut s = state.lock().unwrap();
        if let Some(tab) = s.tabs.get_mut(&id) {
            tab.url = url.clone();
            tab.is_loading = true;
        }
    }
    if let Some(wv) = crate::browser::tab_webview(&app, &id) {
        resume_webview(&app, &crate::browser::tab_label(&app, &id), &wv);
        wv.navigate(parsed)
            .map_err(|e: tauri::Error| e.to_string())?;
        if url == super::new_tab::URL {
            super::new_tab::ensure_ready(&app, &id);
        }
        // Navigating the ACTIVE tab must also un-hide it — a whole-app freeze
        // (minimize / idle watchdog) may have hidden the webview, and a
        // navigation that lands on an invisible renderer reads as "search
        // blanks the page".
        let is_active = {
            let s = state.lock().unwrap();
            s.active_tab_id.as_deref() == Some(id.as_str())
        };
        if is_active {
            let _ = wv.show();
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn clone_tab_history(
    state: tauri::State<'_, Mutex<BrowserState>>,
    source_id: String,
    id: String,
) -> Result<(), String> {
    let mut s = state.lock().map_err(|e| e.to_string())?;
    if let Some(mut history) = s.histories.get(&source_id).cloned() {
        history.skip_next = false;
        history.renderer_backed = false;
        s.histories.insert(id, history);
    }
    Ok(())
}

#[tauri::command]
pub async fn push_to_history(
    state: tauri::State<'_, Mutex<BrowserState>>,
    id: String,
    url: String,
) -> Result<(), String> {
    if let Ok(mut s) = state.lock() {
        if let Some(hist) = s.histories.get_mut(&id) {
            hist.push(url);
        }
    }
    Ok(())
}

/// Native renderer-history navigation. Unlike re-navigating to a stored URL
/// (full page load), CoreWebView2 GoBack/GoForward restores from the session
/// history — instant, keeps scroll position and form state.
/// Returns false when the renderer can't go that way (e.g. webview recreated
/// this session) so the caller can fall back to the URL list.
#[cfg(windows)]
async fn native_history_nav(wv: &tauri::Webview, forward: bool) -> Result<bool, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
    wv.with_webview(move |pwv| unsafe {
        let controller = pwv.controller();
        let moved = controller
            .CoreWebView2()
            .ok()
            .and_then(|core| {
                let mut can = windows_core::BOOL::default();
                if forward {
                    core.CanGoForward(&mut can).ok()?;
                    if can.as_bool() {
                        core.GoForward().ok()?;
                        Some(true)
                    } else {
                        Some(false)
                    }
                } else {
                    core.CanGoBack(&mut can).ok()?;
                    if can.as_bool() {
                        core.GoBack().ok()?;
                        Some(true)
                    } else {
                        Some(false)
                    }
                }
            })
            .unwrap_or(false);
        let _ = tx.send(moved);
    })
    .map_err(|e| e.to_string())?;
    // A busy STA is not proof that native history is missing. Never queue
    // a second fallback navigation just because the first one is delayed.
    tokio::time::timeout(std::time::Duration::from_secs(3), rx)
        .await
        .map_err(|_| "History navigation timed out".to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
async fn native_history_nav(_wv: &tauri::Webview, _forward: bool) -> Result<bool, String> {
    Ok(false)
}

async fn history_nav(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
    forward: bool,
) -> Result<(), String> {
    let id = match state.lock().unwrap().active_tab_id.clone() {
        Some(i) => i,
        None => return Ok(()),
    };
    let Some(wv) = crate::browser::tab_webview(&app, &id) else {
        return Ok(());
    };
    resume_webview(&app, &crate::browser::tab_label(&app, &id), &wv);

    // Never navigate into the warm spare's hidden bootstrap history. A fresh
    // link tab with no logical predecessor must leave Back as a no-op.
    let (url, renderer_backed) = {
        let mut s = state.lock().unwrap();
        let Some(h) = s.histories.get_mut(&id) else {
            return Ok(());
        };
        let target = if forward { h.forward() } else { h.back() };
        let Some(target) = target else {
            return Ok(());
        };
        (target, h.renderer_backed)
    };

    // Fast path: renderer session history (instant, preserves state)
    let native = renderer_backed && native_history_nav(&wv, forward).await?;
    if native {
        return Ok(());
    }

    // Fallback: our own URL list (restored tabs whose renderer history is gone)
    {
        let parsed = url.parse::<url::Url>().map_err(|e| e.to_string())?;
        let parsed = super::new_tab::navigation_url(&app, parsed)?;
        wv.navigate(parsed)
            .map_err(|e: tauri::Error| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn go_back(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
) -> Result<(), String> {
    history_nav(app, state, false).await
}

#[tauri::command]
pub async fn go_forward(
    app: AppHandle,
    state: tauri::State<'_, Mutex<BrowserState>>,
) -> Result<(), String> {
    history_nav(app, state, true).await
}

#[tauri::command]
pub async fn reload_tab(app: AppHandle) -> Result<(), String> {
    if let Some(wv) = active_webview(&app) {
        resume_webview(&app, wv.label(), &wv);
        let _ = wv.show();
        wv.reload().map_err(|e: tauri::Error| e.to_string())?;
        sync_bounds(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn get_tab_state(
    state: tauri::State<'_, Mutex<BrowserState>>,
) -> Result<Vec<TabInfo>, String> {
    Ok(state.lock().unwrap().tabs.values().cloned().collect())
}

/// Mute/unmute a tab. SetIsMuted fires IsMutedChanged → the configure_webview
/// handler emits "page-audio", so the frontend state follows automatically.
#[cfg(windows)]
#[tauri::command]
pub async fn set_tab_muted(app: AppHandle, id: String, muted: bool) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows_core::Interface;

    let wv = crate::browser::tab_webview(&app, &id).ok_or("no such tab")?;
    wv.with_webview(move |pwv| unsafe {
        if let Ok(core) = pwv.controller().CoreWebView2() {
            if let Ok(wv8) = core.cast::<ICoreWebView2_8>() {
                let _ = wv8.SetIsMuted(muted);
            }
        }
    })
    .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn set_tab_muted(_app: AppHandle, _id: String, _muted: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::TabHistory;

    #[test]
    fn history_back_forward() {
        let mut h = TabHistory::new("a".into());
        h.push("b".into());
        h.push("c".into());
        assert_eq!(h.back(), Some("b".into()));
        // The back-navigation lands as a SourceChanged push — must be skipped
        h.push("b".into());
        assert_eq!(h.back(), Some("a".into()));
        h.push("a".into());
        assert_eq!(h.back(), None); // at the start
        assert_eq!(h.forward(), Some("b".into()));
        h.push("b".into());
        assert_eq!(h.forward(), Some("c".into()));
        h.push("c".into());
        assert_eq!(h.forward(), None); // at the end
    }

    #[test]
    fn history_dedupes_reloads() {
        let mut h = TabHistory::new("a".into());
        h.push("a".into()); // reload — no new entry
        assert_eq!(h.back(), None);
    }

    #[test]
    fn duplicate_preserves_both_directions_and_branches_independently() {
        let mut source = TabHistory::new("a".into());
        source.push("b".into());
        source.push("c".into());
        source.back();
        source.push("b".into());
        let mut duplicate = source.clone();
        duplicate.skip_next = false;
        duplicate.push("b".into());
        assert_eq!(duplicate.forward(), Some("c".into()));
        duplicate.push("c".into());
        assert_eq!(duplicate.back(), Some("b".into()));
        duplicate.push("b".into());
        assert_eq!(duplicate.back(), Some("a".into()));
        duplicate.push("a".into());
        duplicate.push("d".into());
        assert_eq!(duplicate.forward(), None);
        assert_eq!(source.forward(), Some("c".into()));
    }

    #[test]
    fn history_truncates_forward_on_new_nav() {
        let mut h = TabHistory::new("a".into());
        h.push("b".into());
        assert_eq!(h.back(), Some("a".into()));
        h.push("a".into()); // skip_next consumes this
        h.push("c".into()); // branches: forward list ("b") is discarded
        assert_eq!(h.forward(), None);
        assert_eq!(h.back(), Some("a".into()));
    }
}
