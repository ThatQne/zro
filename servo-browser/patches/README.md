# Patched crates

Servo 0.9.0 comes from crates.io. A few crates are replaced through
`[patch.crates-io]` in `Cargo.toml`.

## Setup

`servo-script`, `servo-script-bindings`, `servo-net`, `servo-storage`,
`servo-allocator`, `servo-paint`, `servo-layout`, `servo-fonts`, `mozangle` and
`stylo` are not committed: only their `.diff` files are. After cloning, create them once:

```
cargo fetch
node patches/vendor.mjs
```

`node patches/vendor.mjs --force` recreates them after a `.diff` changes.

## content-security-policy

`content-security-policy` 0.9.0 (MIT/Apache-2.0), committed whole, with one
change in `src/lib.rs`: requests for `https://<id>.zroext.invalid/` (files of
installed extensions, served by the shell) are never blocked by a page's
Content Security Policy. Chromium does the same for `chrome-extension:` URLs,
which is what lets content scripts load their web-accessible scripts and
modules on sites with strict policies such as YouTube. Search for
`is_extension_resource` to see the patch.

## servo-script (`servo-script.diff`)

- Screen and window geometry without a round trip. `screen.width`,
  `height`, `availWidth`, `availHeight`, `outerWidth`, `outerHeight`,
  `screenX` and `screenY` each asked the embedder and blocked the script
  thread until the embedder's thread, which also paints, answered: 10-40 ms
  a call while it was busy, and after load BBC's scripts asked about 25
  times, YouTube's about 100. The embedder now publishes the geometry
  whenever it changes (`set_embedder_screen_geometry`) and the script thread
  reads it directly. zro had never answered at all, so every page saw a 0x0
  screen; they now see the same values as Chrome. Load times, CPU and memory
  on YouTube, BBC and GitHub are unchanged (the waits came after load).
- First paint while a parser-blocking script loads. Servo holds layout until
  the `<body>` has parsed for 200 ms (`INITIAL_REFLOW_DELAY`), then lets it
  run, but only the parser checked that deadline, between tokens. A parser
  waiting for a script checked nothing, so the content above the script was
  not drawn until it had loaded and run: YouTube's server-rendered page
  waited about 85 ms for its main script. Blocking layout now also starts a
  timer (`run_steps_after_a_timeout`) that lifts the hold at the deadline.
  Render-blocking stylesheets still hold the first paint. Same build, with
  and without the timer: YouTube's first contentful paint at 416-421 ms
  instead of 485-525; with 100 or 50 ms instead of 200 it gained only about
  25 ms more, so the deadline stays Servo's.
- Module scripts parse on another thread. Servo parsed classic scripts off
  the script thread (`dom_script_asynch`) but every fetched module with
  `CompileModule` on it, one at a time. With that preference, a page's
  fetched JavaScript modules now compile to stencils on their own threads
  and are instantiated on the script thread when ready; the module map and
  its callbacks finish there (`module_fetch_finished`). mozjs only wraps the
  classic-script compile in C++ glue: `JS::CompileModuleScriptToStencil`
  for a `FrontendContext` returns `already_AddRefed<JS::Stencil>`, which
  the MSVC x64 ABI returns through a hidden first pointer, so it is
  declared that way (Windows x64 only; elsewhere and in workers the old path
  stays). A page importing 24 modules of 160 KB reaches DOMContentLoaded in
  about 190 ms instead of 570; GitHub's repository page, warm, in 310-330 ms
  instead of 620-645, with the same CPU time and memory.
- Classic scripts compile as they arrive, not when the parser reaches them.
  While the parser waits on a script, the prefetch scanner fetches the
  scripts after it; those were compiled one at a time, each only when the
  parser got to it. Roblox loads 114 parser-blocking scripts (15.7 MB), and
  their compiles alone took about 650 ms of its 2.6 s before
  DOMContentLoaded, though the bytes were mostly there. The scanner now
  fetches each classic script (no `type="module"`, no `nomodule`) with a
  callback on the fetch thread and, once it is in, starts its compile on a
  thread of its own (`SpeculativeScripts`). When the parser's fetch ends, it
  takes that compilation if the source text, final URL and muted-errors flag
  are the same, and compiles as before otherwise; compilations not taken by
  the time the document has loaded are dropped. No resource timing entry or
  CSP report comes from these fetches, as from the prefetches before. On
  Roblox 120 of 121 scripts used it; alternating warm runs of the same
  build with and without it: DOMContentLoaded 2.1-3.3 s (median 2.5)
  instead of 2.9-4.4 (3.5), the last game thumbnail loaded at 5.1-7.8 s
  (5.4) instead of 6.1-8.8 (8.1), same memory and CPU time.
