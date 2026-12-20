(() => {
  if (!window.__zroNewTabDocument) return;
  const render = () => {
    if (!window.__zroNewTabDocument || document.getElementById('zro-play')) return;
    const A = window.__zroArcade;
    const { clamp, fmt, physics, tetris, factory, snake, shapes, mergeTiers, mergeRadius, mergePoints } = A;
    const BLUE = '#4f80f5', BG = '#0c0c0c', TAU = Math.PI * 2;
    const icon = (name, size = 16) => {
      const paths = {
        back: '<path d="m15 18-6-6 6-6"/><path d="M9 12h10"/>',
        pause: '<rect width="4" height="14" x="6" y="5" rx="1"/><rect width="4" height="14" x="14" y="5" rx="1"/>',
        play: '<path d="m8 5 11 7-11 7Z"/>',
        reset: '<path d="M20 11a8 8 0 1 1-2.3-5.7L20 8"/><path d="M20 3v5h-5"/>',
        settings: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .34 1.88l.06.06-2.83 2.83-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 .6 1.7 1.7 0 0 0-.4 1.1V21H9.6v-.1A1.7 1.7 0 0 0 8.5 19.4a1.7 1.7 0 0 0-1.88.34l-.06.06-2.83-2.83.06-.06A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-.6-1 1.7 1.7 0 0 0-1.1-.4H3V9.6h.1A1.7 1.7 0 0 0 4.6 8.5a1.7 1.7 0 0 0-.34-1.88l-.06-.06 2.83-2.83.06.06A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-.6 1.7 1.7 0 0 0 .4-1.1V3h4v.1A1.7 1.7 0 0 0 15.5 4.6a1.7 1.7 0 0 0 1.88-.34l.06-.06 2.83 2.83-.06.06A1.7 1.7 0 0 0 19.4 9c.38.29.6.73.6 1.2v3.6c0 .47-.22.91-.6 1.2Z"/>',
        left: '<path d="m15 18-6-6 6-6"/>', right: '<path d="m9 18 6-6-6-6"/>',
        rotate: '<path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 6v5h-5"/>',
        down: '<path d="m6 9 6 6 6-6"/>', drop: '<path d="M12 3v13m-5-5 5 5 5-5"/><path d="M5 21h14"/>',
        bolt: '<path d="m13 2-9 12h8l-1 8 9-12h-8Z"/>',
        blocks: '<path d="M4 4h6v6H4zM14 4h6v6h-6zM9 14h6v6H9z"/>',
        mine: '<path d="M6 19h12M8 16l3-11h2l3 11M5 8h14"/>',
        merge: '<circle cx="9" cy="14" r="5"/><circle cx="16" cy="9" r="4"/><circle cx="8" cy="5" r="2"/>',
        snake: '<path d="M4 18h10a3 3 0 0 0 0-6H8a3 3 0 0 1 0-6h11"/><circle cx="18" cy="6" r="3"/>',
        hold: '<path d="M5 4v16M19 4v16M5 12h14"/>',
        trophy: '<path d="M8 3h8v5a4 4 0 0 1-8 0Z"/><path d="M8 5H4v2a4 4 0 0 0 4 4m8-6h4v2a4 4 0 0 1-4 4M12 12v5m-4 4h8m-6-4h4"/>',
        check: '<path d="m5 12 4 4L19 6"/>', lock: '<rect x="5" y="10" width="14" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/>',
        rocket: '<path d="M12 15c-1.5-1.5-2.5-4-2-7 .5-2.5 2-4.5 4-6 2 1.5 3.5 3.5 4 6 .5 3-.5 5.5-2 7Z" transform="rotate(45 13 9)"/><path d="M6 15c-1.5.5-2.5 2.5-2.5 5 2.5 0 4.5-1 5-2.5"/>',
        hex: '<path d="M12 2.5 20.5 7.3v9.4L12 21.5l-8.5-4.8V7.3Z"/><path d="M12 8.5 15 10.2v3.6L12 15.5l-3-1.7v-3.6Z"/>',
        gem: '<path d="M6 3h12l3 6-9 12L3 9Z"/><path d="M3 9h18M12 21 8 9l4-6 4 6Z"/>',
        box: '<path d="M21 8 12 3 3 8v8l9 5 9-5Z"/><path d="m3 8 9 5 9-5M12 13v8"/>',
        flame: '<path d="M12 22c4 0 7-3 7-7 0-4-3-6-4-10-2 2-2 4-3 5-1-1-2-3-2-5-3 3-5 6-5 10 0 4 3 7 7 7Z"/>',
        cpu: '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 2v4m6-4v4M9 18v4m6-4v4M2 9h4m-4 6h4m12-6h4m-4 6h4"/>',
        star: '<path d="m12 3 2.6 5.6 6.1.7-4.5 4.2 1.2 6L12 16.6 6.6 19.5l1.2-6-4.5-4.2 6.1-.7Z"/>',
      };
      return `<svg class="icon" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths[name] || ''}</svg>`;
    };
    document.title = 'New Tab';
    document.documentElement.style.cssText = `background:${BG};color:#e4e4e4;font:13px Outfit,-apple-system,BlinkMacSystemFont,Inter,system-ui,sans-serif`;
    const style = document.createElement('style');
    style.textContent = `
      *{box-sizing:border-box}html{color-scheme:dark}body{margin:0;background:#0c0c0c}button,input,select{font:inherit;color:inherit}
      button{cursor:pointer}button:focus-visible,input:focus-visible,select:focus-visible{outline:1px solid #4f80f5;outline-offset:2px}
      canvas{outline:none!important;-webkit-tap-highlight-color:transparent;user-select:none;touch-action:none}[hidden]{display:none!important}
      #previews canvas{display:block;width:104px;height:72px;margin:4px 0 10px;border-radius:7px;background:#0f0f0f;border:1px solid rgba(255,255,255,.05)}#previews .label{color:#888}
      #zro-play{max-width:1100px;margin:auto;padding:38px 34px 24px;min-height:100vh}.top{height:54px;display:flex;align-items:center;border-bottom:1px solid rgba(255,255,255,.065)}
      #logo{font:400 34px Outfit,sans-serif;letter-spacing:-2px;border:0;background:none;padding:0 10px 4px 0;touch-action:none;user-select:none;cursor:grab;z-index:9}
      #logo:active{cursor:grabbing}
      .cards{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px;margin-top:28px}
      .card{position:relative;display:block;aspect-ratio:3/4;padding:0;text-align:left;background:#0e0e0e;border:1px solid rgba(255,255,255,.07);border-radius:12px;overflow:hidden;isolation:isolate;transition:transform .25s cubic-bezier(.2,.7,.2,1),border-color .25s,box-shadow .25s}
      .card:hover,.card:focus-visible{transform:translateY(-3px);border-color:rgba(122,156,245,.45);box-shadow:0 14px 34px -14px rgba(79,128,245,.45)}.card:active{transform:translateY(-1px) scale(.99)}
      .cover{position:absolute;inset:0;width:100%;height:100%;z-index:-2;transition:transform .6s cubic-bezier(.2,.7,.2,1),filter .4s;filter:saturate(.92)}.card:hover .cover{transform:scale(1.05);filter:saturate(1.1)}
      .card:after{content:'';position:absolute;inset:0;z-index:-1;background:linear-gradient(180deg,rgba(8,8,10,0) 38%,rgba(8,8,10,.55) 62%,rgba(8,8,10,.96) 100%)}
      .card-text{position:absolute;left:0;right:0;bottom:0;padding:16px 16px 15px}.card h2{font-size:19px;font-weight:500;letter-spacing:-.3px;margin:0;color:#fff;text-shadow:0 2px 12px rgba(0,0,0,.6)}
      .card-stat{display:block;margin-top:3px;font-size:11px;color:#9db5f7;font-variant-numeric:tabular-nums}
      .card p{font-size:11px;color:#a5a5a5;line-height:1.5;margin:0;max-height:0;opacity:0;overflow:hidden;transition:max-height .3s ease,opacity .25s,margin .3s}.card:hover p,.card:focus-visible p{max-height:52px;opacity:1;margin-top:7px}
      footer{display:flex;justify-content:space-between;gap:16px;margin-top:24px;padding-top:16px;border-top:1px solid rgba(255,255,255,.04);font-size:10px;color:#444}.dot{display:inline-block;width:5px;height:5px;background:#4f80f5;border-radius:50%;margin-right:7px}
      #arena{padding-top:20px}.toolbar{display:flex;align-items:center;gap:7px;margin-bottom:16px}.toolbar h1{font-size:15px;font-weight:500;margin:0 auto 0 7px}.icon-button,.quiet-button{height:30px;border:1px solid rgba(255,255,255,.07);background:#121212;border-radius:6px;display:inline-flex;align-items:center;justify-content:center;color:#888}.icon-button{width:30px;padding:0}.quiet-button{padding:0 10px;gap:6px;font-size:11px}.icon-button:hover,.quiet-button:hover{background:#181818;color:#ddd;border-color:rgba(255,255,255,.12)}
      .game-layout{display:grid;grid-template-columns:minmax(0,1fr) 220px;gap:18px;align-items:start}.game-layout.full{grid-template-columns:minmax(0,1fr)}.game-layout.full aside{display:none}
      .surface{position:relative;display:grid;place-items:center;min-width:0;min-height:410px;background:#0f0f0f;border:1px solid rgba(255,255,255,.065);border-radius:9px;overflow:hidden}.surface.flush{display:block;min-height:0}
      .board{display:block;width:min(100%,360px,62vh);height:auto}aside{padding:4px 0}.label{font-size:9px;letter-spacing:.14em;color:#555;text-transform:uppercase}.score{font-size:35px;font-weight:400;letter-spacing:-1px;margin:4px 0 14px;font-variant-numeric:tabular-nums}.instructions{color:#777;line-height:1.65;font-size:11px;white-space:pre-line;margin:0 0 16px}.detail{color:#8faaf5;font-size:11px;line-height:1.75;white-space:pre-line}.controls{display:flex;gap:6px;flex-wrap:wrap;margin-top:18px}.controls button{height:30px;min-width:30px}
      .curtain{position:absolute;inset:0;z-index:3;display:grid;place-content:center;text-align:center;background:rgba(12,12,12,.88);backdrop-filter:blur(3px);animation:fadeIn .18s ease-out}.curtain strong{font-size:20px;font-weight:500}.curtain p{font-size:11px;color:#666;margin:8px 0 14px}.primary{border:0;background:#4f80f5!important;color:white!important;border-radius:6px;height:32px;padding:0 14px}
      dialog{border:1px solid rgba(255,255,255,.09);border-radius:9px;background:#111;color:#e4e4e4;padding:0;min-width:290px;box-shadow:0 24px 80px #000}dialog::backdrop{background:rgba(0,0,0,.66)}.modal-head{display:flex;align-items:center;padding:14px 15px;border-bottom:1px solid rgba(255,255,255,.06)}.modal-head strong{font-weight:500}.modal-head button{margin-left:auto}.modal-body{padding:10px 15px 16px}.setting{display:flex;align-items:center;justify-content:space-between;gap:20px;padding:10px 0;color:#aaa}.setting small{display:block;color:#555;margin-top:2px}.switch{width:32px;height:18px;padding:2px;border:0;border-radius:9px;background:#292929}.switch i{display:block;width:14px;height:14px;border-radius:50%;background:#777;transition:transform .15s}.switch.on{background:#315dbb}.switch.on i{background:white;transform:translateX(14px)}select{background:#191919;border:1px solid rgba(255,255,255,.08);border-radius:5px;padding:4px 7px}
      @keyframes fadeIn{from{opacity:0}to{opacity:1}}
      .mn{display:grid;grid-template-columns:minmax(0,1fr) 304px;width:100%;height:560px}.mn canvas{width:auto;height:auto}
      .mn-stage{position:relative;min-width:0;overflow:hidden;border-right:1px solid rgba(255,255,255,.06)}.mn .mn-scene{position:absolute;inset:0;cursor:pointer}
      .mn-hud{position:absolute;left:16px;top:14px;pointer-events:none}.mn-place{display:flex;align-items:center;gap:6px;font-size:10px;letter-spacing:.14em;text-transform:uppercase;color:rgba(255,255,255,.62)}.mn .mn-globe{width:18px;height:18px}
      .mn-amount{font-size:34px;letter-spacing:-1px;font-variant-numeric:tabular-nums;text-shadow:0 2px 14px rgba(0,0,0,.7)}.mn-rate{font-size:11px;color:#a9c0ff;text-shadow:0 1px 8px rgba(0,0,0,.7)}
      .mn-buffs{display:flex;gap:5px;margin-top:8px}.mn-buff{position:relative;display:inline-flex;align-items:center;gap:3px;padding:3px 7px 5px;border-radius:5px;background:rgba(255,207,74,.16);color:#ffd77a;font-size:10px;overflow:hidden}.mn-buff i{position:absolute;left:0;bottom:0;height:2px;width:100%;background:#ffcf4a;transform-origin:left}.mn-buff.frenzy{background:rgba(255,140,90,.16);color:#ffb08a}.mn-buff.frenzy i{background:#ff8c5a}
      .mn-heat{position:absolute;left:50%;bottom:16px;width:120px;margin-left:-60px;height:3px;border-radius:2px;background:rgba(255,255,255,.09);overflow:hidden}.mn-heat i{display:block;height:100%;background:linear-gradient(90deg,#4f80f5,#ffb36b);transform-origin:left;transform:scaleX(0)}.mn-heat.hot i{background:linear-gradient(90deg,#ffb36b,#fff1c7);box-shadow:0 0 8px #ffb36b}
      .mn-comet-hint{position:absolute;right:12px;top:12px;color:#ffcf4a;animation:mnPulse 1s infinite}
      .mn-side{position:relative;display:flex;flex-direction:column;min-width:0;min-height:0;background:#0d0d0d}.mn-tabs{display:flex;padding:8px;gap:4px;border-bottom:1px solid rgba(255,255,255,.05)}
      .mn-tabs button{position:relative;flex:1;height:32px;border:0;border-radius:6px;background:transparent;color:#5f5f5f;display:grid;place-items:center;transition:background .15s,color .15s}.mn-tabs button:hover{color:#bbb;background:#141414}.mn-tabs button.on{color:#e8e8e8;background:#1a1a1a}
      .mn-dot{position:absolute;top:6px;right:calc(50% - 13px);width:5px;height:5px;border-radius:50%;background:#4f80f5;opacity:0;transform:scale(.4);transition:.2s}.mn-tabs button.alert .mn-dot{opacity:1;transform:none;box-shadow:0 0 6px #4f80f5}
      .mn-pane{flex:1;min-height:0;overflow:auto;padding:10px;scrollbar-width:thin;scrollbar-color:#2a2a2a transparent}
      .mn-foot{display:flex;align-items:center;gap:8px;padding:8px 10px;border-top:1px solid rgba(255,255,255,.05);font-size:10px;color:#555}.mn-reboot{margin-left:auto;height:26px;display:inline-flex;align-items:center;gap:5px;padding:0 9px;border-radius:6px;border:1px solid rgba(182,156,255,.25);background:rgba(182,156,255,.08);color:#c9b8ff;font-size:11px}.mn-reboot:disabled{opacity:.35;cursor:default}.mn-reboot.armed{background:#5b3fc4;color:#fff}
      .mn-seg{display:flex;gap:2px;padding:2px;background:#131313;border-radius:6px;margin-bottom:8px}.mn-seg button{flex:1;height:22px;border:0;border-radius:4px;background:transparent;color:#666;font-size:10px}.mn-seg button.on{background:#232323;color:#ddd}
      .mn-list{display:grid;gap:4px}.mn-group{display:flex;align-items:center;gap:6px;margin:6px 2px 2px;font-size:9px;letter-spacing:.14em;text-transform:uppercase;color:#555}.mn .mn-group canvas{width:14px;height:14px}
      .mn-row{position:relative;display:flex;gap:4px}.mn-buy{position:relative;flex:1;min-width:0;display:grid;grid-template-columns:34px minmax(0,1fr) auto;align-items:center;gap:9px;padding:5px 9px 5px 5px;border-radius:7px;border:1px solid rgba(255,255,255,.05);background:#131313;text-align:left;overflow:hidden;transition:background .15s,border-color .15s}
      .mn-buy:before{content:'';position:absolute;left:0;bottom:0;height:2px;width:var(--share,0%);background:linear-gradient(90deg,#4f80f5,#7aa7ff);opacity:.75;transition:width .4s}.mn-buy:hover{background:#181818;border-color:rgba(79,128,245,.28)}
      .mn-row.poor .mn-buy{background:#0f0f0f}.mn-row.poor .mn-cost{color:#575757}.mn-row.poor .mn-buy canvas{opacity:.55}.mn-row.bump .mn-buy{animation:mnBump .28s ease-out}
      .mn .mn-buy canvas{width:34px;height:34px;border-radius:6px;background:radial-gradient(circle at 50% 40%,#1c2233,#121212)}.mn-name{min-width:0}.mn-name b{display:block;font-size:12px;font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
      .mn-pips{display:flex;gap:2px;margin-top:4px}.mn-pips i{width:7px;height:3px;border-radius:1px;background:#262626}.mn-pips i.on{background:#ffcf4a;box-shadow:0 0 4px rgba(255,207,74,.5)}
      .mn-meta{text-align:right}.mn-owned{display:block;font-size:16px;font-weight:400;color:#e8e8e8;font-variant-numeric:tabular-nums;min-height:18px}.mn-cost{font-size:10px;color:#8faaf5;font-variant-numeric:tabular-nums;white-space:nowrap}
      .mn-oc{width:46px;flex:none;border-radius:7px;border:1px solid rgba(255,207,74,.3);background:rgba(255,207,74,.08);color:#ffd77a;display:grid;place-items:center;align-content:center;gap:1px;padding:0}.mn-oc small{font-size:9px}.mn-oc:disabled{opacity:.4;cursor:default}.mn-oc:not(:disabled){animation:mnGlow 1.6s infinite}
      .mn-row.sealed .mn-buy{border-style:dashed;cursor:pointer;color:#555;background:transparent}.mn-lockglyph{width:34px;height:34px;display:grid;place-items:center;color:#444}
      .mn-hexhead{display:flex;align-items:center;justify-content:space-between;margin:0 2px 4px}.mn-shards{display:inline-flex;align-items:center;gap:5px;color:#c9b8ff;font-size:14px}.mn-shards b{font-weight:500}.mn-legend{display:flex;gap:5px}.mn-legend i{width:7px;height:7px;border-radius:2px;background:var(--c)}
      .mn-hex{width:100%;height:auto;display:block}.mn-hex g{cursor:pointer}.mn-hex .hx{fill:#111;stroke:#1f1f1f;stroke-width:1.1;transition:fill .25s,stroke .25s}
      .mn-hex g.owned .hx{fill:var(--c);stroke:var(--c)}.mn-hex g.ready .hx{fill:color-mix(in srgb,var(--c) 20%,#111);stroke:var(--c);animation:mnHex 1.4s ease-in-out infinite}.mn-hex g.open .hx{fill:#141414;stroke:color-mix(in srgb,var(--c) 45%,#1d1d1d)}
      .mn-hex g.sealed .hx{fill:#0c0c0c;stroke:#191919;stroke-dasharray:2 2}.mn-hex g:hover .hx{stroke:#fff}.mn-key{fill:#0c0c0c}.mn-hex g:not(.owned) .mn-key{fill:var(--c);opacity:.55}.mn-root{font:600 12px Outfit,sans-serif;fill:#0c0c0c;pointer-events:none}
      .mn-hex g[data-pop] .hx{animation:mnPop .45s ease-out;transform-box:fill-box;transform-origin:center}
      .mn-wrow{display:grid;grid-template-columns:44px minmax(0,1fr) auto;align-items:center;gap:10px;padding:8px;border-radius:8px;border:1px solid rgba(255,255,255,.05);background:#111;margin-bottom:5px}.mn .mn-wrow canvas{width:44px;height:44px}.mn-wrow b{font-size:12px;font-weight:500}.mn-wrow.current{border-color:rgba(79,128,245,.35);background:#111622}.mn-wrow.far{opacity:.42}.mn-wrow.done{opacity:.7}
      .mn-chips{display:flex;gap:4px;margin-top:4px}.mn-chips span{display:inline-flex;align-items:center;gap:2px;padding:1px 5px;border-radius:4px;background:#1a1a1a;color:#888;font-size:9px}
      .mn-bar{height:3px;border-radius:2px;background:#1f1f1f;margin-top:7px;overflow:hidden}.mn-bar i{display:block;height:100%;background:#4f80f5;transform-origin:left;transition:transform .2s}.mn-need{font-size:9px;color:#666;font-variant-numeric:tabular-nums}
      .mn-launch{width:34px;height:34px;border-radius:8px;border:0;background:#4f80f5;color:#fff;display:grid;place-items:center}.mn-launch:disabled{background:#1b1b1b;color:#444;cursor:default}.mn-launch:not(:disabled){animation:mnGlowBlue 1.6s infinite}.mn-here{color:#4f80f5}
      .mn-crate{display:grid;grid-template-columns:48px 1fr auto;align-items:center;gap:10px;padding:8px;border-radius:8px;background:#121212;border:1px solid rgba(255,255,255,.05);margin-bottom:8px}.mn .mn-crate canvas{width:48px;height:48px}.mn-crate b{display:block;font-size:13px;font-weight:500}.mn-crate small{font-size:9px;color:#555}.mn-open{height:30px;display:inline-flex;align-items:center;gap:5px}.mn-open:disabled{opacity:.35;cursor:default}
      .mn-vault{display:grid;gap:4px}.mn-vrow{display:flex;align-items:center;gap:6px;padding:4px 6px;border-radius:7px;background:#111}.mn .mn-vrow>canvas:first-child{width:18px;height:18px;margin-right:2px}.mn .mn-item{width:38px;height:38px;border-radius:6px;background:#0d0d0d}.mn .mn-item.found{background:#151a24}
      .mn-set{margin-left:auto;font-size:9px;color:#333}.mn-vrow.complete .mn-set{color:#ffcf4a}
      .mn-feathead{display:flex;align-items:baseline;justify-content:space-between;margin:0 2px 8px}.mn-feathead b{font-size:20px;font-weight:400}.mn-feathead small{font-size:11px;color:#555}.mn-feathead span{font-size:10px;color:#8faaf5}
      .mn-feats{display:grid;grid-template-columns:repeat(auto-fill,minmax(34px,1fr));gap:5px}.mn-feat{height:34px;display:grid;place-items:center;clip-path:polygon(25% 4%,75% 4%,100% 50%,75% 96%,25% 96%,0 50%);background:#151515;color:#333}.mn-feat.done{background:linear-gradient(160deg,#2a3f73,#1a2747);color:#ffcf4a}
      .mn-tip{position:absolute;z-index:5;width:170px;padding:8px 10px;border-radius:7px;background:#1a1a1a;border:1px solid rgba(255,255,255,.08);box-shadow:0 10px 30px rgba(0,0,0,.6);pointer-events:none;font-size:11px;animation:fadeIn .12s}.mn-tip b{display:block;font-weight:500;margin-bottom:2px}.mn-tip span{color:#999;display:block}.mn-tip small{display:block;margin-top:4px;color:#c9b8ff}
      @keyframes mnBump{0%{transform:scale(1)}40%{transform:scale(.97)}100%{transform:scale(1)}}@keyframes mnGlow{0%,100%{box-shadow:0 0 0 rgba(255,207,74,0)}50%{box-shadow:0 0 12px rgba(255,207,74,.28)}}@keyframes mnGlowBlue{0%,100%{box-shadow:0 0 0 rgba(79,128,245,0)}50%{box-shadow:0 0 14px rgba(79,128,245,.55)}}
      @keyframes mnHex{0%,100%{stroke-opacity:1}50%{stroke-opacity:.35}}@keyframes mnPop{0%{transform:scale(1)}40%{transform:scale(1.4)}100%{transform:scale(1)}}@keyframes mnPulse{0%,100%{opacity:1}50%{opacity:.3}}
      @media(max-width:820px){.cards{grid-template-columns:repeat(2,minmax(0,1fr))}.card{aspect-ratio:5/4}.game-layout{grid-template-columns:minmax(0,1fr) 180px}.mn{grid-template-columns:1fr;height:auto}.mn-stage{height:380px;border-right:0}.mn-side{height:440px}}
      @media(max-width:560px){#zro-play{padding:20px 16px}.cards{margin-top:18px}.game-layout{grid-template-columns:1fr}.surface{min-height:360px}aside{display:grid;grid-template-columns:1fr 1fr;gap:0 12px}.instructions{grid-column:2;grid-row:1/4}.controls{grid-column:1/3}.cards{gap:8px}.card{aspect-ratio:3/4}.card h2{font-size:16px}.card-text{padding:12px}footer{flex-direction:column}}
    `;
    document.head.append(style);
    const card = (id, title, text) => `<button class="card" data-game="${id}" aria-label="${title}"><canvas class="cover" data-cover="${id}" aria-hidden="true"></canvas><span class="card-text"><h2>${title}</h2><span class="card-stat" data-stat="${id}"></span><p>${text}</p></span></button>`;
    document.body.innerHTML = `<main id="zro-play"><header class="top"><button id="logo" aria-label="zro logo — drag and fling">zro</button></header>
      <section id="menu"><div class="cards">
        ${card('blocks','Blocks','Falling blocks with hold, next preview and combo scoring.')}
        ${card('factory','Cycle Miner','Mine six worlds, grow a hex tree and fill your vault.')}
        ${card('merge','Merge Drop','Drop and merge orbs, from pebble all the way to star.')}
        ${card('snake','Snake','Collect signals, grow your trail and weave through a faster grid.')}
      </div></section>
      <section id="arena" hidden><div class="toolbar"><button class="icon-button" id="back" title="Arcade" aria-label="Back to arcade">${icon('back')}</button><h1 id="game-title"></h1><button class="icon-button" id="game-settings" title="Game settings" aria-label="Game settings">${icon('settings')}</button><button class="icon-button" id="pause" title="Pause" aria-label="Pause">${icon('pause')}</button><button class="icon-button" id="restart" title="Restart" aria-label="Restart">${icon('reset')}</button></div>
        <div class="game-layout" id="layout"><div class="surface" id="surface"><div class="curtain" id="curtain" hidden><strong>Paused</strong><p>No game work is running.</p><button class="primary" id="resume">Resume</button></div></div><aside><div class="label" id="score-label">Score</div><div class="score" id="score">0</div><p class="instructions" id="instructions"></p><div class="detail" id="detail"></div><div class="controls" id="controls"></div></aside></div>
      </section><footer><span><i class="dot"></i>Runs locally · progress saved</span><span id="footnote">No game running</span></footer></main>
      <dialog id="settings-dialog"><div class="modal-head"><strong>Blocks settings</strong><button class="icon-button" id="close-settings" aria-label="Close settings">${icon('back')}</button></div><div class="modal-body"><div class="setting"><span>Ghost piece<small>Preview the landing position</small></span><button class="switch" data-setting="ghost" aria-label="Toggle ghost piece"><i></i></button></div><div class="setting"><span>Grid<small>Show subtle board guides</small></span><button class="switch" data-setting="grid" aria-label="Toggle board grid"><i></i></button></div><label class="setting"><span>Starting level<small>Applies to the next game</small></span><select id="start-level">${Array.from({length:10},(_,i)=>`<option>${i+1}</option>`).join('')}</select></label></div></dialog>`;

    const $ = id => document.getElementById(id), sessions = new Map();
    const settings = { blocks: { ghost: true, grid: true, startLevel: 1, highScore: 0, updatedAt: 0 } };
    const names = { blocks: 'Blocks', factory: 'Cycle Miner', merge: 'Merge Drop', snake: 'Snake' };
    const hints = {
      blocks: 'Arrow keys move and rotate.\nDown soft-drops · Space hard-drops.\nC / Shift holds a piece · P pauses.',
      factory: '',
      merge: 'Move to aim, click or Space to drop.\nTwo equal orbs merge into the next size.\nTwo stars vanish in a supernova.\nKeep the stack below the line.',
      snake: 'Arrows or WASD steer. Collect signals without hitting a wall or your trail. P pauses. Swipe to steer on touch.',
    };
    const SIZES = { blocks: [360, 520], merge: [360, 560], snake: [360, 360] };
    const JAR = { inset: 14, top: 14, danger: 98, dropY: 54 }, JAR_W = 360 - JAR.inset * 2;
    const PIECE = ['#5fd0ff', '#ffd166', '#b388ff', '#7ee0a8', '#ff7a7a', '#5b8def', '#ffa25f'];
    let kind = null, game = null, canvas = null, ctx = null, paused = false, silentPause = false, pausedAt = 0, LW = 360, LH = 520, dpr = 1;
    let raf = 0, last = 0, accumulator = 0, saveTimer = 0, aimDrag = null, clock = 0;
    let particles = [], texts = [], rings = [], trails = [], flashes = [], shake = 0, flashAll = 0;
    let logo = null, logoDrag = null, logoMoving = false, logoTime = 0, loadedDisk = false, restoredSession = false;
    const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const cloneData = value => JSON.parse(JSON.stringify(value, (key, v) => typeof v === 'function' ? undefined : v));
    const active = () => kind && !paused && !document.hidden;
    const fxActive = () => particles.length || texts.length || rings.length || trails.length || flashes.length || shake > 0 || flashAll > 0;
    const animated = () => logoMoving || (active() && game && (
      fxActive() || (!game.over && (kind === 'blocks' || kind === 'snake' || kind === 'factory' || (kind === 'merge' && (game.bodies.length && !game.sleeping))))));
    function wake() { if (!raf && animated()) raf = requestAnimationFrame(frame); }
    function stop() { if (raf) cancelAnimationFrame(raf); raf = 0; last = 0; accumulator = 0; }
    function message(payload) { try { window.chrome?.webview?.postMessage(JSON.stringify(payload)); } catch (_) {} }
    function snapshot(selected = kind) {
      if (kind && game) { game.updatedAt = Date.now(); sessions.set(kind, game); }
      if (sessions.has('factory')) sessions.get('factory').lastSaved = Date.now();
      return { version: 2, selected, settings: cloneData(settings), games: Object.fromEntries([...sessions].map(([k,v]) => [k, cloneData(v)])) };
    }
    function saveNow() { clearTimeout(saveTimer); saveTimer = 0; message({ type: 'zro-arcade-save', data: snapshot(null) }); }
    function saveSoon() { clearTimeout(saveTimer); saveTimer = setTimeout(saveNow, 600); }
    function note(text) { $('footnote').textContent = text; }
    const miner = window.__zroMinerUI({ icon, fmt, saveSoon, saveNow, note, active: () => active() && kind === 'factory' });

    function hydrate(type, data) {
      if (!data || typeof data !== 'object') return makeGame(type);
      let state = makeGame(type, data);
      if (type === 'factory' || type === 'snake' || type === 'merge') return state;
      for (const key of Object.keys(state)) if (typeof state[key] !== 'function' && Object.hasOwn(data,key)) state[key] = cloneData(data[key]);
      return state;
    }
    function applySave(saved, resume = false) {
      if (!saved || saved.version !== 2) return;
      const incomingSettings = saved.settings?.blocks;
      if (incomingSettings && Number(incomingSettings.updatedAt) >= settings.blocks.updatedAt) Object.assign(settings.blocks, incomingSettings);
      for (const type of Object.keys(names)) {
        const data = saved.games?.[type]; if (!data) continue;
        const current = sessions.get(type);
        if (!current || Number(data.updatedAt || 0) >= Number(current.updatedAt || 0)) sessions.set(type, hydrate(type, data));
      }
      if (resume && Object.hasOwn(names, saved.selected)) { restoredSession = true; select(saved.selected); setPaused(true); }
      updateCards();
    }
    window.__zroArcadeLoad = saved => { loadedDisk = true; applySave(saved, false); if (kind && sessions.get(kind) !== game && kind === 'factory') { game = sessions.get(kind); miner.setGame(game); } };
    window.__zroArcadeSave = () => snapshot(kind);
    window.__zroArcadeRestore = saved => applySave(saved, true);
    message({ type: 'zro-arcade-load' });

    function makeGame(type, data = {}) {
      if (type === 'blocks') return Object.assign(tetris(Math.random, settings.blocks), { fall: 0, updatedAt: Date.now() });
      if (type === 'factory') {
        const state = factory(data);
        if (Number(data?.v) === A.MINER_VERSION) state.offline((Date.now() - state.lastSaved) / 1000);
        state.updatedAt = Number(data.updatedAt) || Date.now(); return state;
      }
      if (type === 'merge') {
        const fresh = Number(data?.v) !== 3;
        const state = Object.assign({ v: 3, bodies: [], next: randomTier(), aim: 180, score: 0, best: 0, biggest: 0, cooldown: 0, danger: 0, settled: 0, sleeping: false, over: false, chain: 0, chainT: 0 },
          fresh ? { best: 0 } : data, { updatedAt: Number(data.updatedAt) || Date.now() });
        state.bodies = (fresh ? [] : state.bodies).map(b => ({ ...b, r: radius(b.level), pop: 1 })); return state;
      }
      const state = snake(data);
      state.updatedAt = Number(data.updatedAt)||Date.now(); return state;
    }
    function updateCards() {
      const set = (id, text) => { const el = document.querySelector(`[data-stat="${id}"]`); if (el) el.textContent = text; };
      set('blocks', settings.blocks.highScore ? `Best ${settings.blocks.highScore.toLocaleString()}` : 'Play');
      const m = sessions.get('factory'); set('factory', m && m.lifetime > 0 ? `${A.minerWorlds[m.world].name} · ${fmt(m.energy)}` : 'Play');
      const g = sessions.get('merge'); set('merge', g?.best ? `Best ${g.best.toLocaleString()}` : 'Play');
      const s = sessions.get('snake'); set('snake', s?.best ? `Best ${s.best}` : 'Play');
      queueMicrotask(drawCovers);
    }
    function stats() {
      if (!game || kind === 'factory') return;
      $('score').textContent = Math.floor(game.score).toLocaleString();
      if (kind === 'blocks') $('detail').textContent = `${game.lines} lines · level ${game.level()}\nBest ${settings.blocks.highScore.toLocaleString()}`;
      if (kind === 'merge') $('detail').textContent = `Best ${game.best.toLocaleString()}\nLargest · ${mergeTiers[game.biggest].name}`;
      if (kind === 'snake') $('detail').textContent = `Length ${game.body.length} · best ${game.best}\nSpeed ${Math.round(1/game.interval())} cells/s`;
    }
    function control(glyph, label, fn) {
      const b = document.createElement('button'); b.className='icon-button'; b.innerHTML=icon(glyph); b.title=label; b.setAttribute('aria-label',label);
      b.onclick=()=>{ if(active()&&!game.over){fn();stats();draw();saveSoon();wake();} }; $('controls').append(b);
    }
    function sizeCanvas(type) {
      [LW, LH] = SIZES[type]; dpr = Math.min(2, devicePixelRatio || 1);
      canvas.width = Math.round(LW * dpr); canvas.height = Math.round(LH * dpr);
      canvas.style.aspectRatio = `${LW} / ${LH}`; ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
    function select(type, fresh = false) {
      stop(); particles=[];texts=[];rings=[];trails=[];flashes=[];shake=0;flashAll=0;aimDrag=null; canvas?.remove(); miner.unmount();
      kind=type; paused=false; silentPause=false; game=fresh?makeGame(type):sessions.get(type)||makeGame(type); sessions.set(type,game);
      $('menu').hidden=true;$('arena').hidden=false;$('game-title').textContent=names[type];$('instructions').textContent=hints[type];
      $('score-label').textContent='Score'; $('layout').classList.toggle('full', type==='factory'); $('surface').classList.toggle('flush', type==='factory');
      $('curtain').hidden=true;$('pause').disabled=false;$('pause').innerHTML=icon('pause');$('pause').title='Pause';
      $('game-settings').hidden=type!=='blocks';$('controls').replaceChildren();note('Progress saves automatically');
      $('previews')?.remove();
      if(type==='blocks'||type==='merge') {
        const previews=document.createElement('div');previews.id='previews';
        previews.innerHTML=type==='blocks'?'<div class="label">Next</div><canvas id="next-piece" width="208" height="144"></canvas><div class="label">Hold · C / Shift</div><canvas id="hold-piece" width="208" height="144"></canvas>':'<div class="label">Next</div><canvas id="next-piece" width="208" height="144"></canvas>';
        $('controls').before(previews);
      }
      if(type==='factory'){canvas=ctx=null;miner.mount($('surface'),game);}
      else {
        canvas=document.createElement('canvas');canvas.className='board';canvas.setAttribute('aria-label',`${names[type]} game board`);$('surface').prepend(canvas);ctx=canvas.getContext('2d',{alpha:false});sizeCanvas(type);
        canvas.addEventListener('pointerdown',pointerDown);canvas.addEventListener('pointermove',pointerMove);canvas.addEventListener('pointerup',pointerUp);canvas.addEventListener('pointercancel',()=>aimDrag=null);
        if(type==='blocks'){control('left','Move left',()=>game.move(-1,0));control('rotate','Rotate',()=>game.rotate());control('right','Move right',()=>game.move(1,0));control('down','Soft drop',softDrop);control('drop','Hard drop',hardDrop);control('hold','Hold (C / Shift)',()=>{game.hold();if(game.over)finish('Game over');});}
        if(type==='merge'){control('left','Aim left',()=>game.aim=clampAim(game.aim-18));control('drop','Drop orb',dropOrb);control('right','Aim right',()=>game.aim=clampAim(game.aim+18));}
        if(type==='snake'){control('left','Left',()=>game.turn(-1,0));control('rotate','Up',()=>game.turn(0,-1));control('down','Down',()=>game.turn(0,1));control('right','Right',()=>game.turn(1,0));}
      }
      stats();draw();wake();saveSoon();
    }
    function finish(title,text='Your progress is saved.') {game.over=true;stats();$('curtain').hidden=false;$('curtain').querySelector('strong').textContent=title;$('curtain').querySelector('p').textContent=text;$('resume').textContent='Play again';$('pause').disabled=true;saveNow();wake();}
    function setPaused(value, silent = false){
      if(!kind||game.over)return;
      if(!value&&paused&&kind==='factory'&&pausedAt)miner.resumeAfter((Date.now()-pausedAt)/1000);
      paused=value;silentPause=value&&silent;pausedAt=value?Date.now():0;stop();aimDrag=null;
      $('curtain').hidden=!value||silent;$('curtain').querySelector('strong').textContent='Paused';$('curtain').querySelector('p').textContent='No game work is running.';$('resume').textContent='Resume';$('pause').innerHTML=icon(value?'play':'pause');$('pause').title=value?'Resume':'Pause';
      if(!value)wake();
    }
    function leave(){stop();saveNow();canvas?.remove();miner.unmount();canvas=ctx=null;kind=game=null;$('arena').hidden=true;$('menu').hidden=false;$('layout').classList.remove('full');$('surface').classList.remove('flush');note('No game running');updateCards();}

    // ---- Blocks ---------------------------------------------------------
    const cellSprites = new Map();
    function cellSprite(color, size) {
      const key = color + size + dpr; if (cellSprites.has(key)) return cellSprites.get(key);
      const cv = document.createElement('canvas'); cv.width = cv.height = Math.ceil(size * dpr); const c = cv.getContext('2d'); c.scale(dpr, dpr);
      const g = c.createLinearGradient(0, 0, 0, size); g.addColorStop(0, shadeHex(color, .28)); g.addColorStop(1, shadeHex(color, -.18));
      c.fillStyle = g; c.beginPath(); c.roundRect(1, 1, size - 2, size - 2, 4); c.fill();
      c.fillStyle = 'rgba(255,255,255,.28)'; c.fillRect(4, 3, size - 8, 2);
      c.strokeStyle = 'rgba(0,0,0,.25)'; c.lineWidth = 1; c.beginPath(); c.roundRect(1.5, 1.5, size - 3, size - 3, 4); c.stroke();
      cellSprites.set(key, cv); return cv;
    }
    function shadeHex(hex, t) { const n = parseInt(hex.slice(1), 16), ch = [n >> 16 & 255, n >> 8 & 255, n & 255].map(v => Math.round(t > 0 ? v + (255 - v) * t : v * (1 + t))); return `rgb(${ch.join(',')})`; }
    function withClears(fn) {
      const before = game.board.map(r => r.slice()), level = game.level();
      const rows = fn();
      if (rows && game.lastClear) {
        const off = 50, size = 26;
        for (const y of game.lastClear.rows) {
          flashes.push({ x: off, y: y * size, w: 260, h: size, life: .32, max: .32 });
          if (!reducedMotion) for (let x = 0; x < 10; x++) burst(off + x * size + 13, y * size + 13, 3, PIECE[(before[y][x] || 1) - 1], 140);
        }
        const label = ['', '', 'Double', 'Triple', 'Quad'][rows] || '';
        if (label) float(180, game.lastClear.rows[0] * 26 - 6, label, '#ffffff', 20);
        if (game.lastClear.combo > 0) float(180, game.lastClear.rows[0] * 26 + 18, `Combo ×${game.lastClear.combo + 1}`, '#ffd166', 14);
        if (rows >= 4) { shake = .3; flashAll = .25; }
        if (game.level() > level) { float(180, 240, `Level ${game.level()}`, '#7aa7ff', 24); rings.push({ x: 180, y: 260, r: 20, vr: 380, life: .7, max: .7, color: '#7aa7ff' }); }
      }
      settings.blocks.highScore=Math.max(settings.blocks.highScore,game.score);settings.blocks.updatedAt=Date.now();if(game.over)finish('Game over');
      return rows;
    }
    function lockFlash() { const p = game.piece; p.matrix.forEach((row, y) => row.forEach((v, x) => { if (v) flashes.push({ x: 50 + (p.x + x) * 26, y: (p.y + y) * 26, w: 26, h: 26, life: .16, max: .16 }); })); }
    function softDrop(){if(!game.move(0,1)){lockFlash();withClears(()=>game.lock());}else game.score++;game.fall=0;}
    function hardDrop(){
      const p = game.piece, startY = p.y, color = PIECE[p.type - 1]; let gy = p.y; while (game.fits(p.matrix, p.x, gy + 1)) gy++;
      if (!reducedMotion && gy > startY) {
        const cols = new Map(); p.matrix.forEach((row, y) => row.forEach((v, x) => { if (v) cols.set(x, Math.min(cols.get(x) ?? 99, y)); }));
        for (const [x, top] of cols) trails.push({ x: 50 + (p.x + x) * 26 + 3, y0: (startY + top) * 26, y1: (gy + top) * 26, w: 20, color, life: .22, max: .22 });
        shake = Math.max(shake, .12);
      }
      game.piece.y = gy; lockFlash(); game.piece.y = startY;
      withClears(()=>game.drop());game.fall=0;
    }

    // ---- Merge Drop -----------------------------------------------------
    const radius = level => mergeRadius(level, JAR_W);
    const randomTier = () => Math.floor(Math.random() * 5);
    const clampAim = x => clamp(x, JAR.inset + radius(game.next), LW - JAR.inset - radius(game.next));
    function dropOrb(){
      if(game.cooldown>0||game.over)return;
      if(game.bodies.length>=70){finish('Jar full');return;}
      const r=radius(game.next);game.bodies.push({x:clampAim(game.aim),y:JAR.dropY,r,vx:0,vy:0,level:game.next,age:0,pop:1});
      game.next=randomTier();game.cooldown=.4;game.sleeping=false;game.settled=0;saveSoon();
    }
    function landing(x, r) {
      let y = LH - JAR.inset - r;
      for (const b of game.bodies) { const dx = Math.abs(b.x - x), rr = b.r + r; if (dx < rr) y = Math.min(y, b.y - Math.sqrt(rr * rr - dx * dx)); }
      return Math.max(JAR.dropY, y);
    }
    function mergeStep(dt) {
      game.cooldown=Math.max(0,game.cooldown-dt);game.chainT=Math.max(0,game.chainT-dt);if(!game.chainT)game.chain=0;
      for(const b of game.bodies){b.age+=dt;b.px=b.x;b.py=b.y;if(b.pop<1)b.pop=Math.min(1,b.pop+dt*4);}
      const removed=new Set(),add=[];
      physics(game.bodies,dt,LW,LH,980,.06,(a,b)=>{
        if(a.level!==b.level||removed.has(a)||removed.has(b))return;
        removed.add(a);removed.add(b);const x=(a.x+b.x)/2,y=(a.y+b.y)/2,top=a.level>=mergeTiers.length-1;
        game.chain++;game.chainT=1;
        const gained=top?mergePoints(a.level)*2:mergePoints(a.level+1);game.score+=gained;game.best=Math.max(game.best,game.score);
        if(!top){const level=a.level+1;add.push({x,y,vx:(a.vx+b.vx)/2,vy:Math.min(0,(a.vy+b.vy)/2)-30,r:radius(level),level,age:0,pop:0});game.biggest=Math.max(game.biggest,level);}
        const col=mergeTiers[Math.min(a.level+1,mergeTiers.length-1)].color;
        if(!reducedMotion){burst(x,y,8+a.level*2,col,120+a.level*18);rings.push({x,y,r:a.r*.6,vr:160+a.level*30,life:.45,max:.45,color:col});}
        float(x,y-a.r,'+'+gained,'#ffffff',13+Math.min(10,a.level));
        if(game.chain>=2)float(x,y-a.r-20,`Chain ×${game.chain}`,'#ffd166',13);
        if(top){float(x,y,'Supernova','#eef1ff',22);flashAll=.4;shake=.35;}else if(a.level>=6){shake=Math.max(shake,.08+a.level*.02);}
      },JAR.inset,.45,4);
      if(removed.size){game.bodies=game.bodies.filter(b=>!removed.has(b)).concat(add);stats();saveSoon();}
      const danger=game.bodies.some(b=>b.age>1.2&&b.y-b.r<JAR.danger);game.danger=danger?game.danger+dt:Math.max(0,game.danger-dt*2);if(game.danger>2){finish('Jar full');return;}
      // Settle on real movement: wedged bodies can carry velocity they never act on.
      const moved=game.bodies.reduce((m,b)=>Math.max(m,b.age>1.2&&b.px!==undefined?Math.hypot(b.x-b.px,b.y-b.py)/dt:Infinity),0);
      game.settled=!danger&&moved<12?game.settled+dt:0;game.calm=!danger&&moved<30?(game.calm||0)+dt:0;
      if(game.settled>.5||game.calm>2){game.sleeping=true;game.calm=0;for(const b of game.bodies)b.vx=b.vy=0;saveNow();}
    }
    function drawOrb(x, y, r, level, alpha = 1, pop = 1) {
      const tier = mergeTiers[level], col = tier.color, s = pop < 1 ? 1 + Math.sin(pop * Math.PI) * .22 - (1 - pop) * .25 : 1, R = r * s;
      ctx.save(); ctx.globalAlpha = alpha;
      if (level === 10) { const g = ctx.createRadialGradient(x, y, R * .6, x, y, R * 1.45); g.addColorStop(0, 'rgba(238,241,255,.35)'); g.addColorStop(1, 'rgba(238,241,255,0)'); ctx.fillStyle = g; ctx.beginPath(); ctx.arc(x, y, R * (1.45 + Math.sin(clock * 3) * .04), 0, TAU); ctx.fill(); }
      if (level === 8) { ctx.strokeStyle = shadeHex(col, .35); ctx.lineWidth = R * .14; ctx.globalAlpha = alpha * .8; ctx.beginPath(); ctx.ellipse(x, y, R * 1.45, R * .38, -.35, Math.PI, TAU); ctx.stroke(); ctx.globalAlpha = alpha; }
      const g = ctx.createRadialGradient(x - R * .35, y - R * .4, R * .08, x, y, R);
      g.addColorStop(0, shadeHex(col, .5)); g.addColorStop(.55, col); g.addColorStop(1, shadeHex(col, -.4));
      ctx.fillStyle = g; ctx.beginPath(); ctx.arc(x, y, R, 0, TAU); ctx.fill();
      ctx.save(); ctx.beginPath(); ctx.arc(x, y, R, 0, TAU); ctx.clip();
      if (level >= 3 && level <= 5) { ctx.fillStyle = 'rgba(0,0,0,.16)'; ctx.beginPath(); ctx.ellipse(x + R * .2, y + R * .25, R * .9, R * .28, -.5, 0, TAU); ctx.fill(); ctx.fillStyle = 'rgba(255,255,255,.12)'; ctx.beginPath(); ctx.arc(x - R * .3, y + R * .35, R * .22, 0, TAU); ctx.fill(); }
      if (level === 6 || level === 7 || level === 8) for (let i = -2; i <= 2; i++) { ctx.fillStyle = i % 2 ? 'rgba(255,255,255,.12)' : 'rgba(0,0,0,.12)'; ctx.fillRect(x - R, y + i * R * .34 - R * .1, R * 2, R * .2); }
      if (level === 9) { ctx.strokeStyle = 'rgba(255,255,255,.22)'; ctx.lineWidth = R * .08; for (let i = 0; i < 3; i++) { ctx.beginPath(); ctx.arc(x, y, R * (.3 + i * .22), clock * .5 + i * 2, clock * .5 + i * 2 + 2.4); ctx.stroke(); } }
      if (level === 10) { const c = ctx.createRadialGradient(x, y, 0, x, y, R); c.addColorStop(0, 'rgba(255,255,255,.95)'); c.addColorStop(1, 'rgba(255,255,255,0)'); ctx.fillStyle = c; ctx.fillRect(x - R, y - R, R * 2, R * 2); }
      ctx.restore();
      if (level === 8) { ctx.strokeStyle = shadeHex(col, .35); ctx.lineWidth = R * .14; ctx.globalAlpha = alpha * .9; ctx.beginPath(); ctx.ellipse(x, y, R * 1.45, R * .38, -.35, 0, Math.PI); ctx.stroke(); ctx.globalAlpha = alpha; }
      ctx.fillStyle = 'rgba(255,255,255,.55)'; ctx.beginPath(); ctx.ellipse(x - R * .36, y - R * .42, R * .26, R * .15, -.6, 0, TAU); ctx.fill();
      ctx.strokeStyle = 'rgba(0,0,0,.35)'; ctx.lineWidth = 1.2; ctx.beginPath(); ctx.arc(x, y, R - .6, 0, TAU); ctx.stroke();
      ctx.restore();
    }

    // ---- Menu cover art ---------------------------------------------------
    // Each card is a still drawn from the game's own renderers, sized to the
    // card. Drawn on demand (menu shown, resize, save loaded), never animated.
    const coverRand = seed => () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
    const coverFns = {
      blocks(c, w, h) {
        const bg = c.createLinearGradient(0, 0, 0, h); bg.addColorStop(0, '#0f1628'); bg.addColorStop(1, '#07090e'); c.fillStyle = bg; c.fillRect(0, 0, w, h);
        const cs = Math.min(w / 10, h / 12.5), cols = Math.ceil(w / cs) + 1, rows = Math.ceil(h / cs) + 1, ox = (w - 10 * cs) / 2;
        c.strokeStyle = 'rgba(120,150,220,.07)'; c.lineWidth = 1; c.beginPath();
        for (let x = -1; x <= cols; x++) { c.moveTo(ox + x * cs + .5, 0); c.lineTo(ox + x * cs + .5, h); }
        for (let y = 0; y <= rows; y++) { c.moveTo(0, h - y * cs + .5); c.lineTo(w, h - y * cs + .5); } c.stroke();
        const cell = (gx, gy, color, a = 1) => {
          const x = ox + gx * cs, y = h - (gy + 1) * cs, g = c.createLinearGradient(0, y, 0, y + cs);
          g.addColorStop(0, shadeHex(color, .3)); g.addColorStop(1, shadeHex(color, -.2));
          c.globalAlpha = a; c.fillStyle = g; c.beginPath(); c.roundRect(x + 1.5, y + 1.5, cs - 3, cs - 3, cs * .16); c.fill();
          c.fillStyle = 'rgba(255,255,255,.3)'; c.fillRect(x + cs * .18, y + cs * .12, cs * .64, Math.max(1.5, cs * .07)); c.globalAlpha = 1;
        };
        // A settled stack with one clean gap, a clearing row and a piece on its way down.
        const stack = ['0115533 26', '0445533266', '1442222 66', '1144 30066', '3333 00556', '6611 22055'];
        stack.forEach((row, r) => [...row].forEach((ch, x) => { if (ch !== ' ') cell(x, stack.length - 1 - r, PIECE[+ch]); }));
        const glow = c.createLinearGradient(0, h - 3 * cs, 0, h - 2 * cs); glow.addColorStop(0, 'rgba(255,255,255,0)'); glow.addColorStop(.5, 'rgba(255,255,255,.3)'); glow.addColorStop(1, 'rgba(255,255,255,0)');
        c.fillStyle = glow; c.fillRect(0, h - 3 * cs - cs * .3, w, cs * 1.6);
        const r = coverRand(7); for (let i = 0; i < 26; i++) { c.fillStyle = PIECE[i % 7]; c.globalAlpha = .4 + r() * .5; c.beginPath(); c.arc(r() * w, h - 2.5 * cs + (r() - .5) * cs * 2.2, 1 + r() * 2.4, 0, TAU); c.fill(); } c.globalAlpha = 1;
        const T = [[1, 0], [2, 0], [3, 0], [2, 1]].map(([x, y]) => [x + 2, y]);
        for (const [x, y] of T) { const gx = ox + x * cs, gy = h - (7.3 - y) * cs; c.strokeStyle = PIECE[2]; c.globalAlpha = .5; c.lineWidth = 1.5; c.beginPath(); c.roundRect(gx + 3, h - (stack.length + 2 - y) * cs + 3, cs - 6, cs - 6, cs * .14); c.stroke(); c.globalAlpha = 1; void gy; }
        const trail = c.createLinearGradient(0, h * .08, 0, h * .4); trail.addColorStop(0, 'rgba(179,136,255,0)'); trail.addColorStop(1, 'rgba(179,136,255,.22)');
        c.fillStyle = trail; c.fillRect(ox + 3 * cs, h * .08, cs * 3, h * .32);
        for (const [x, y] of T) cell(x, Math.floor(h / cs) - 3 - y, PIECE[2]);
      },
      factory(c, w, h) {
        const draw = window.__zroMinerDraw, m = sessions.get('factory'), wi = clamp(m?.world | 0, 0, A.minerWorlds.length - 1), W = A.minerWorlds[wi];
        const sky = c.createLinearGradient(0, 0, 0, h); sky.addColorStop(0, W.sky[0]); sky.addColorStop(1, W.sky[1]); c.fillStyle = sky; c.fillRect(0, 0, w, h);
        const r = coverRand(11 + wi); for (let i = 0; i < 70; i++) { c.fillStyle = `rgba(255,255,255,${(.15 + r() * .6).toFixed(2)})`; const s = r() < .1 ? 2 : 1.2; c.fillRect(r() * w, r() * h * .8, s, s); }
        const next = A.minerWorlds[wi + 1];
        if (next) draw.drawPlanet(c, next, wi + 1, w * .8, h * .14, w * .085, 0, true);
        const cx = w / 2, cy = h * .44, R = w * .15;
        // Comet streak.
        const tail = c.createLinearGradient(w * .12, h * .1, w * .34, h * .2); tail.addColorStop(0, 'rgba(255,214,102,0)'); tail.addColorStop(1, 'rgba(255,214,102,.8)');
        c.strokeStyle = tail; c.lineWidth = 3; c.lineCap = 'round'; c.beginPath(); c.moveTo(w * .12, h * .1); c.lineTo(w * .34, h * .2); c.stroke(); c.lineCap = 'butt';
        c.fillStyle = '#fff3c4'; c.beginPath(); c.arc(w * .34, h * .2, 3, 0, TAU); c.fill();
        const G = w * 1.3, gy = h + G * .74, gg = c.createRadialGradient(cx, gy - G * .3, G * .2, cx, gy, G);
        gg.addColorStop(0, W.ground[0]); gg.addColorStop(1, W.ground[1]); c.fillStyle = gg; c.beginPath(); c.arc(cx, gy, G, 0, TAU); c.fill();
        c.strokeStyle = `rgba(255,255,255,.18)`; c.lineWidth = 1.2; c.beginPath(); c.arc(cx, gy, G, Math.PI * 1.2, Math.PI * 1.8); c.stroke();
        const halo = c.createRadialGradient(cx, cy, R * .2, cx, cy, R * 3); halo.addColorStop(0, W.glow + 'aa'); halo.addColorStop(1, W.glow + '00');
        c.fillStyle = halo; c.beginPath(); c.arc(cx, cy, R * 3, 0, TAU); c.fill();
        const units = []; for (let j = 0; j < 3; j++) for (let k = 0; k < 5 + j; k++) { const a = k / (5 + j) * TAU + j; units.push({ j, x: cx + Math.cos(a) * R * (1.8 + j * .42), y: cy + Math.sin(a) * R * (1.8 + j * .42) * .36, z: Math.sin(a) }); }
        units.sort((a, b) => a.z - b.z);
        c.strokeStyle = 'rgba(255,255,255,.08)'; c.lineWidth = 1; for (let j = 0; j < 3; j++) { c.beginPath(); c.ellipse(cx, cy, R * (1.8 + j * .42), R * (1.8 + j * .42) * .36, 0, 0, TAU); c.stroke(); }
        for (const u of units) if (u.z < 0) draw.drawUnit(c, u.j, u.x, u.y, w * .026, W.ore, u.x * .03, .6 + .4 * (1 + u.z));
        const spin = .35, dark = shadeHex(W.ore, -.62), light = shadeHex(W.ore, .5), v = k => [cx + Math.cos(spin + k * Math.PI / 3) * R, cy + Math.sin(spin + k * Math.PI / 3) * R];
        for (let k = 0; k < 6; k++) {
          const mid = spin + (k + .5) * Math.PI / 3, lit = clamp(.5 + .5 * (-Math.cos(mid) * .6 - Math.sin(mid) * .8), 0, 1), [ax, ay] = v(k), [bx, by] = v(k + 1);
          const f = c.createLinearGradient(ax, ay, bx, by); f.addColorStop(0, lit > .5 ? light : dark); f.addColorStop(1, lit > .25 ? W.ore : dark);
          c.fillStyle = f; c.globalAlpha = .55 + lit * .45; c.beginPath(); c.moveTo(cx, cy); c.lineTo(ax, ay); c.lineTo(bx, by); c.closePath(); c.fill(); c.globalAlpha = 1;
        }
        c.strokeStyle = 'rgba(255,255,255,.35)'; c.lineWidth = 1; c.beginPath(); for (let k = 0; k < 6; k++) { const [ax, ay] = v(k); c.moveTo(cx, cy); c.lineTo(ax, ay); } c.stroke();
        c.strokeStyle = W.ore; c.lineWidth = 1.5; c.beginPath(); for (let k = 0; k <= 6; k++) { const [ax, ay] = v(k); k ? c.lineTo(ax, ay) : c.moveTo(ax, ay); } c.stroke();
        for (const u of units) if (u.z >= 0) draw.drawUnit(c, u.j, u.x, u.y, w * .026, W.ore, u.x * .03, 1);
      },
      merge(c, w, h) {
        const bg = c.createLinearGradient(0, 0, 0, h); bg.addColorStop(0, '#121527'); bg.addColorStop(1, '#0a0b12'); c.fillStyle = bg; c.fillRect(0, 0, w, h);
        const r = coverRand(5); for (let i = 0; i < 40; i++) { c.fillStyle = `rgba(200,210,255,${(.1 + r() * .35).toFixed(2)})`; c.fillRect(r() * w, r() * h * .6, 1.3, 1.3); }
        // Settle a small pile with the real solver so the stack looks physical.
        const jw = w * .96, tiers = [8, 6, 7, 5, 4, 5, 3, 2, 3, 1, 2, 0, 1, 0, 4, 2], bodies = [];
        for (const lv of tiers) {
          bodies.push({ x: w * (.15 + r() * .7), y: mergeRadius(lv, jw) + 4, vx: 0, vy: 0, r: mergeRadius(lv, jw), level: lv });
          for (let i = 0; i < 70; i++) physics(bodies, 1 / 120, w, h, 980, .06, null, 0, .45, 4);
        }
        for (let i = 0; i < 360; i++) physics(bodies, 1 / 120, w, h, 980, .06, null, 0, .45, 4);
        const save = ctx; ctx = c;
        const aim = w * .62, top = mergeRadius(4, jw) + h * .07;
        c.setLineDash([2, 6]); c.strokeStyle = 'rgba(255,255,255,.22)'; c.lineWidth = 1.2; c.beginPath(); c.moveTo(aim, top); c.lineTo(aim, h * .5); c.stroke(); c.setLineDash([]);
        for (const b of bodies) drawOrb(b.x, b.y, b.r, b.level, 1, 1);
        drawOrb(aim, top, mergeRadius(4, jw), 4, .95, 1);
        ctx = save;
      },
      snake(c, w, h) {
        const bg = c.createLinearGradient(0, 0, 0, h); bg.addColorStop(0, '#0c141a'); bg.addColorStop(1, '#070a0d'); c.fillStyle = bg; c.fillRect(0, 0, w, h);
        const cs = Math.min(w, h) / 9, ox = (w - 9 * cs) / 2, oy = (h - 9 * cs) / 2 - cs * .6, at = (x, y) => [ox + x * cs + cs / 2, oy + y * cs + cs / 2];
        c.fillStyle = 'rgba(128,206,190,.1)'; for (let y = -2; y < h / cs + 2; y++) for (let x = -2; x < w / cs + 2; x++) { const [px, py] = at(x, y); if (px > 0 && px < w && py > 0 && py < h) c.fillRect(px - 1, py - 1, 2, 2); }
        const path = [[1, 7], [2, 7], [3, 7], [4, 7], [5, 7], [6, 7], [7, 7], [7, 6], [7, 5], [6, 5], [5, 5], [4, 5], [3, 5], [2, 5], [1, 5], [1, 4], [1, 3], [2, 3], [3, 3], [4, 3], [5, 3]];
        const pts = path.map(([x, y]) => at(x, y)), [fx, fy] = at(7, 3);
        c.lineCap = 'round'; c.lineJoin = 'round';
        for (let i = 1; i < pts.length; i++) { const t = i / (pts.length - 1); c.strokeStyle = `rgb(${Math.round(60 + t * 60)},${Math.round(100 + t * 60)},${Math.round(165 + t * 90)})`; c.lineWidth = cs * (.5 + t * .26); c.beginPath(); c.moveTo(...pts[i - 1]); c.lineTo(...pts[i]); c.stroke(); }
        const [hx, hy] = pts.at(-1); c.fillStyle = '#c4d6ff'; c.beginPath(); c.arc(hx, hy, cs * .42, 0, TAU); c.fill();
        c.fillStyle = '#0c0c0c'; for (const k of [-1, 1]) { c.beginPath(); c.arc(hx + cs * .14, hy + k * cs * .17, cs * .08, 0, TAU); c.fill(); }
        c.lineCap = 'butt'; c.lineJoin = 'miter';
        const food = c.createRadialGradient(fx, fy, 0, fx, fy, cs * 1.2); food.addColorStop(0, 'rgba(128,206,190,.7)'); food.addColorStop(1, 'rgba(128,206,190,0)');
        c.fillStyle = food; c.beginPath(); c.arc(fx, fy, cs * 1.2, 0, TAU); c.fill();
        c.fillStyle = '#9ff0dc'; c.beginPath(); c.arc(fx, fy, cs * .2, 0, TAU); c.fill();
        c.strokeStyle = 'rgba(159,240,220,.35)'; c.lineWidth = 1.2; c.beginPath(); c.arc(fx, fy, cs * .5, 0, TAU); c.stroke();
      },
    };
    let coverObserver = null;
    function drawCovers() {
      if ($('menu').hidden) return;
      const scale = Math.min(2, devicePixelRatio || 1);
      document.querySelectorAll('[data-cover]').forEach(cv => {
        const box = cv.getBoundingClientRect(); if (box.width < 10 || box.height < 10) return;
        const c = cv.getContext('2d'); cv.width = Math.round(box.width * scale); cv.height = Math.round(box.height * scale);
        c.setTransform(scale, 0, 0, scale, 0, 0);
        try { coverFns[cv.dataset.cover](c, box.width, box.height); } catch (_) {}
      });
      if (!coverObserver) { let last = ''; coverObserver = new ResizeObserver(() => { const k = $('menu').hidden ? '' : document.querySelector('.cards').clientWidth; if (k && k !== last) { last = k; drawCovers(); } }); coverObserver.observe(document.querySelector('.cards')); }
    }

    // ---- Shared effects -------------------------------------------------
    function burst(x,y,count,color='#7095f1',speed=120){for(let i=0;i<count&&particles.length<200;i++){const a=Math.random()*TAU,s=speed*(.3+Math.random()*.9);particles.push({x,y,vx:Math.cos(a)*s,vy:Math.sin(a)*s-speed*.3,life:.45+Math.random()*.35,max:.8,size:1.5+Math.random()*2.5,color});}}
    function float(x,y,text,color='#fff',size=14){if(texts.length>16)texts.shift();texts.push({x,y,text,color,size,life:1});}
    function stepFx(dt){
      for(const p of particles){p.x+=p.vx*dt;p.y+=p.vy*dt;p.vy+=320*dt;p.vx*=Math.exp(-1.2*dt);p.life-=dt;}particles=particles.filter(p=>p.life>0);
      for(const t of texts){t.y-=40*dt;t.life-=dt*1.1;}texts=texts.filter(t=>t.life>0);
      for(const r of rings){r.r+=r.vr*dt;r.life-=dt;}rings=rings.filter(r=>r.life>0);
      for(const t of trails)t.life-=dt;trails=trails.filter(t=>t.life>0);
      for(const f of flashes)f.life-=dt;flashes=flashes.filter(f=>f.life>0);
      shake=Math.max(0,shake-dt);flashAll=Math.max(0,flashAll-dt);
    }
    function drawFx(){
      for(const t of trails){const k=t.life/t.max,g=ctx.createLinearGradient(0,t.y0,0,t.y1+26);g.addColorStop(0,'rgba(255,255,255,0)');g.addColorStop(1,t.color);ctx.globalAlpha=k*.55;ctx.fillStyle=g;ctx.fillRect(t.x,t.y0,t.w,t.y1-t.y0+26);}
      for(const f of flashes){const k=f.life/f.max,grow=(1-k)*8;ctx.globalAlpha=k*.85;ctx.fillStyle='#ffffff';ctx.fillRect(f.x-grow,f.y+f.h*(1-k)*.25,f.w+grow*2,f.h*(.5+k*.5));}
      for(const r of rings){ctx.globalAlpha=Math.max(0,r.life/r.max)*.8;ctx.strokeStyle=r.color;ctx.lineWidth=2.5;ctx.beginPath();ctx.arc(r.x,r.y,r.r,0,TAU);ctx.stroke();}
      for(const p of particles){ctx.globalAlpha=clamp(p.life/p.max*1.4,0,1);ctx.fillStyle=p.color;ctx.beginPath();ctx.arc(p.x,p.y,p.size,0,TAU);ctx.fill();}
      ctx.textAlign='center';ctx.textBaseline='middle';
      for(const t of texts){ctx.globalAlpha=clamp(t.life*1.5,0,1);ctx.font=`600 ${t.size}px Outfit,sans-serif`;ctx.fillStyle='rgba(0,0,0,.5)';ctx.fillText(t.text,t.x+1,t.y+1.5);ctx.fillStyle=t.color;ctx.fillText(t.text,t.x,t.y);}
      ctx.globalAlpha=1;
      if(flashAll>0){ctx.fillStyle=`rgba(255,255,255,${(flashAll*.5).toFixed(3)})`;ctx.fillRect(0,0,LW,LH);}
    }

    function point(e){const r=canvas.getBoundingClientRect();return{x:(e.clientX-r.left)*LW/r.width,y:(e.clientY-r.top)*LH/r.height};}
    function pointerDown(e){if(!active()||game.over||e.button!==0)return;const p=point(e);if(kind==='merge'){game.aim=clampAim(p.x);dropOrb();}else if(kind==='snake'){aimDrag={x:p.x,y:p.y};canvas.setPointerCapture(e.pointerId);}draw();wake();}
    function pointerMove(e){if(!active()||game.over)return;const p=point(e);if(kind==='merge')game.aim=clampAim(p.x);if(!raf)draw();}
    function pointerUp(e){if(kind==='snake'&&aimDrag){const p=point(e),dx=p.x-aimDrag.x,dy=p.y-aimDrag.y;if(Math.hypot(dx,dy)>12)game.turn(Math.abs(dx)>Math.abs(dy)?Math.sign(dx):0,Math.abs(dy)>=Math.abs(dx)?Math.sign(dy):0);aimDrag=null;}}

    function update(dt){
      clock+=dt;
      if(kind==='factory'){miner.update(dt);return;}
      if(!game.over){
        if(kind==='blocks'){game.fall+=dt;const interval=Math.max(.075,.8-(game.level()-1)*.065);if(game.fall>=interval){game.fall=0;if(!game.move(0,1)){lockFlash();withClears(()=>game.lock());}}}
        if(kind==='merge')mergeStep(dt);
        if(kind==='snake'){const r=game.step(dt);if(r==='eat'){const h=game.body[0];if(!reducedMotion){burst(18.5+h.x*17,18.5+h.y*17,12,'#80cebe',110);rings.push({x:18.5+h.x*17,y:18.5+h.y*17,r:6,vr:90,life:.35,max:.35,color:'#80cebe'});}float(18.5+h.x*17,8+h.y*17,'+1','#bff3e7',12);stats();saveSoon();}if(game.over){shake=.35;flashAll=.2;finish('Game over');}}
      }
      stepFx(dt);
    }
    function draw(){
      if(kind==='factory'){miner.draw();return;}
      if(!ctx||!game)return;
      ctx.setTransform(dpr,0,0,dpr,0,0);
      if(shake>0)ctx.translate((Math.random()-.5)*shake*22,(Math.random()-.5)*shake*22);
      ctx.fillStyle='#0f0f0f';ctx.fillRect(-12,-12,LW+24,LH+24);
      if(kind==='blocks')drawBlocks();
      if(kind==='merge')drawMerge();
      if(kind==='snake')drawSnake();
      drawFx();
    }
    function drawBlocks(){
      const off=50,size=26;
      const bg=ctx.createLinearGradient(0,0,0,LH);bg.addColorStop(0,'#111318');bg.addColorStop(1,'#0c0d10');ctx.fillStyle=bg;ctx.fillRect(off,0,260,520);
      if(settings.blocks.grid){ctx.strokeStyle='rgba(120,140,180,.09)';ctx.lineWidth=1;ctx.beginPath();for(let x=0;x<=10;x++){ctx.moveTo(off+x*size+.5,0);ctx.lineTo(off+x*size+.5,520);}for(let y=0;y<=20;y++){ctx.moveTo(off,y*size+.5);ctx.lineTo(off+260,y*size+.5);}ctx.stroke();}
      ctx.strokeStyle='rgba(79,128,245,.25)';ctx.lineWidth=1;ctx.strokeRect(off-.5,-.5,261,521);
      game.board.forEach((row,y)=>row.forEach((v,x)=>{if(v)ctx.drawImage(cellSprite(PIECE[v-1],size),off+x*size,y*size,size,size);}));
      const p=game.piece,color=PIECE[p.type-1];let gy=p.y;if(!game.over&&settings.blocks.ghost)while(game.fits(p.matrix,p.x,gy+1))gy++;
      p.matrix.forEach((row,y)=>row.forEach((v,x)=>{if(!v)return;if(settings.blocks.ghost&&gy!==p.y){ctx.strokeStyle=color;ctx.globalAlpha=.45;ctx.lineWidth=1.5;ctx.beginPath();ctx.roundRect(off+(p.x+x)*size+2.5,(gy+y)*size+2.5,size-5,size-5,4);ctx.stroke();ctx.globalAlpha=.08;ctx.fillStyle=color;ctx.fillRect(off+(p.x+x)*size+2,(gy+y)*size+2,size-4,size-4);ctx.globalAlpha=1;}
        ctx.drawImage(cellSprite(color,size),off+(p.x+x)*size,(p.y+y)*size,size,size);}));
      preview('next-piece',game.next);preview('hold-piece',game.held,game.holdUsed);
    }
    function drawMerge(){
      const l=JAR.inset,r=LW-JAR.inset,bottom=LH-JAR.inset;
      const bg=ctx.createLinearGradient(0,0,0,LH);bg.addColorStop(0,'#0e1017');bg.addColorStop(1,'#12151f');ctx.fillStyle=bg;ctx.fillRect(l,JAR.top,r-l,bottom-JAR.top);
      ctx.strokeStyle='rgba(122,167,255,.28)';ctx.lineWidth=2;ctx.beginPath();ctx.moveTo(l-1,JAR.top);ctx.lineTo(l-1,bottom+1);ctx.lineTo(r+1,bottom+1);ctx.lineTo(r+1,JAR.top);ctx.stroke();
      const d=clamp(game.danger/2,0,1);ctx.setLineDash([5,7]);ctx.strokeStyle=d?`rgba(255,${Math.round(110-d*60)},${Math.round(120-d*60)},${(.5+.5*Math.abs(Math.sin(clock*(4+d*10)))).toFixed(2)})`:'rgba(255,255,255,.12)';ctx.lineWidth=1.5;ctx.beginPath();ctx.moveTo(l,JAR.danger);ctx.lineTo(r,JAR.danger);ctx.stroke();ctx.setLineDash([]);
      if(!game.over){const x=clampAim(game.aim),rr=radius(game.next),ly=landing(x,rr);ctx.setLineDash([2,6]);ctx.strokeStyle='rgba(255,255,255,.18)';ctx.beginPath();ctx.moveTo(x,JAR.dropY+rr);ctx.lineTo(x,ly);ctx.stroke();ctx.setLineDash([]);ctx.strokeStyle='rgba(255,255,255,.12)';ctx.beginPath();ctx.arc(x,ly,rr,0,TAU);ctx.stroke();}
      for(const b of game.bodies)drawOrb(b.x,b.y,b.r,b.level,1,b.pop);
      if(!game.over)drawOrb(clampAim(game.aim),JAR.dropY,radius(game.next),game.next,game.cooldown?.35:.95);
      preview('next-piece',null);
    }
    function drawSnake(){
      const ox=10,oy=10,cs=17;
      ctx.fillStyle='#0d1014';ctx.fillRect(ox,oy,340,340);ctx.fillStyle='rgba(122,167,255,.08)';for(let y=0;y<20;y++)for(let x=0;x<20;x++)ctx.fillRect(ox+x*cs+8,oy+y*cs+8,1.5,1.5);
      ctx.strokeStyle='rgba(79,128,245,.25)';ctx.lineWidth=1;ctx.strokeRect(ox-.5,oy-.5,341,341);
      const fx=ox+game.food.x*cs+8.5,fy=oy+game.food.y*cs+8.5,pulse=Math.sin(clock*6);
      const glow=ctx.createRadialGradient(fx,fy,0,fx,fy,16);glow.addColorStop(0,'rgba(128,206,190,.55)');glow.addColorStop(1,'rgba(128,206,190,0)');ctx.fillStyle=glow;ctx.beginPath();ctx.arc(fx,fy,16,0,TAU);ctx.fill();
      ctx.fillStyle='#9ff0dc';ctx.beginPath();ctx.arc(fx,fy,5+pulse,0,TAU);ctx.fill();
      ctx.strokeStyle=`rgba(159,240,220,${(.4-((clock*1.2)%1)*.4).toFixed(2)})`;ctx.lineWidth=1.2;ctx.beginPath();ctx.arc(fx,fy,6+((clock*1.2)%1)*10,0,TAU);ctx.stroke();
      const k=game.over?1:clamp(game.elapsed/game.interval(),0,1),prev=game.prev||game.body,pts=game.body.map((p,i)=>{const a=prev[i]||p;return{x:ox+(a.x+(p.x-a.x)*k)*cs+8.5,y:oy+(a.y+(p.y-a.y)*k)*cs+8.5};});
      ctx.lineCap='round';ctx.lineJoin='round';
      for(let i=pts.length-1;i>0;i--){const t=i/Math.max(1,pts.length-1);ctx.strokeStyle=game.over?`rgba(${Math.round(150-t*60)},90,100,1)`:`rgb(${Math.round(120-t*60)},${Math.round(160-t*60)},${Math.round(255-t*90)})`;ctx.lineWidth=13-t*4;ctx.beginPath();ctx.moveTo(pts[i].x,pts[i].y);ctx.lineTo(pts[i-1].x,pts[i-1].y);ctx.stroke();}
      const h=pts[0],d=game.direction;ctx.fillStyle=game.over?'#d98a96':'#c4d6ff';ctx.beginPath();ctx.arc(h.x,h.y,8,0,TAU);ctx.fill();
      ctx.fillStyle='#0c0c0c';const px=-d.y,py=d.x;for(const s of[-1,1]){ctx.beginPath();ctx.arc(h.x+d.x*3+px*s*3.5,h.y+d.y*3+py*s*3.5,1.8,0,TAU);ctx.fill();}
      ctx.lineCap='butt';ctx.lineJoin='miter';
    }
    function preview(id,type,used=false){
      const cv=$(id);if(!cv)return;const c=cv.getContext('2d');c.setTransform(2,0,0,2,0,0);c.clearRect(0,0,104,72);
      if(kind==='merge'){const lv=game.next,r=Math.min(26,radius(lv));const save=ctx;ctx=c;drawOrb(52,36,r,lv,1,1);ctx=save;return;}
      if(type===null)return;const m=shapes[type],size=16,ox=(104-m[0].length*size)/2,oy=(72-m.length*size)/2;c.globalAlpha=used?.35:1;m.forEach((row,y)=>row.forEach((v,x)=>{if(v)c.drawImage(cellSprite(PIECE[type],size),ox+x*size,oy+y*size,size,size);}));c.globalAlpha=1;
    }
    function frame(now){raf=0;const dt=last?Math.min((now-last)/1000,.05):0;last=now;accumulator+=dt;while(accumulator>=1/120){if(active()&&game)update(1/120);if(logoMoving){physics([logo],1/120,innerWidth,innerHeight,600,.6);logoTime+=1/120;if(logoTime>6||(logo.y>=innerHeight-logo.r-1&&Math.hypot(logo.vx,logo.vy)<12))logoMoving=false;}accumulator-=1/120;}if(logo)positionLogo();draw();if(animated())wake();else{last=0;accumulator=0;}}

    document.querySelectorAll('[data-game]').forEach(b=>b.onclick=()=>select(b.dataset.game));$('back').onclick=leave;$('pause').onclick=()=>setPaused(!paused);
    $('restart').onclick=()=>{if(confirm(kind==='factory'?'Start Cycle Miner over? Everything resets, including the hex tree, vault and achievements.':`Restart ${names[kind]}? Your saved progress for this game will reset.`))select(kind,true);};
    $('resume').onclick=()=>game.over?select(kind,true):setPaused(false);
    $('game-settings').onclick=()=>{$('start-level').value=settings.blocks.startLevel;document.querySelectorAll('[data-setting]').forEach(b=>b.classList.toggle('on',!!settings.blocks[b.dataset.setting]));$('settings-dialog').showModal();};$('close-settings').onclick=()=>$('settings-dialog').close();
    document.querySelectorAll('[data-setting]').forEach(b=>b.onclick=()=>{const k=b.dataset.setting;settings.blocks[k]=!settings.blocks[k];settings.blocks.updatedAt=Date.now();b.classList.toggle('on',settings.blocks[k]);draw();saveNow();});$('start-level').onchange=e=>{settings.blocks.startLevel=+e.target.value;settings.blocks.updatedAt=Date.now();saveNow();};
    document.addEventListener('keydown',e=>{
      if(!kind||e.ctrlKey||e.altKey||e.metaKey||$('settings-dialog').open)return;
      if(e.code==='Escape'){e.preventDefault();if(!paused&&!game.over)setPaused(true);else leave();return;}
      if(e.code==='KeyP'){e.preventDefault();if(!e.repeat)setPaused(!paused);return;}
      if(!active()||game.over)return;
      if(kind==='factory'){if(miner.key(e))e.preventDefault();return;}
      let handled=true;
      if(kind==='blocks'){
        if(e.code==='ArrowLeft')game.move(-1,0);else if(e.code==='ArrowRight')game.move(1,0);
        else if(e.code==='ArrowUp'){if(!e.repeat)game.rotate();}else if(e.code==='ArrowDown')softDrop();
        else if(e.code==='Space'){if(!e.repeat)hardDrop();}
        else if(['KeyC','ShiftLeft','ShiftRight'].includes(e.code)){if(!e.repeat){game.hold();if(game.over)finish('Game over');}}
        else handled=false;
      }else if(kind==='snake'){
        if(['ArrowLeft','KeyA'].includes(e.code))game.turn(-1,0);
        else if(['ArrowRight','KeyD'].includes(e.code))game.turn(1,0);
        else if(['ArrowUp','KeyW'].includes(e.code))game.turn(0,-1);
        else if(['ArrowDown','KeyS'].includes(e.code))game.turn(0,1);else handled=false;
      }else{
        if(e.code==='ArrowLeft')game.aim=clampAim(game.aim-14);
        else if(e.code==='ArrowRight')game.aim=clampAim(game.aim+14);
        else if(e.code==='Space'){if(!e.repeat)dropOrb();}else handled=false;
      }
      if(handled){e.preventDefault();stats();draw();saveSoon();wake();}
    });
    // Leaving the page stops all game work. Cycle Miner pauses silently and
    // credits the away time at its offline rate when the page returns.
    function quiet(){logoMoving=false;logoDrag=null;aimDrag=null;saveNow();stop();if(kind&&!game.over&&!paused)setPaused(true,kind==='factory');}
    function back(){if(kind==='factory'&&paused&&silentPause&&!document.hidden&&document.hasFocus())setPaused(false);}
    addEventListener('blur',quiet);addEventListener('focus',back);document.addEventListener('visibilitychange',()=>{if(document.hidden)quiet();else back();});addEventListener('pagehide',quiet);
    function positionLogo(){$('logo').style.transform=`translate(${logo.x-logo.ox}px,${logo.y-logo.oy}px)`;}function prepareLogo(){if(logo)return;const r=$('logo').getBoundingClientRect();logo={x:r.left+r.width/2,y:r.top+r.height/2,r:27,vx:0,vy:0,ox:r.left+r.width/2,oy:r.top+r.height/2};}
    $('logo').onpointerdown=e=>{if(e.button!==0)return;e.preventDefault();prepareLogo();logoMoving=false;logoDrag={id:e.pointerId,x:e.clientX,y:e.clientY,at:performance.now(),dx:e.clientX-logo.x,dy:e.clientY-logo.y};logo.vx=logo.vy=0;$('logo').setPointerCapture(e.pointerId);};$('logo').onpointermove=e=>{if(logoDrag?.id!==e.pointerId)return;const now=performance.now(),dt=Math.max(.008,(now-logoDrag.at)/1000);logo.vx=clamp((e.clientX-logoDrag.x)/dt,-1400,1400);logo.vy=clamp((e.clientY-logoDrag.y)/dt,-1400,1400);logo.x=clamp(e.clientX-logoDrag.dx,logo.r,innerWidth-logo.r);logo.y=clamp(e.clientY-logoDrag.dy,logo.r,innerHeight-logo.r);Object.assign(logoDrag,{x:e.clientX,y:e.clientY,at:now});positionLogo();};$('logo').onpointerup=e=>{if(logoDrag?.id!==e.pointerId)return;logoDrag=null;logoMoving=true;logoTime=0;wake();};
    addEventListener('resize',()=>{logoMoving=false;logoDrag=null;logo=null;$('logo').style.transform='';});
    updateCards();
    window.__zroArcadeReady=true;
  };
  if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',render,{once:true});else render();
})();
