# Patched crates

Servo 0.9.0 comes from crates.io. A few crates are replaced through
`[patch.crates-io]` in `Cargo.toml`.

## Setup

`servo-script`, `servo-script-bindings`, `servo-net` and `servo-storage` are
not committed:
only their `.diff` files are. After cloning, create them once:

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

- Lazy loading of images and iframes (`loading="lazy"`), backported from
  Servo's main branch: servo/servo#50809 and servo/servo#50842 (merged
  2026-12-14, after 0.9.0). Off-screen images are not fetched or decoded
  until they come within 600px of the viewport, and no longer hold up the
  page's load event.
- Media without a media backend: this build has no GStreamer, so nothing
  can be decoded, but Servo's placeholder player never reported success or
  failure. A page with a `<video>` kept its load event waiting forever and
  downloaded the video for nothing. Such loads now fail the way an
  unsupported format does (an `error` event), before any download. Search
  for `media_backend_available`.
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

## servo-script-bindings (`servo-script-bindings.diff`)

The `loading` IDL attribute on `HTMLImageElement`, part of servo/servo#50809,
so pages that feature-detect native lazy loading find it.

## servo-net (`servo-net.diff`)

The disk HTTP cache evicted its newest entries first when it grew past its
size limit, and could loop forever once its index was empty. Backported from
servo/servo#50899 (merged 2026-12-20): oldest entries go first, by insertion
time. The shell turns the disk cache on for its profile (256 MB) and stores
the memory cache to it on exit, which Servo only does when the embedder asks.

## servo-storage (`servo-storage.diff`)

Private sessions (`--private`, no profile) leaked IndexedDB data into the
working directory. The client storage thread was meant to keep its temporary
directory alive, but `let _ = temp_dir;` does not capture a value in a
closure, so the directory was deleted as soon as it was made. Opening the
storage registry there failed, and the in-memory fallback had an empty base
path, so every database went to `./bottles/` relative to wherever the
browser was started, and stayed after exit. The directory is now kept for
the thread's lifetime, and the fallback uses the system temp directory.

## Not patched: the allocator

mimalloc (v3, through `servo-allocator`) was tried in place of the Windows
heap and measured worse: 15-50% more private memory on the same pages
(Wikipedia 640 to 880 MB, w3schools 1,298 to 1,930 MB), with its options
tuned or not. The Windows Segment Heap (opted into through the application
manifest) lowered private memory by a few percent but made DOM-heavy script
4-30% slower in innerHTML and createElement loops, so `zro-servo.manifest`
keeps the default NT heap.