- Lazy loading of images and iframes (`loading="lazy"`), backported from
  Servo's main branch: servo/servo#50809 and servo/servo#50842 (merged
  2026-12-14, after 0.9.0). Off-screen images are not fetched or decoded
  until they come within 600px of the viewport, and no longer hold up the
  page's load event.
- Media: `../media` (`zro-media`) is a media backend on top of Media
  Foundation, and `servo-script` depends on it for Media Source Extensions
  (`dom/media/mediasource.rs`, `sourcebuffer.rs`, `sourcebufferlist.rs`).
  `htmlmediaelement.rs` attaches a source to its player, follows the
  autoplay rules of Chrome, fetches `preload="none"` files when they are
  played, and no longer pauses the player on every state update. A new frame
  of the same size goes straight to the painter (`painter.rs`, `ASYNC_IMAGE`)
  instead of laying out the page again. Where no backend starts, loads fail
  at once as an unsupported format does (`media_backend_available`), instead
  of holding the page's load event forever.
- SVG `clip-path: path()`: the SVG renderer only knows references to
  `<clipPath>` elements, so the serialized copy gets one. The logo in "Sign in
  with Google" buttons was a coloured square without it.
- Windows fonts: families named after one weight ("Segoe UI Semibold",
  "Arial Black", "Calibri Light") are found, as in Chrome.
- Paced CSS animations: every frame of a running animation marked its
  element dirty, and the restyle that followed laid out and repainted the
  whole document. On Wikipedia one infinite animation (`.mw-pulsating-dot`)
  meant about 400 full layouts while the page loaded, 16 ms each.
  `Window::reflow` now times every reflow that does work, and the animation
  manager sums that per animation step (restyle, layout and display list)
  into a smoothed cost; steady animations mark their elements dirty at most
  once per `cost / 0.25` seconds (capped at 0.1 s; no pacing below 4 ms).
  Starting, finishing and cancelled animations are never delayed. Search for
  `note_reflow_cost` and `min_dirty_interval`.
- Node removal walked the removed node's whole subtree looking for `<slot>`
  elements, on every removal. Only a slot inside a shadow tree can have
  assigned nodes, so the walk now runs only when the parent is in one.
- Fragment parsing (`innerHTML`, `outerHTML`, `insertAdjacentHTML`,
  `createContextualFragment`, `setHTMLUnsafe`): Servo built a new Document,
  a full page parser and the document's tree for every call, ran that
  document's load steps, then moved every node into the page, so each node
  ran the connected insertion and removal steps of a throwaway document. A
  small `innerHTML` cost about 40 µs before any markup was parsed, a third of
  it garbage collection tracing the dead Documents. The tree builder now
  works straight into a DocumentFragment of the page's document, as Chrome
  does, and the fragment's top-level nodes are appended to it directly (the
  tree builder's `html` root is never inserted, and one is reused per
  document). What the separate document guaranteed is kept: no custom element
  definition is looked up and no element is upgraded while parsing (an
  `innerHTML` into a template's contents never upgrades; elsewhere each
  element is tried once parsing ends, in tree order, as the old appends did),
  the page's quirks mode and doctype are never touched, and declarative
  shadow roots follow the caller. One change matches Chrome and Firefox
  rather than Servo 0.9: `<noscript>` content is raw text when the page has
  scripting, so it parses the same way the page's own markup does. XML
  documents keep the old path. Search for `parse_html_fragment_into`.
- Pages that never create a `MutationObserver` no longer look up the
  mutated node's global on every DOM change before finding that out.
- Cloning (`cloneNode`, `importNode`, which frameworks use to stamp
  templates). The spec clones a child with its whole subtree and then appends
  it, and every append walks the appended subtree (binding, insertion steps,
  upgrades), so a node at depth d was walked d times. A copy that is not a
  document is now built top-down: each copy is appended to its parent copy
  before its own children are cloned, so every append inserts one node. The
  copy is disconnected and outside any shadow tree, nothing can observe the
  new nodes and no script runs during the clone, so the result is the same;
  documents and shadow root contents keep the spec order. Search for
  `clone_children_top_down`.
- Each cloned element got its rare-data block (a few hundred bytes) allocated
  only to store a null custom element registry; that store is skipped when
  there is nothing to clear.
- A `<button>` with a `type` attribute created its `ValidityState` (a JS
  object) to recompute `:valid`/`:invalid`. A button can only be invalid
  through a custom error, which creates that object, so until then the
  pseudo-classes are updated without it (`update_pseudo_classes_for`).
