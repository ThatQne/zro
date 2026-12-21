# Patched crates

Servo 0.9.0 comes from crates.io. A few crates are replaced through
`[patch.crates-io]` in `Cargo.toml`.

## Setup

`servo-script`, `servo-script-bindings`, `servo-net`, `servo-storage` and
`servo-allocator` are not committed:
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
