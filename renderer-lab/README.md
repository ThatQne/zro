# zro desktop renderer lab

From the repository root:

```powershell
pnpm build
cargo build --locked --release --manifest-path renderer-lab/Cargo.toml
.\renderer-lab\target\release\zro-reader.exe
```

Opening **zro-reader.exe** now starts the complete zro desktop shell: vertical tabs, URL bar, new tab games, downloads, profiles, settings, history and extensions. It uses a separate `com.zro.renderer-lab` data directory. This build does not register itself as the default browser, change GPU preferences or install production updates. Test extensions must be installed into the lab profile.

### Engines

- Normal tabs use WebView2 for JavaScript, streaming media, forms, browser storage, extensions and full web interaction. A blank launch is a normal zro new tab. Pass a URL to the executable to open that page.
- Choose **Rust** next to the address bar. On an HTTPS page it opens a separate text-reader tab for that address. From a blank tab it opens the local Rust reader welcome page. Use the address bar there to enter another HTTPS URL. **Live ↗** returns to a matching live tab if present or opens the interactive version. Reader tabs are disabled in private mode.
- The reader makes its own cookie-free HTTPS request for UTF-8 HTML. It does not reuse the page DOM, run page scripts, submit forms, load remote assets, run extensions, or apply zro's WebView2 request filters. Use it only for public articles, not signed links or private content. Live and reader requests can yield different pages. Text is extracted and escaped, then laid out with Blitz and painted with Vello CPU into a bounded page bitmap. Use the page arrows for longer documents. Links are grouped at the end. The desktop interface itself still uses a WebView.
- The reader has a 2 MiB source limit. It caches eligible HTTP responses in a 4 MiB in-memory, least-recently-used DEFLATE store for up to two minutes. This is a cache limit, not a process limit. Reload bypasses it. No model-weight or embedding compression is applied to JavaScript.
- **Settings → General → Compact tabs** is enabled by default in the lab. It keeps one eligible background tab warm. Older eligible tabs may freeze after 4 seconds and unload after 15 seconds. Switching to an unloaded page may require a network request. Playing media, tabs marked to stay awake and pages with unsafe-to-restore state have extra protections. A draft snapshot is not a saved JavaScript heap; save important work. Disable Compact tabs for long-running applications.

### Tests

```powershell
pnpm test:browser
cargo test --locked --release --manifest-path renderer-lab/Cargo.toml -- --include-ignored --test-threads=1
cargo run --release --manifest-path renderer-lab/Cargo.toml --features lab-smoke --bin zro-lab-check
cargo run --release --manifest-path renderer-lab/Cargo.toml --features lab-smoke --bin zro-lab-check -- --compact
node scripts/compare-lab.cjs chrome msedge
```

Optional online check: `cargo run --release --manifest-path renderer-lab/Cargo.toml --features lab-smoke --bin zro-lab-check -- --public-demo` loads the public Rust Book and TodoMVC React demo in a fresh lab profile. It is not part of the performance timing.

The separate `zro-lab-check.exe` runs hidden tests and exits. `zro-reader.exe` always opens the interactive app. The default checks use loopback test pages and isolated profiles. Comparison scripts need Playwright, Node and installed Chrome/Edge. See [benchmark notes and caveats](../docs/renderer-benchmark.md).

### Standalone diagnostics

`--reader` retains the original trusted-document viewer. `--probe` measures layout only; `--browser` and `--extension DIR` launch the old isolated single-view test harness. Omit these flags to use the full desktop browser. The trusted-document viewer is an in-process experiment, not a general-purpose sandbox.