- Links (`<a>`, `<area>`) copied the old and new value of every attribute
  into new strings to compare them, though only `href` matters there.
- An element state change (`:link`, `:valid`, `:disabled`, `:defined`, ...)
  recorded a restyle snapshot in the document even for an element outside
  it. Attribute changes already skip that, since such an element is restyled
  in full once inserted, and the restyle pass drops those entries anyway.
  The entry kept the element, and through it its whole detached tree, alive
  until the next reflow, so trees built or cloned off the document stayed in
  memory for the rest of the task and every garbage collection traced them
  again; a non-empty map also forced a restyle pass. Now only connected
  elements record one.
- Copying an element's attributes (cloning) cloned each value twice: once to
  store and once for the attribute change steps. Every attribute but `style`
  now clones its value once, and the change steps read the original in place
  (`push_cloned_attribute`).
- The script thread turns on the small-block cache from `servo-allocator`
  (below) when it starts, trims it each time it waits for work, and empties
  it when it exits.
- Pages dropped from Back history were never collected. The shell keeps two
  earlier pages per tab; when a third is dropped, its document exits, but its
  DOM stays in the JS heap until SpiderMonkey's next collection, and
  SpiderMonkey does not see the Rust memory behind DOM objects, so that can
  be many pages later. The script thread now runs one collection after a
  document exits, once it is waiting for work and every remaining document
  has finished loading (`collect_after_exit`). Five same-site navigations
  through copies of a long Wikipedia article: 775 MB private at the end
  before, 675 to 719 MB after; the process heap 415 MB against 326 to 350 MB.
  The collection takes 150 to 250 ms on the script thread after such a page,
  at a moment when nothing is loading; scrolling is not on that thread.

- Inline `<svg>` is drawn by serializing a copy of it to XML. The XML
  serializer declares each element's namespace and then wrote the element's
  `xmlns` attribute again, a duplicate attribute, so the result was not XML
  and the icon was not drawn at all (Roblox's info icons, and any React icon
  that carries `xmlns`). The copy now drops `xmlns` attributes and declares
  `xlink` on its root when `xlink:href` is used, which the serializer does not
  declare either (`fix_namespace_attributes`). The copy also gets the
  element's computed `color`, as `fill="currentColor"` drew black instead of
  the text colour.

- Inline SVG copies also get the computed paint of every element: `fill`,
  `stroke`, their opacities, `stroke-width`, `fill-rule`, line caps and joins
  and `opacity`, written where they differ from the parent's
  (`copy_computed_paint`). Icon sets colour their SVGs from CSS classes
  (`.icon path { fill: #1db954 }`), which the serialized copy loses, so
  Spotify's logo and navigation icons were drawn black or not at all.

- `document.all` (`dom/html/htmlallcollection.rs`). Its interface object has
  SpiderMonkey's `JSCLASS_EMULATES_UNDEFINED`, so it is falsy, `typeof` gives
  `"undefined"` and it equals `null`, as in every browser. Without it,
  Polymer's sanitizer (YouTube) took the missing `document.all` as its
  "not set" marker and replaced every falsy binding with a placeholder:
  the mini-guide icons were empty. `length`, `item()` and `namedItem()` work;
  indexed and named property access and calling it as a function do not.

- Web Animations: `Element.animate()`, `getAnimations()` on elements and the
  document, and the `Animation` members (`play`, `pause`, `finish`,
  `cancel`, `reverse`, `currentTime`, `startTime`, `playbackRate`,
  `playState`, `pending`, the `ready` and `finished` promises, `onfinish`,
  `oncancel`, `onremove`, `persist`, `commitStyles`), behind
  `dom_web_animations_enabled`, which the shell turns on. Stripe's home page
  called `getAnimations()` without checking for it and showed "Unexpected
  error". `dom/animations/animation.rs` holds the timing model (phases,
  iterations, direction, effect easing, fill, the finished state, removal
  of replaced animations); each animation with a target has a style
  animation (see stylo below) that applies its keyframes at the progress
  worked out here, updated once a frame by the document's animation manager.
  `KeyframeEffect` now reads its timing options, the composite operation,
  property-indexed keyframes (`{ opacity: [0, 1] }`) and computes missing
  keyframe offsets. Simplifications: `pause()` and rate changes apply at
  once (a `play()` waits for the next frame, as the spec's pending play
  task does), events are plain `Event`s rather than
  `AnimationPlaybackEvent`s, pseudo-element targets and the `offset` and
  `composite` members of property-indexed keyframes are not supported, and
  CSS animations and transitions are not listed by `getAnimations()`. A test
  page (fills, easing, pause and seek, infinite alternation,
  property-indexed and single keyframes, cancel through `getAnimations()`,
  `finish()`, promises and events) gives the same log as Chrome, apart from
  the order of two promises settled in the same frame, and the same
  picture.

