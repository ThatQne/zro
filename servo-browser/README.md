# zro · Servo browser preview

This is a separate Windows desktop executable, not renderer-lab, an article extractor or a Tauri plugin. It embeds Servo 0.9.0 (SpiderMonkey, Stylo, WebRender) and the real zro React frontend in a winit window, with no Chromium/WebView2 fallback. Servo calls its page object a `WebView`; it is unrelated to Microsoft's WebView2. No separate Servo installation is needed.

**Experimental, public demos only.** Do not use personal accounts, passwords, payment details, untrusted links or sensitive data. This is a single-process preview without Chrome's isolation. Site data (cookies, local storage, IndexedDB, HSTS) is kept in its own profile at `%LOCALAPPDATA%\zro-servo\profile`, never the production zro profile, so consent choices, sign-ins and the zro settings you pick (including the search engine) survive restarts. Cookies are written when the window closes normally; on Windows the cookie jar and saved HTTP credentials are encrypted with your Windows account's key (DPAPI), as Chromium keeps its cookie key. `--import-zro` copies production zro's cookies (its sign-ins) into this profile once: close zro first, since it keeps its cookie database locked while running. zro's files are only read. Cookies bound to zro itself (Chromium's `v20` format) and partitioned cookies are skipped and counted, and sites with device-bound sessions (Google) may still ask you to sign in again. Imported sign-ins get no more isolation than anything else in this preview, so the warning above applies to them. Pass `--private` for a throwaway session, or set `ZRO_SERVO_PROFILE` to use another folder. No automatic updates. No production download manager, DRM or video playback: this build does not enable Servo's GStreamer media backend, so YouTube and other video sites show their "can't play" message. Chrome extensions work with the differences listed under Extensions below. Sites that depend on unsupported web APIs may display incorrectly or not work.

### Start

From the repo root, using the Windows MSVC toolchain, CMake, Python, libclang and a Direct3D 11 GPU driver. Pages are drawn through ANGLE, built from source with the rest; the build puts `libEGL.dll` and `libGLESv2.dll` next to `zro-servo.exe`, and they must ship with it. If LLVM is already installed, set LIBCLANG_PATH to its bin directory instead of installing the private build dependency:

```powershell
pnpm install --frozen-lockfile
pnpm build
uv pip install --only-binary :all: --target servo-browser/.deps/clang libclang==18.1.1
$env:LIBCLANG_PATH = (Resolve-Path servo-browser/.deps/clang/clang/native).Path
# If VS 2026 selects headers that require Clang 19+, use matching VS 2022 headers:
$env:BINDGEN_EXTRA_CLANG_ARGS = '-isystem "C:/Program Files/Microsoft Visual Studio/2022/Community/VC/Tools/MSVC/14.40.33807/include"'
# Patched engine crates (engine fixes, ANGLE build), see patches/README.md:
cargo +1.100.1 fetch --locked --manifest-path servo-browser/Cargo.toml
node servo-browser/patches/vendor.mjs
cargo +1.100.1 build --locked --manifest-path servo-browser/Cargo.toml
.\servo-browser\target\debug\zro-servo.exe
```

Run the executable without arguments for the new-tab screen or pass an HTTP(S) URL (flags such as `--private` may come before or after it). Ctrl+L focuses the address bar. Enter navigates or searches. Ctrl+T / Ctrl+W open and close tabs. Ctrl+Up / Ctrl+Down cycle the list. Ctrl+R reloads and Alt+Left / Alt+Right traverse history. Ctrl+wheel changes page zoom. The same page surface is shared between tabs; switching hides the previous tab and shows the next without reloading it. Measured speed and memory against Chrome are under Performance below; use the release build for any comparison.

The Servo shell loads the built `dist/index.html` and assets via a dedicated, local-only resource delegate. Rebuild the frontend before rebuilding Rust when editing UI code. The original new tab and arcade use a separate content origin. The host implements a subset of the frontend's command/event contract; a visible button does not imply its native service is ported. No site receives that bridge. The Servo shell and pages share a process, not a security boundary.

Web platform features. Servo 0.9 ships several APIs behind preferences. The shell turns on the ones common sites feature-detect and depend on: IntersectionObserver (lazy images, infinite lists), FontFace, IndexedDB, constructable stylesheets (`adoptedStyleSheets`, used by web components), composition events (IME), `execCommand`, visual viewport, OffscreenCanvas, the Permissions and StorageManager APIs, WebGL2, and CSS `aspect-ratio`, multi-column layout, container queries, `backdrop-filter`, variable fonts and `-webkit-text-fill-color`. APIs that need browser UI this shell lacks (notifications, clipboard prompts, geolocation) stay off. Layout differences that remain come from the engine itself, not the shell. The most visible one: Servo does not implement CSS `mask-image` yet, so icons drawn as a coloured box cut out by a mask (Wikipedia's toolbar and contents icons, some GitHub buttons) appear as solid squares.

Search verification pages. Google may ask unfamiliar clients to confirm they are not automated. The shell does not try to get around that: it identifies itself with Servo's own user agent. Solve the check once and the profile keeps the cookie, or pick DuckDuckGo or Bing under Settings, which is now remembered between launches.

Run Cargo from the repository root or from `servo-browser` so it picks up `.cargo/config.toml`. Stylo's compile-time worker stack is set to 8192 KiB; a complex Google search results page reproduced a fatal stack overflow on the 512 KiB default. The build does not turn off parallel layout.

### Performance

What the preview changes in the engine and the shell to load pages faster and use less memory. The engine changes are source patches, applied by `patches/vendor.mjs` (see `patches/README.md`):

- **Lazy loading.** Servo 0.9 ignored `loading="lazy"`: it fetched and decoded every image and iframe on the page, and the load event waited for all of them. Backported from upstream (servo/servo#50809, #50842).
- **Video without a media backend.** With no GStreamer, Servo's placeholder player never reported an error, so any page with a `<video>` waited for its load event forever. The element now fails at once as unsupported, as in a browser without that codec.
- **Paced CSS animations.** Each frame of a CSS animation restyled and laid out the whole document. On Wikipedia, one small pulsing dot caused about 400 full layouts while the page loaded. Steady animations now update at a rate matched to what a layout of that page costs (at most a quarter of the time, never below 10 frames a second; cheap pages keep the full rate). Their first and last frames are never skipped.
- **Layout threads.** Style and layout use half the logical cores (3 to 8) instead of Servo's fixed 3; the first layout of a large article is about 20% faster.
- **Disk cache.** A persistent HTTP cache (256 MB, SQLite, oldest entries evicted first; upstream fix #50899 backported) is written when the browser closes. A revisit loads scripts, styles and images from disk; pages marked `max-age=0` (such as Wikipedia's HTML) still go to the network, as in Chrome.
- **Fast disk-cache hits and exit.** Upstream's disk cache re-summed its whole table, reading every cached body, after each hit and each store, under its lock; the cost grew with the cache. On the same 60 MB profile, warm GitHub went from 4.2-4.6 s to 1.1-1.3 s to DOMContentLoaded (load event 4.7-5.2 s to 1.3-1.5 s), warm YouTube's load event from 4.7 to 1.9 s, and closing the browser from up to 12 seconds to about 1 (see patches/README.md).
- **Memory.** Two earlier pages per tab stay alive for Back instead of Servo's 20. A page dropped from that history is now garbage collected once the next page has loaded; before, its whole DOM stayed in memory until the script engine happened to collect, often many pages later (five navigations through a long article: 775 MB private at the end before, 675 to 719 MB now). Hidden tabs are throttled by Servo; extension backgrounds start only when needed and close after 30 s idle.
- **Drawing through Direct3D (ANGLE).** Pages and the browser UI are drawn through ANGLE on Direct3D 11, as Chrome and Firefox do on Windows, instead of the GPU driver's OpenGL. On the AMD driver tested, OpenGL kept about 100 MB of the process heap; peak memory on the long article dropped from about 650 to 570 MB, and scrolling it took about a fifth less CPU at the same frame rate. WebGL 1 and 2 work as before.
- **Smaller texture pages.** WebRender keeps images and glyphs in shared texture pages; they are now 1024 pixels square instead of 2048 (16 MiB each, and there is one renderer for the UI and one for pages). YouTube peaks about 60 MB lower with the same frame times and CPU.
- **Scripts compile off the main thread.** External scripts are compiled on SpiderMonkey's helper threads while the page keeps parsing (Servo's `dom_script_asynch`, off upstream). DOMContentLoaded on YouTube came about 2.5 times sooner (2,240 to 870 ms), vuejs.org 1,450 to 580 ms, react.dev 830 to 490 ms, MDN 790 to 430 ms; script order, `document.currentScript`, `defer` and error events match Chromium in our script-order test.
- **Heap.** The executable keeps the default Windows heap. The Segment Heap lowered private memory by a few percent but made DOM-heavy script 4 to 30% slower; mimalloc used 15 to 50% more memory. Both were measured and dropped.
- **DOM removal.** Removing a node walked its whole subtree looking for `<slot>` elements, which only matter inside shadow trees. The walk now runs only there.
- **innerHTML.** Servo parsed every `innerHTML` (and `outerHTML`, `insertAdjacentHTML`) into a new throwaway Document with a full page parser, then moved each node into the page. It now parses straight into the page's document, as Chrome does. A small `innerHTML` is about 4 to 5 times faster, and one that creates 12,000 nodes went from about 490 ms to 37 ms (Chromium: 4 ms). The same 38 behaviour checks (custom elements, scripts, templates, tables, forms, shadow roots, mutation records) give the same results as in Chromium; `<noscript>` content now parses as in Chromium too.
- **Mutation observers.** Pages that never create a `MutationObserver` skip the observer lookup on every DOM change.
- **cloneNode.** Frameworks stamp UI out of templates with `cloneNode` and `importNode`. Servo walked each cloned node once per level of nesting, allocated a few hundred bytes per cloned element to store nothing, and created a `ValidityState` object for every `<button>`. Worst, a state change (`:link`, `:valid`, `:defined`) on an element outside the document was queued for restyling, which kept that element and its whole tree alive until the next frame. A loop that clones a 22-node card 2,000 times went from a median 159 ms to 128 ms, and 20 clones of an 880-node list from 291 ms to 200 ms (Chromium: 14 and 6 ms; `bench/clone.html`, run at high priority). A 6-second cloning loop ended at about half the memory (614 against 1,146 MB, one run each). Clones behave as in Chromium on 23 checks (custom elements, forms, templates, shadow roots, slots, scripts, styles, link states).
- **Faster DOM building, our own allocator cache.** Cloning, `innerHTML` and `createElement` make several small heap blocks per node, and garbage collection frees them in bulk; the Windows heap spent about 200 ns on each call. The script thread now keeps freed blocks of up to 1 KiB on its own free lists and reuses them (up to 64 MiB while busy, 4 MiB once idle), and cloned attributes copy their values once instead of twice. On the same build with the cache on against off: a `createElement` loop is 1.5x faster (2.03 million elements in 4 seconds against 1.37 million), small `innerHTML` sets 1.4x (686,000 against 486,000 in 6 seconds), cloning a 22-node card 2,000 times 1.26x (102 against 129 ms; 140 ms in the previous build, Chromium 14 ms). Peak memory is unchanged on Wikipedia and in a cloning loop. `ZRO_ALLOC_CACHE_MB=0` turns it off.
- **Custom elements in templates.** The `innerHTML` change above let a template's `innerHTML` run custom element constructors, which Chromium and earlier builds don't. Fixed; 31 custom element and fragment checks now match Chromium, `:dir()` aside (not supported by the engine).
- **Display lists only near the viewport.** Every repaint (an animation frame, an image arriving, a script change) rebuilt the display list for the whole page: on the long Wikipedia article, about two thirds of each layout went into text far off screen. Display lists now cover the visible area and three viewports above and below it (at least 2000 pixels), as Chrome records only near the viewport, and are rebuilt when a scroll comes within a third of that margin. Nested scrollers, transforms, sticky and fixed content are always included. Same build, on against off: the local article fires its load event at 276-307 ms against 544-667 ms (Chrome: about 430 ms) with about a third less CPU and 25-30 MB lower peak memory; on live Wikipedia an idle page's layouts (its pulsing dot) take 9.8 ms instead of 21 ms, 0.66 s of CPU in 7 seconds instead of 1.4 s. Screenshots match full display lists at the top, middle and end of the article, after script scrolling and right after a fast mouse-wheel fling. `ZRO_NO_CULL=1` turns it off.
- **Shader cache.** Every start compiled WebRender's shaders twice (once for the interface, once for pages): ANGLE translates each to HLSL for Direct3D, about 500-850 ms of blocked first frames per renderer. Compiled programs are now shared by both renderers and kept in `%LOCALAPPDATA%\zro-servo\shader-cache` (about 1 MB), as Firefox does; a program the driver rejects after an update is compiled again. The browser interface first paints about 200 ms after launch instead of 740 ms, the new-tab page at 365 ms instead of 1,520 ms. `ZRO_NO_SHADER_CACHE=1` turns it off.
- **Smaller render-task surfaces.** WebRender draws clip masks, blurs and shadows into shared scratch surfaces of 2048 pixels square, allocated whole even for one small mask (16 MB for colour, 4 MB for alpha), and each of the two renderers keeps its own. They are now 1024 pixels; a larger task gets a surface of its own. Render targets on the local Wikipedia article went from 56 to 19 MB, peak memory from about 472 to 432 MB, YouTube from about 605 to 570 MB, with the same scroll frame times; screenshots of borders, shadows, blurs, backdrop filters and animations are pixel-identical.
- **Private sessions.** Servo 0.9 wrote IndexedDB data from private sessions into a `bottles` folder in the working directory, where it stayed after exit. Patched; see `patches/README.md`.

Tried and not kept: smaller picture-cache tiles (512 by 256 pixels saved another 40 MB on the article, peak 392 MB, below Chrome's 394, at the same frame times, but WebRender snaps fractional coordinates differently on each side of a tile edge at 150% scaling, so some 3D-style borders lose a row or a few pixels at tile edges; that happens with the default tiles too, and four times smaller tiles made it six times as common; `ZRO_TILE_SIZE=<w>x<h>` sets the size for testing), a tighter render-target pool (the targets held were in use every frame), cross-crate ThinLTO (no difference beyond noise, three times the build time), Servo's async HTML tokenizer (no gain), 512-pixel texture pages (a little less memory, more CPU on image-heavy pages) and compacting the Windows heap after a collection (about 100 ms with the heap locked, nothing returned). Off-thread script compilation was once measured here on the local article alone, which has few external scripts, and dropped; script-heavy sites show the gain above.

Where the time goes on a cold load. On a local copy of the Wikipedia article (same file for both browsers), Servo reaches DOMContentLoaded sooner than Chrome (about 300 vs 380 ms) and, with the page's scripts removed, also fires the load event sooner (about 450 to 520 vs 530 to 600 ms). With scripts, the load event comes later (about 700 vs 430 to 550 ms): the page's main thread is busy almost without a break until then. Plain JavaScript is not the cause (SpiderMonkey matches V8 on loops and object code). DOM calls are: in Servo they cost 3 to 10 times more than in Chrome (`bench/dom.html`, below). `innerHTML` was about 100 times slower and is now about 10 times (see innerHTML above). Most of what remains is structural: Servo creates a JavaScript object for every node as it creates the node, where Chrome creates one only when script first touches the node, and every node goes through the garbage collector.

Diagnostics: `ZRO_SAMPLE=<file>` records call stacks of the page's script thread for `ZRO_SAMPLE_SECS` seconds (about a thousand a second, no admin rights needed); with a `ZRO_LINK_MAP=1` build, `node bench/symbolize.mjs <file> target/release/deps/zro_servo.map` prints self and total time per function, and `--focus <name>` shows what one function spends its time in. `ZRO_PREFS='{"pref_name": value}'` overrides any Servo preference, `ZRO_SERVO_TIME_PROFILE=<file>` writes Servo's per-category time profile (with `ZRO_SERVO_TIME_TRACE=<file.html>`, also each event on a timeline), `ZRO_LAYOUT_THREADS=<n>` overrides the thread count, `ZRO_SERVO_LOG=<filter>` turns on engine logs (for example `net=debug`). With `--capture`, `ZRO_MEMORY_REPORT=<file>` writes Servo's memory report plus where the process's private memory is (each Windows heap, GPU driver memory, stacks, script engine chunks); the report now includes WebRender's GPU textures for each renderer (render targets, picture tiles, texture atlases); `ZRO_MEMORY_TRACE=1` prints GPU-driver and other private memory every time they change, along with the shell's own events (window size, tab layout, paints). `ZRO_SHARED_SURFACE=<pixels>` sets the render-task surface size. `ZRO_CAPTURE_WHEEL=<pixels>` scrolls the captured page that far with mouse-wheel events before the screenshot.

Measured on a Ryzen 9 5900HS laptop (release build, Chrome 159 headless, ranges over 3 to 5 runs). Same local copy of the Wikipedia article for both browsers, so the network does not decide the result:

| ms | Chrome DCL / load | Servo DCL / load |
|---|---|---|
| Article as served | 375-439 / 425-546 | 300-340 / 700-790 |
| Article without its scripts | 62-99 / 529-599 | 144-180 / 451-525 |

DOM micro-benchmark (`bench/dom.html`, 20,000 nodes; the innerHTML case is one call that creates 12,000 nodes), ms, best of two or three runs taken in the same session:

| | createElement | className | textContent | appendChild (connected) | remove | innerHTML |
|---|---|---|---|---|---|---|
| Chromium | 8.0 | 6.3 | 7.5 | 3.4 | 1.6 | 3.9 |
| zro Servo, previous build | 29.0 | 30.3 | 40.5 | 15.2 | 53.0 | 485.7 |
| zro Servo, this build | 26.1 | 29.2 | 30.9 | 13.4 | 27.2 | 36.8 |

Cold start to load, interleaved, two runs each (medians; DCL / load event in ms, peak private memory, CPU seconds over the run; Chrome headless with a fresh profile, so its CPU and memory cover all its processes). "Previous" is the build before display-list culling and the shader cache:

| | Previous | This build | Chrome |
|---|---|---|---|
| Wikipedia, local copy | 262 / 438, 437 MB, 1.4 s | 220 / 224, 472 MB, 0.7 s | 361 / 431, 394 MB, 1.9 s |
| Wikipedia, live | 324 / 960, 567 MB, 3.4 s | 365 / 526, 549 MB, 2.8 s | 662 / 715, 469 MB, 5.7 s |
| YouTube | 849 / 2318, 613 MB, 2.9 s | 779 / 2499, 605 MB, 2.4 s | 579 / 2221, 570 MB, 2.6 s |
| BBC (no load event in 8 s) | 1915, 612 MB, 7.7 s | 1523, 686 MB, 5.8 s | timed out |
| GitHub repository page | 2097 / 2819, 602 MB, 2.8 s | 1581 / 2154, 647 MB, 1.6 s | 1312 / 1768, 519 MB, 12.7 s |

Peak memory is higher on some sites because the faster start now draws the new-tab page before the benchmark navigates away from it; that page alone holds about 100 MB of GPU memory (its picture tiles and render targets), which is the next thing to cut.

Live sites (`node bench/run.mjs`) depend on the network as much as on the browser: in one evening run Chrome itself was two to three times slower than in a morning run, so compare only runs taken together. Interleaved with the previous build, this build loaded w3schools.com faster (load 4.2 to 5.0 s against 5.6 to 6.0 s on that slow network).

### Extensions

The preview runs the Chrome extensions production zro has installed. It reads them from their folders (never writes there) and keeps its own list, settings and extension storage in the profile, so production zro is not affected. Extensions installed in production later appear at the next start. Settings > Extensions can turn one off or remove it; removing asks first, deletes only the preview's copy of its data, and keeps it out of the preview from then on. `ZRO_SERVO_EXTENSIONS=C:\path\one;C:\path\two` adds unpacked folders for development, and `--no-extensions` starts without any.

What works:

- Content scripts from the manifest and from `chrome.scripting.registerContentScripts`: `matches`, exclusions and globs, `run_at`, `all_frames`, `world`, and CSS. Scripts up to 256 KB are installed with the page; larger ones (RoValra's is 10 MB) are sent only to pages they match, instead of being parsed on every page.
- `chrome.storage` (`local`, `sync`, `session`) with `onChanged`, saved to the profile.
- Messaging between content scripts and the background (`runtime.sendMessage`, `onMessage`, `tabs.sendMessage`), `i18n`, `runtime.getURL`, `getManifest`, `web_accessible_resources`.
- Background service workers, scripts and pages, started on demand the way Chrome treats MV3 service workers: after an install or update (`onInstalled`), at launch only if they listen for `onStartup`, and when a message, alarm or tab event they listen for arrives (tab events only for sites the extension has access to). Each closes after 30 idle seconds, so idle extensions cost no memory.
- `alarms`, `tabs` (query, get, create, update, reload), `windows`, `scripting.executeScript` and `insertCSS`, `action` popups (opened in a tab), options pages, `management.getSelf`, `permissions`.
- `declarativeNetRequest`: static rulesets, dynamic and session rules with `block`, `allow`, `allowAllRequests`, `upgradeScheme` and `redirect`. uBlock Origin Lite's default lists (18,230 rules) load on a background thread and are indexed by domain and by a token from each URL filter, so a request only looks at rules that could match it.

Differences from Chrome, all coming from Servo not having isolated worlds:

- Content scripts run in the page's own JavaScript world with a private `chrome` object. A page can see what they add to the DOM and to shared prototypes, as with Chrome's `world: "MAIN"`. Use extensions you trust, on sites you trust.
- Extension files are exempt from the page's Content Security Policy, as `chrome-extension:` files are in Chrome (see `patches/README.md`). On sites that enforce Trusted Types (YouTube), HTML set by extension code is let through a private policy; the page's own code stays enforced.
- A content script `fetch` that the page's policy refuses is retried from the extension's own origin, still under CORS. `import()` of an extension module gets the extension's `chrome`.
- Not available: blocking `webRequest`, `modifyHeaders` rules, `identity` sign-in, the `cookies` API, long-lived ports (`runtime.connect` disconnects at once), offscreen documents, native messaging, and installing from the Web Store (install in production zro instead).

External apps. A page may open `roblox-player:`, `steam:`, `mailto:` and a few other app links after a click (the Roblox Play button). Any other scheme is refused.

### Reproduce the engine checks

```powershell
.\servo-browser\target\debug\zro-servo.exe --check
.\servo-browser\target\debug\zro-servo.exe --check-react
```

Both checks first mount the bundled UI and arcade and submit through the React address bar, and always use throwaway storage and no extensions. The local check also fails if any of the enabled web platform features is missing. The first runs a loopback server with JS modules, CSS Grid and a JSON endpoint. It sends a pointer down/up into the engine and checks handler results and history across a real tab switch. The second requests the public [React TodoMVC demo](https://todomvc.com/examples/react/dist/) and exercises a task through DOM events. Both checks are opt-in and use the same compositor as normal browsing; frames are written to `servo-browser/target/local.png` and `react.png`. No desktop screenshots or OS input are needed. A check exiting with a nonzero code is a failure.

Parity snapshots: `zro-servo.exe --capture https://example.org` opens one page in a new tab with the profile (add `--private` for a clean one), waits 15 seconds (`ZRO_CAPTURE_WAIT` changes that), saves `target/capture.png` and prints a short report (title, page height, images, broken images, style sheets, loaded fonts, requests blocked by extension rules, memory). `ZRO_CAPTURE_JS` adds a script whose result is printed; `ZRO_SERVO_CONSOLE=1` prints page console messages. Compare it with the same page in Chrome at the same window size.

Optional network regression check: `zro-servo.exe --check-search` submits the literal query `lol` to Google. It cannot guarantee results or prevent Google from requesting verification. The saved `target/search.png` can include identifying information from the response; keep it private.
