# zro · Servo browser preview

This is a separate Windows desktop executable, not renderer-lab, an article extractor or a Tauri plugin. It embeds Servo 0.9.0 (SpiderMonkey, Stylo, WebRender) and the real zro React frontend in a winit window, with no Chromium/WebView2 fallback. Servo calls its page object a `WebView`; it is unrelated to Microsoft's WebView2. No separate Servo installation is needed.

**Experimental, public demos only.** Do not use personal accounts, passwords, payment details, untrusted links or sensitive data. This is a single-process preview without Chrome's isolation. Site data (cookies, local storage, IndexedDB, HSTS) is kept in its own profile at `%LOCALAPPDATA%\zro-servo\profile`, never the production zro profile, so consent choices, sign-ins and the zro settings you pick (including the search engine) survive restarts. Cookies are written when the window closes normally. Pass `--private` for a throwaway session, or set `ZRO_SERVO_PROFILE` to use another folder. No automatic updates. No Chrome extensions, production download manager, DRM or video playback. This build does not enable the GStreamer backend. Sites that depend on unsupported web APIs may display incorrectly or not work.

### Start

From the repo root, using the Windows MSVC toolchain, CMake, Python, libclang and an OpenGL-capable driver. If LLVM is already installed, set LIBCLANG_PATH to its bin directory instead of installing the private build dependency:

```powershell
pnpm install --frozen-lockfile
pnpm build
uv pip install --only-binary :all: --target servo-browser/.deps/clang libclang==18.1.1
$env:LIBCLANG_PATH = (Resolve-Path servo-browser/.deps/clang/clang/native).Path
# If VS 2026 selects headers that require Clang 19+, use matching VS 2022 headers:
$env:BINDGEN_EXTRA_CLANG_ARGS = '-isystem "C:/Program Files/Microsoft Visual Studio/2022/Community/VC/Tools/MSVC/14.40.33807/include"'
cargo +1.100.1 build --locked --manifest-path servo-browser/Cargo.toml
.\servo-browser\target\debug\zro-servo.exe
```

Run the executable without arguments for the new-tab screen or pass an HTTP(S) URL (flags such as `--private` may come before or after it). Ctrl+L focuses the address bar. Enter navigates or searches. Ctrl+T / Ctrl+W open and close tabs. Ctrl+Up / Ctrl+Down cycle the list. Ctrl+R reloads and Alt+Left / Alt+Right traverse history. Ctrl+wheel changes page zoom. The same page surface is shared between tabs; switching hides the previous tab and shows the next without reloading it. There is no claim of lower memory or faster performance than Chrome, especially in this debug build.

The Servo shell loads the built `dist/index.html` and assets via a dedicated, local-only resource delegate. Rebuild the frontend before rebuilding Rust when editing UI code. The original new tab and arcade use a separate content origin. The host implements a subset of the frontend's command/event contract; a visible button does not imply its native service is ported. No site receives that bridge. The Servo shell and pages share a process, not a security boundary.

Web platform features. Servo 0.9 ships several APIs behind preferences. The shell turns on the ones common sites feature-detect and depend on: IntersectionObserver (lazy images, infinite lists), FontFace, IndexedDB, constructable stylesheets (`adoptedStyleSheets`, used by web components), composition events (IME), `execCommand`, visual viewport, OffscreenCanvas, the Permissions and StorageManager APIs, WebGL2, and CSS `aspect-ratio`, multi-column layout, container queries, `backdrop-filter`, variable fonts and `-webkit-text-fill-color`. APIs that need browser UI this shell lacks (notifications, clipboard prompts, geolocation) stay off. Layout differences that remain come from the engine itself, not the shell. The most visible one: Servo does not implement CSS `mask-image` yet, so icons drawn as a coloured box cut out by a mask (Wikipedia's toolbar and contents icons, some GitHub buttons) appear as solid squares.

Search verification pages. Google may ask unfamiliar clients to confirm they are not automated. The shell does not try to get around that: it identifies itself with Servo's own user agent. Solve the check once and the profile keeps the cookie, or pick DuckDuckGo or Bing under Settings, which is now remembered between launches.

Run Cargo from the repository root or from `servo-browser` so it picks up `.cargo/config.toml`. Stylo's compile-time worker stack is set to 8192 KiB; a complex Google search results page reproduced a fatal stack overflow on the 512 KiB default. The build does not turn off parallel layout.

### Reproduce the engine checks

```powershell
.\servo-browser\target\debug\zro-servo.exe --check
.\servo-browser\target\debug\zro-servo.exe --check-react
```

Both checks first mount the bundled UI and arcade and submit through the React address bar, and always use throwaway storage. The local check also fails if any of the enabled web platform features is missing. The first runs a loopback server with JS modules, CSS Grid and a JSON endpoint. It sends a pointer down/up into the engine and checks handler results and history across a real tab switch. The second requests the public [React TodoMVC demo](https://todomvc.com/examples/react/dist/) and exercises a task through DOM events. Both checks are opt-in and use the same compositor as normal browsing; frames are written to `servo-browser/target/local.png` and `react.png`. No desktop screenshots or OS input are needed. A check exiting with a nonzero code is a failure.

Parity snapshots: `zro-servo.exe --capture https://example.org` opens one page in a new tab with the profile (add `--private` for a clean one), waits 15 seconds, saves `target/capture.png` and prints a short report (title, page height, images, broken images, style sheets, loaded fonts). Compare it with the same page in Chrome at the same window size.

Optional network regression check: `zro-servo.exe --check-search` submits the literal query `lol` to Google. It cannot guarantee results or prevent Google from requesting verification. The saved `target/search.png` can include identifying information from the response; keep it private.