- SVG presentation attributes holding `var()` (`fill="var(--brand, #fff)"`)
  were dropped, as the per-property parsers reject `var()`, so such shapes
  were black: Stripe's buttons and customer logos. They are now parsed as a
  declaration that the cascade resolves (`parse_svg_attribute`).

- The serialized copy of an inline `<svg>` also gets its used size as
  `width` and `height` when those are missing or percentages (an `<svg>`
  sized by CSS): drawn as a document of its own, it otherwise had a 100 by
  100 viewport, and `x="50%"` text fell outside the box. It also gets the
  computed font (`font-family`, `font-size`, `font-weight`, `font-style`), so
  `<text>` uses the page's fonts, web fonts included.

- SVG text (`event_loop/svg_font.rs`). The font resolver cached `fontdb` IDs,
  but every SVG is parsed with its own copy of an empty font database: in
  every SVG after the first that used a font, the cached ID was missing or
  named another face, and the text was not drawn. The cache now holds the
  font files, which are found in or added to the database at hand. A family
  that is not installed falls back to the default font, as in browsers,
  instead of drawing nothing.

Compiled scripts are kept on disk. After a script from the HTTP cache has run
once, its bytecode goes to `jscache` in the profile, keyed by the engine
build, the URL and a SHA-256 of the source, and the next load decodes that in
place of parsing. Private sessions have no such cache, and clearing the HTTP
cache empties it. Search for `bytecode_cache`; `ZRO_NO_JSCACHE=1` turns it
off. Warm loads, off against on: YouTube 3,008 against 2,019 ms, Twitch 2,359
against 1,862, Roblox 2,595 against 2,255.

Shared workers follow their owner documents (a worker ends when the last one
goes away), and fonts of `@font-face` rules load when text first needs them,
with `document.fonts` reporting them as in other browsers.

`:has()` is supported (with `relative_selectors.rs` in servo-layout), as are
the CSSOM side of container queries (`CSSContainerRule`), `scrollTop` with
fractions no finer than 1/1024, and `content: none` for the computed style of
a pseudo-element that does not exist.

The `size` of an `<input>` is its intrinsic width and no longer a value for
`width`, so it stretches in flex and grid containers and has room for its
padding with `box-sizing: border-box`. A `<select>` is as wide as its longest
option, and shows its arrow only while it has its native look.

## servo-script-bindings (`servo-script-bindings.diff`)

The `loading` IDL attribute on `HTMLImageElement`, part of servo/servo#50809,
so pages that feature-detect native lazy loading find it.

`HTMLAllCollection.webidl` and `Document.all`; in the code generator,
`HTMLAllCollection` objects get `JSCLASS_EMULATES_UNDEFINED`.

The Web Animations members listed above: `Animation.webidl` (with the
`AnimationPlayState` and `AnimationReplaceState` enums),
`Animatable.getAnimations()` and `Document.getAnimations()`.

## servo-net (`servo-net.diff`)

Servo asks the embedder about every request before fetching it
(`WebResourceRequested`) and waits for the answer. The shell answers on its
main thread, which also paints and waits for the display to present, so each
request waited up to a frame or two before its fetch could even start: on
YouTube, six render-blocking scripts that all came from the cache took about
30 ms each, one after another. `request_interceptor.rs` now takes a hook the
embedder installs (`set_intercept_hook`), called on the network runtime, which
passes a request, blocks it, redirects it, or hands it to the embedder as
before. The shell's hook (`src/netfilter.rs`) applies extension network rules
right there and sends only zro's own pages, extension files and the UI's own
requests to the main thread. YouTube, warm, no extensions: DOMContentLoaded at
470-514 ms instead of 589-676, first contentful paint at 537-590 instead of
601-660. With uBlock Origin Lite's 19,176 rules: DOMContentLoaded at 640-737 ms
instead of 841-869, and BBC's load event at 2.3 s instead of 2.6-2.8, with the
same requests blocked.

The disk HTTP cache evicted its newest entries first when it grew past its
size limit, and could loop forever once its index was empty. Backported from
servo/servo#50899 (merged 2026-12-20): oldest entries go first, by insertion
order. The shell turns the disk cache on for its profile (256 MB) and stores
the memory cache to it on exit, which Servo only does when the embedder asks.

After every cache hit and every store, the disk cache summed the `size` column
of its whole table, holding its lock. That column comes after the body blob in
each row, so SQLite walked every cached body's overflow pages: 66 ms on a
60 MB cache, growing with it, per hit. A warm GitHub load spent seconds there,
and storing the memory cache at exit (one sum per entry) stalled shutdown for
10 seconds or more. The total is now kept from the per-entry sizes, startup
reads sizes with `length(data)` (row header only) in rowid order, the database
runs with `synchronous = NORMAL` (WAL: a power cut can lose the last writes,
never corrupt it), the exit store is one transaction bounded to 2 seconds that
skips entries a fetch still holds, and entries with no finished response are
not written.

Cookies (`cookie_jar.json`) and saved HTTP credentials (`auth_cache.json`)
were written to the profile as plain JSON. `protected_store.rs` encrypts them
with DPAPI for the current Windows user (`<name>.dpapi`, written to a temporary
file and renamed), reads a plain file from an earlier build once and deletes it
after the next save. HSTS and the other files stay plain JSON. Off Windows the
upstream behaviour is unchanged.

Inline `<svg>` reaches layout as a `data:image/svg+xml` URL, as do most CSS
icons. Each went through a fetch, a parse on a decoder thread, a reflow, a
rasterization on a pool thread and another reflow before it was drawn: an
icon-only page first painted at 69-82 ms against 11 ms for text. The image
cache (`image_cache.rs`) now parses such a URL where layout asks for it when
it is at most 64 KB, and rasterizes images of at most 256 by 256 pixels on the
calling thread (an icon takes 0.01-0.2 ms). Same build, visible window:
YouTube's first contentful paint at 476-483 ms instead of 533-568, its server
rendered skeleton alone at 172-206 instead of 230-282, the icon page at 42-53
instead of 71-82; GitHub, BBC and the local article unchanged.

WebRender keys for a page's images come in batches: the image cache asks the
window thread, which answers through the constellation and the page's script
thread. The first batch was asked for only when the first image had decoded,
by when the script thread was usually busy with the page's scripts, and held
10 keys. A page's image cache now asks for its first batch when it is created,
and the shell sets batches of 64 (`image_key_batch_size`). BBC's first
contentful paint at 99-110 ms instead of 116-221 and its largest contentful
paint at 2.8-3.3 s instead of 3.1-3.5; YouTube and GitHub unchanged.

SVG images were scaled to the requested size in each direction separately,
ignoring `preserveAspectRatio`: Roblox's logo, an SVG of 320 by 60 drawn in a
118 by 30 box, came out stretched. Both rasterization paths now read the
root's `viewBox` and `preserveAspectRatio` (`svg_fit`) and scale uniformly,
aligned as asked, `meet` or `slice` (`svg_raster_transform`); `none`, or no
`viewBox`, keeps the stretch, as the SVG rules say.

Connections are opened ahead for `<link rel=preconnect>` and links the pointer
rests on (`preconnect`), and closed again if nothing uses them. Requests that
go to the same server at the same time wait for one connection and share it if
it turns out to be HTTP/2; each used to make its own TLS handshake first.
Nagle's algorithm is off. Windows takes 35-50 ms for the first certificate
chain it builds in a process, so one is built at startup, of a public root
(`isrg-root-x1.pem`) that needs no network. How the certificates of servers
are checked has not changed. `responseStart` is set, which upstream leaves at
0.

## servo-storage (`servo-storage.diff`)

Private sessions (`--private`, no profile) leaked IndexedDB data into the
working directory. The client storage thread was meant to keep its temporary
directory alive, but `let _ = temp_dir;` does not capture a value in a
closure, so the directory was deleted as soon as it was made. Opening the
storage registry there failed, and the in-memory fallback had an empty base
path, so every database went to `./bottles/` relative to wherever the
browser was started, and stayed after exit. The directory is now kept for
the thread's lifetime, and the fallback uses the system temp directory.

## servo-paint (`servo-paint.diff`)

WebRender's shared texture cache pages are at most 1024 pixels on a side
instead of 2048 (`texture_cache_config`). A 2048 RGBA page is 16 MiB, taken
as soon as the first image or glyph lands in it, and the browser has two
renderers (its own UI and the pages). On an integrated GPU that memory is
the process's own. Peak private memory with 1024 pages, two runs each:
YouTube 667-676 against 731-737 MB, BBC 716-769 against 768-879 MB, the
local Wikipedia copy 515-531 against 580 MB, with the same scroll frame
times and CPU. Images larger than a page get their own texture as before.
512 pages saved a little more and cost CPU on image-heavy pages.

Linked shader programs go through one `ProgramCache` for both renderers
(`shader_cache.rs`) and are kept in `%LOCALAPPDATA%\zro-servo\shader-cache`,
one bincode file per program named by WebRender's source digest (WebRender's
`serialize_program` feature). Through ANGLE every program is translated to
HLSL and compiled by Direct3D, which stalled the first frame of each renderer
for 500-850 ms on every start. WebRender already loads a cached binary when it
creates a program and calls `notify_program_binary_failed` if the driver
rejects one (after a driver or ANGLE update); that file is then deleted and
the program compiled again. First contentful paint of the browser UI after
launch: about 200 ms against 740 ms; of the new-tab page: 365 against
1,520 ms. `ZRO_NO_SHADER_CACHE=1` turns it off.

Memory reports (`collect_memory_report`) include each renderer's GPU memory
from `Renderer::report_memory` under `webrender-gpu/renderer-<n>/`: Servo
reported only the render backend's CPU side. On the new-tab page the
interface renderer holds about 50 MB (24 MB of it pooled render targets) and
the page renderer about 100 MB (50 MB of picture tiles).

`max_shared_surface_size` is 1024 instead of WebRender's 2048: render tasks
(clip masks, blurs, shadows, filters) are packed into shared surfaces of that
size, each allocated whole (2048 pixels: 16 MiB colour, 4 MiB alpha), and
tasks larger than it get their own. Both renderers' render targets on the
local Wikipedia article: 19 MiB against 56 MiB; frame times and screenshots
of border, shadow, blur, backdrop-filter and animation tests unchanged.
`ZRO_SHARED_SURFACE` overrides it, `ZRO_TILE_SIZE=<w>x<h>` the picture cache
tile size (see the main README for why tiles stay at 1024x512).

A WebGL canvas that has not presented a frame yet has no front buffer. Its
external image lock returned texture 0, which samples as opaque black, so
until the page drew, the canvas covered what is behind it with a black box
(Stripe's page-sized hero canvas). `webrender_external_images.rs` locks such
a canvas to a 1x1 transparent texture instead, made once, keeping
WebRender's texture and unpack-buffer bindings.

The scale of the display and the pinch zoom are two reference frames now.
WebRender takes a transform that can be animated as identity when it snaps
to device pixels, so with one frame for both everything was snapped to CSS
pixels: at 150% scale thin borders went missing or came out uneven. Only the
pinch zoom can be animated.

## servo-layout (`servo-layout.diff`)

Display lists cover the viewport and a margin, not the whole page. Every
repaint rebuilt the display list for every line of text of the document: on
a 37,000 pixel Wikipedia article that was about two thirds of each layout
(about 30 ms), and the page repaints for each animation frame (its pulsing
dot), image arrival and script change, about 110 times while it loads.
`PaintTraversalHandler::culls` lets the display list builder leave out line
boxes and images of the root scroll frame's content that lie more than three
viewports (at least 2000 px) above or below the visible area, as Chrome
records only near the viewport. Anything under another spatial node (nested
scroll containers, transforms, sticky and fixed positions) is always
included, and hit testing, which shares the traversal, never culls. When the
renderer or script scrolls so that less than a third of the margin is left,
`set_scroll_offsets_from_renderer` / `set_scroll_offset_from_script` mark the
display list stale, and script schedules a rendering update as for any stale
list. Screenshots match the full list at the top, middle and end of the
article, after script scrolling and after a fast mouse-wheel fling (at most
one grey level on 802 pixels from GPU rounding). `ZRO_NO_CULL=1` builds full
lists, as upstream.

CSS masks (`mask-image`, `mask` and their `-webkit-` forms) were not parsed at
all: Servo's style engine only reads them with `layout.css.masking.enabled`,
which servo-config has no setting for, and layout had no code to draw them.
Icon sets draw their glyphs this way, a box filled with `currentColor`
masked by an SVG, so Roblox's search, arrow and sidebar icons were solid
grey squares or missing. The shell turns the pref on, a mask now makes a
stacking context, and `display_list/mask.rs` draws image layers: it builds an
alpha bitmap of the border box at device resolution, with each layer placed
by `mask-size`, `mask-position`, `mask-repeat`, `mask-origin` and
`mask-clip` (sharing the background code), read by `mask-mode` and combined
by `mask-composite`, and pushes the element's stacking context with an
image-mask clip, so WebRender masks the whole element once. Masks are kept
across display lists by content (`MaskImages`), so equal icons share one
image; once there are more than 64 or they hold more than 8 MB, those unused
for two display lists are freed. An image that is
missing or not loaded yet masks everything, as the specification says.
References to SVG `<mask>` elements are not drawn yet; such elements stay
unmasked, as before. A test page of eight cases (shapes, `contain`, repeats,
luminance, a missing image, opacity with a masked child) matches Chrome's
screenshot.

Gradient mask layers (`mask-image: linear-gradient(to right, transparent,
#000 20%)`, the usual way to fade the edges of carousels and text) are drawn
too: `gradient::resolve` now gives a gradient's geometry and colour stops
without handing them to WebRender, and `draw_gradient` draws one tile of it
(linear, radial, conic, repeating) for the layer. Stripe's GDP counter hid
its next value below the line this way, and showed both. Nine cases (fades,
circles and ellipses, stripes, conic, luminance, sized, composited) match
Chrome.

`stylesheets/servo.css` no longer has `svg > * { display: none }`. It kept
SVG children from being laid out as HTML before inline `<svg>` became a
replaced element; since, it only stopped style from reaching anything
below the first level of an SVG, so the serialized copy lost the colours of
elements inside a `<g>` (Stripe's Ford logo drew black) and
`getComputedStyle()` reported `display: none` for SVG children. Styling the
865 SVG elements of YouTube's home page moved its load CPU time less than
run-to-run noise, and peak memory by 2 to 7 MB.

`clip-path: polygon()`, `path()` and `shape()` were ignored, so elements
meant to be clipped away showed: eBay's "skip to main content" link sat over
its header. `display_list/mask.rs` (`ShapeOutline`) flattens the shape,
curves and arcs included, and draws its coverage into an alpha mask with the
shape's fill rule; the stacking context gets it as an image-mask clip
(`shape_clip_chain`), as for CSS masks.

`text-overflow: ellipsis` (with the pref the shell turns on): lines of a
block with `overflow` other than `visible` that run past its end are cut at
the last glyph that fits with the ellipsis, and the ellipsis is drawn in the
line's style (`line::apply_text_overflow`, `ShapedTextSlice::
truncated_to_advance` in servo-fonts). GitHub's file list and commit
messages, Twitch's titles.

CSS counters (`counters.rs`). Servo numbered list items by their position
among siblings only and drew `counter()` as `0`, so `<ol start>`,
`<li value>`, `reversed`, nested lists and every counter a page defines
(Tailwind's code line numbers, numbered headings) were wrong. Before box
construction, one pass over the flat tree in document order applies
`counter-reset`, `counter-increment` and `counter-set` (with the pref the
shell turns on), the implicit `list-item` counter of list items and lists,
`start`, `reversed` and `value`, and records the text of every `counter()` /
`counters()` in `::before` / `::after` content and the `list-item` value of
every numbered `::marker`; box construction reads them. Counter styles
include decimal, leading zeros, Roman, Latin and Greek letters, CJK and
other script digits and `symbols()`. When a value changes (an item is
inserted), the element that shows it gets box damage, so no reused box
keeps an old number. The pass takes about half a microsecond an element, so
it runs again only when the part of the tree being restyled has box damage,
and on pages without counters only when that part starts using them: on a
Wikipedia article it ran 16 times while loading instead of 104, and not
once for animation frames. A test page of twelve cases matches Chrome, as
does a list that gets an item inserted later.

Container queries (`container_queries.rs`), `-webkit-line-clamp`,
`background-clip: text` (`display_list/text_clip.rs`) and precise
invalidation of style when a stylesheet is added or removed: only elements
that its selectors can match are styled again.

Text is laid out on the pixels of the display. The ascent, descent and line
gap of a font are each rounded to whole device pixels, and so is the leading
above a line, which is how Chrome computes `line-height: normal`. Lines were
up to half a pixel taller, which added up over a page.

Form controls have the sizes, borders, fonts and spacing of Chrome's style
sheet, and `appearance` is supported. The box and tick of a checkbox or radio
button are pseudo-elements that go away with `appearance: none`. The borders
of buttons and text fields count as 2px but are painted as a thin rounded
line for as long as a page does not style them (`native_control`).

Buttons and inputs sit on the line by the baseline of their text, whatever
their `overflow`. `vertical-align: super` and `sub` move by a third and a
fifth of the font size of the parent, and `text-top` and `text-bottom` align
with its text, as in Chrome.

`text-wrap: balance` looks for the narrowest lines that do not add another
one, for two to six lines. It is not applied next to floats.

The `<legend>` of a `<fieldset>` sits in its border (`fieldset.rs`), which
the outlined text fields of Material UI are made with.

A box that is hidden or clipped but was never scrolled has no compositor
layer. Half-pixel edges all round the same way. A table cell keeps its
vertical alignment when its content changes.

## servo-fonts (`servo-fonts.diff`)

`src: local()` in `@font-face` matched the font family alone and took its
first face, so Stack Overflow, which declares its weights and styles as
`local("Segoe UI Bold")`, `local("Segoe UI Italic")` and so on, drew all its
text in whichever face came first: italic. `local_face_candidates` now reads
the style words in the local name (bold, semibold, light, italic, condensed
and others) and picks the family's face closest in width, style and weight
(`local_face_distance`).

`ShapedTextSlice::truncated_to_advance`, for `text-overflow`.

`Helvetica`, `Times` and `Courier` stand for Arial, Times New Roman and
Courier New where Windows has no font of that name.

Metrics depend on the device pixel ratio (`for_device_pixel_ratio`); a change
of it drops the fonts of the page. The generic `monospace` is Consolas, as in
Chrome.

## servo-layout-api (`servo-layout-api.diff`)

The parts of the changes above that script and layout share: container sizes,
which stylesheets changed, relative selectors and the size of text controls.

## stylo (`stylo.diff`)

Animations whose timing script drives, for Web Animations. A style
animation (`servo/animation.rs`) can be `script_driven`: script keeps its
state at `Paused(progress)`, with the effect's easing already applied, and
its fill mode at `both` while the effect applies; the style no longer
cancels it when `animation-name` does not list it, and it asks for animation
ticks while `script_ticking`. Script cannot build its keyframes, which need
the element's style, so it queues a `ScriptAnimationRequest` in the
element's `ElementAnimationSet::pending_script`, and the next restyle of the
element (`matching.rs`, `start_script_animations`) computes the keyframes as
for `@keyframes`, with each keyframe's easing as its
`animation-timing-function`.

## mozangle (`mozangle.diff`)

The browser renders through ANGLE on Direct3D 11, as Chrome and Firefox do
on Windows, instead of the GPU driver's OpenGL (Servo's `no-wgl` feature,
which builds ANGLE from `mozangle`). On this machine's AMD driver, OpenGL
kept about 100 MB of the process heap for itself. Peak private memory on the
local Wikipedia copy: 562-575 MB against 647-659 MB with OpenGL, and 464
against 554 MB on a nearly empty page. Scrolling that article for 150 frames
took about a fifth less CPU (1.9-2.3 against 2.2-2.9 s), with the same
frame times. WebGL 1 and 2 and the screenshots of the engine checks match.

The patch fixes the build: the DLL link command listed hundreds of object
files under the deep `OUT_DIR`, past Windows' 32,767-character command line
limit; they now go in a response file. It also copies `libEGL.dll` and
`libGLESv2.dll` next to the executable (`target/<profile>/`), where surfman
loads them. Ship both DLLs with `zro-servo.exe`; ANGLE is BSD-licensed.

## servo-allocator (`servo-allocator.diff`)

A cache of small freed blocks in front of the Windows heap, used by the
script thread. Building DOM (cloning, `innerHTML`, `createElement`) allocates
several blocks under 1 KiB per node: the node, its attribute storage and
values, its text. Garbage collection frees them in bulk. The process heap
took about 200 ns per call on this pattern, a third of the time of cloning a
tree. Now freed blocks of up to 1 KiB go onto per-thread free lists, one per
16-byte size class, and the next allocation of that class takes one back, up
to 64 MiB. Each time the event loop waits for work, all but 4 MiB go back to
the heap. Blocks stay ordinary process-heap blocks (sizes are rounded up to
16 bytes, the heap's own granularity), so any block may be freed on another
thread or straight to the heap. The links stored in free blocks are XORed
with a per-thread key and checked on use, so a write to freed memory aborts
the process rather than handing out a chosen pointer. `ZRO_ALLOC_CACHE_MB`
and `ZRO_ALLOC_KEEP_MB` set the two sizes; `ZRO_ALLOC_CACHE_MB=0` turns the
cache off. Other threads use the heap as before. Search for `small_cache`.

Same build, cache on against off (medians of three alternating runs at high
priority): a 4-second `createElement` loop made 2.03 million elements against
1.37 million, a 6-second loop of small `innerHTML` sets did 686,000 against
486,000, and cloning a 22-node card 2,000 times took 102 against 129 ms.
Peak private memory did not change (Wikipedia 647 against 640-645 MB, a
6-second cloning loop 667-678 against 663-667 MB).

Replacing the allocator was tried first. mimalloc (v3, through
`servo-allocator`) was tried in place of the Windows heap and measured worse: 15-50% more private memory on the same pages
(Wikipedia 640 to 880 MB, w3schools 1,298 to 1,930 MB), with its options
tuned or not. The Windows Segment Heap (opted into through the application
manifest) lowered private memory by a few percent but made DOM-heavy script
4-30% slower in innerHTML and createElement loops, so `zro-servo.manifest`
keeps the default NT heap.
