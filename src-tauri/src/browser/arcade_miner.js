/* Cycle Miner presentation: one canvas scene plus compact DOM panels.
   new_tab.js owns the single animation loop and calls update/draw. */
(() => {
  if (!window.__zroNewTabDocument) return;
  const TAU = Math.PI * 2;
  const rgb = hex => { const n = parseInt(hex.slice(1), 16); return [n >> 16 & 255, n >> 8 & 255, n & 255]; };
  const mix = (a, b, t) => { const x = rgb(a), y = rgb(b); return '#' + x.map((v, i) => Math.round(v + (y[i] - v) * t).toString(16).padStart(2, '0')).join(''); };
  const alpha = (hex, a) => { const [r, g, b] = rgb(hex); return `rgba(${r},${g},${b},${a})`; };
  const mixA = (a, b, t, o) => { const x = rgb(a), y = rgb(b); return `rgba(${x.map((v, i) => Math.round(v + (y[i] - v) * t)).join(',')},${o})`; };
  const seeded = seed => () => { seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };

  // ---- Shared drawings (scene, rows, vault, worlds) --------------------
  function drawUnit(c, kind, x, y, s, color, t, dim = 1) {
    c.save(); c.translate(x, y); c.globalAlpha *= dim;
    const lite = mix(color, '#ffffff', .55), dark = mix(color, '#000000', .45);
    if (kind === 0) {
      c.strokeStyle = alpha('#ffffff', .55); c.lineWidth = Math.max(1, s * .12);
      const a = t * 18; c.beginPath(); c.moveTo(Math.cos(a) * s * .75, Math.sin(a) * s * .25 - s * .55); c.lineTo(-Math.cos(a) * s * .75, -Math.sin(a) * s * .25 - s * .55); c.stroke();
      c.fillStyle = color; c.beginPath(); c.arc(0, 0, s * .45, 0, TAU); c.fill();
      c.fillStyle = lite; c.beginPath(); c.arc(-s * .14, -s * .14, s * .16, 0, TAU); c.fill();
      c.fillStyle = (t * 2 % 1) < .5 ? '#ffffff' : dark; c.fillRect(-s * .06, s * .2, s * .12, s * .12);
    } else if (kind === 1) {
      c.fillStyle = dark; c.beginPath(); c.moveTo(-s * .3, s * .05); c.lineTo(s * .3, s * .05); c.lineTo(0, s * .75); c.closePath(); c.fill();
      c.strokeStyle = lite; c.lineWidth = Math.max(1, s * .08);
      for (let i = 0; i < 3; i++) { const yy = s * (.15 + i * .18 + (t * .8 % .18)); c.beginPath(); c.moveTo(-s * .3 * (1 - (yy / s - .05) / .7), yy); c.lineTo(s * .3 * (1 - (yy / s - .05) / .7), yy); c.stroke(); }
      c.fillStyle = color; c.beginPath(); c.roundRect(-s * .42, -s * .55, s * .84, s * .6, s * .14); c.fill();
      c.fillStyle = lite; c.fillRect(-s * .28, -s * .42, s * .56, s * .1);
    } else if (kind === 2) {
      c.fillStyle = dark; c.beginPath(); c.arc(-s * .38, s * .32, s * .17, 0, TAU); c.arc(s * .38, s * .32, s * .17, 0, TAU); c.fill();
      c.fillStyle = color; c.beginPath(); c.roundRect(-s * .62, -s * .32, s * 1.24, s * .58, s * .14); c.fill();
      c.fillStyle = lite; c.beginPath(); c.roundRect(s * .14, -s * .58, s * .44, s * .32, s * .08); c.fill();
      c.fillStyle = alpha('#ffffff', .85); c.fillRect(s * .22, -s * .5, s * .26, s * .14);
    } else {
      c.fillStyle = dark; c.fillRect(-s * .95, -s * .12, s * .5, s * .24); c.fillRect(s * .45, -s * .12, s * .5, s * .24);
      c.strokeStyle = lite; c.lineWidth = Math.max(1, s * .05);
      c.strokeRect(-s * .95, -s * .12, s * .5, s * .24); c.strokeRect(s * .45, -s * .12, s * .5, s * .24);
      c.fillStyle = color; c.beginPath(); c.moveTo(0, -s * .55); c.lineTo(s * .45, 0); c.lineTo(0, s * .55); c.lineTo(-s * .45, 0); c.closePath(); c.fill();
      c.fillStyle = lite; c.beginPath(); c.moveTo(0, -s * .55); c.lineTo(s * .45, 0); c.lineTo(0, 0); c.closePath(); c.fill();
      c.fillStyle = alpha('#ffffff', .5 + .5 * Math.sin(t * 4)); c.beginPath(); c.arc(0, 0, s * .1, 0, TAU); c.fill();
    }
    c.restore();
  }

  function drawCollectible(c, kind, x, y, s, color, found, t = 0) {
    c.save(); c.translate(x, y);
    const fill = found ? color : '#1b1b1b', edge = found ? mix(color, '#ffffff', .5) : '#2c2c2c', deep = found ? mix(color, '#000000', .45) : '#151515';
    if (found) { const g = c.createRadialGradient(0, 0, 0, 0, 0, s * 1.2); g.addColorStop(0, alpha(color, .35)); g.addColorStop(1, alpha(color, 0)); c.fillStyle = g; c.fillRect(-s * 1.3, -s * 1.3, s * 2.6, s * 2.6); }
    c.lineWidth = Math.max(1, s * .07); c.strokeStyle = edge;
    if (kind === 0) {
      const pts = [[0, -.8], [.62, -.3], [.45, .62], [-.45, .62], [-.62, -.3]].map(([a, b]) => [a * s, b * s]);
      c.fillStyle = fill; c.beginPath(); pts.forEach(([a, b], i) => i ? c.lineTo(a, b) : c.moveTo(a, b)); c.closePath(); c.fill(); c.stroke();
      if (found) { c.fillStyle = alpha('#ffffff', .35); c.beginPath(); c.moveTo(0, -.8 * s); c.lineTo(.62 * s, -.3 * s); c.lineTo(0, -.1 * s); c.closePath(); c.fill(); c.fillStyle = alpha('#000000', .25); c.beginPath(); c.moveTo(0, -.1 * s); c.lineTo(.45 * s, .62 * s); c.lineTo(-.45 * s, .62 * s); c.closePath(); c.fill(); }
    } else if (kind === 1) {
      c.fillStyle = fill; c.beginPath();
      for (let i = 0; i < 16; i++) { const a = i / 16 * TAU + t * .4, r = s * (i % 2 ? .62 : .8); i ? c.lineTo(Math.cos(a) * r, Math.sin(a) * r) : c.moveTo(Math.cos(a) * r, Math.sin(a) * r); }
      c.closePath(); c.fill(); c.stroke(); c.fillStyle = deep; c.beginPath(); c.arc(0, 0, s * .25, 0, TAU); c.fill();
    } else if (kind === 2) {
      c.fillStyle = fill; c.beginPath(); c.roundRect(-s * .32, -s * .8, s * .64, s * 1.6, s * .3); c.fill(); c.stroke();
      if (found) { c.fillStyle = mix(color, '#ffffff', .3); c.beginPath(); c.roundRect(-s * .24, -s * .05 + Math.sin(t * 2) * s * .05, s * .48, s * .76, s * .22); c.fill(); }
      c.fillStyle = deep; c.fillRect(-s * .36, -s * .86, s * .72, s * .16);
    } else {
      c.fillStyle = fill; c.beginPath();
      for (let i = 0; i < 8; i++) { const a = i / 8 * TAU - Math.PI / 2, r = s * (i % 2 ? .34 : .85); i ? c.lineTo(Math.cos(a) * r, Math.sin(a) * r) : c.moveTo(Math.cos(a) * r, Math.sin(a) * r); }
      c.closePath(); c.fill(); c.stroke();
      if (found) { c.fillStyle = '#ffffff'; c.beginPath(); c.arc(0, 0, s * .14, 0, TAU); c.fill(); }
    }
    if (!found) { c.fillStyle = '#4a4a4a'; c.font = `600 ${Math.round(s * .8)}px Outfit,sans-serif`; c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillText('?', 0, s * .05); }
    c.restore();
  }

  function drawPlanet(c, world, index, x, y, r, t = 0, known = true) {
    c.save();
    if (!known) { c.fillStyle = '#151515'; c.strokeStyle = '#262626'; c.lineWidth = 1; c.beginPath(); c.arc(x, y, r, 0, TAU); c.fill(); c.stroke(); c.restore(); return; }
    const halo = c.createRadialGradient(x, y, r * .8, x, y, r * 1.6); halo.addColorStop(0, alpha(world.glow, .35)); halo.addColorStop(1, alpha(world.glow, 0));
    c.fillStyle = halo; c.beginPath(); c.arc(x, y, r * 1.6, 0, TAU); c.fill();
    const g = c.createRadialGradient(x - r * .35, y - r * .4, r * .1, x, y, r); g.addColorStop(0, mix(world.ground[0], '#ffffff', .25)); g.addColorStop(.55, world.ground[0]); g.addColorStop(1, world.ground[1]);
    c.fillStyle = g; c.beginPath(); c.arc(x, y, r, 0, TAU); c.fill();
    c.save(); c.beginPath(); c.arc(x, y, r, 0, TAU); c.clip();
    const rnd = seeded(index * 97 + 13);
    if (world.id === 'jove') {
      for (let i = 0; i < 6; i++) { c.fillStyle = alpha(i % 2 ? '#ffffff' : '#5a3418', .14); c.fillRect(x - r, y - r + i * r / 3 + Math.sin(t + i) * 1.5, r * 2, r / 6); }
    } else if (world.id === 'helios') {
      for (let i = 0; i < 9; i++) { c.fillStyle = alpha('#ffffff', .12 + rnd() * .12); c.beginPath(); c.arc(x + (rnd() - .5) * r * 1.6, y + (rnd() - .5) * r * 1.6, r * (.1 + rnd() * .2), 0, TAU); c.fill(); }
    } else if (world.id === 'void') {
      c.strokeStyle = alpha('#ffffff', .22); c.lineWidth = Math.max(1, r * .08);
      for (let i = 0; i < 3; i++) { c.beginPath(); c.arc(x, y, r * (.3 + i * .22), t * .4 + i, t * .4 + i + 2.2); c.stroke(); }
    } else {
      for (let i = 0; i < 6; i++) { const cx = x + (rnd() - .5) * r * 1.5, cy = y + (rnd() - .5) * r * 1.5, cr = r * (.08 + rnd() * .16); c.fillStyle = alpha('#000000', .22); c.beginPath(); c.arc(cx, cy, cr, 0, TAU); c.fill(); c.fillStyle = alpha('#ffffff', .1); c.beginPath(); c.arc(cx - cr * .25, cy - cr * .25, cr * .55, 0, TAU); c.fill(); }
      if (world.id === 'terra') { c.fillStyle = alpha('#5fd0ff', .25); c.beginPath(); c.ellipse(x - r * .2, y + r * .2, r * .45, r * .25, .4, 0, TAU); c.fill(); }
    }
    const shadow = c.createLinearGradient(x - r, y - r, x + r, y + r); shadow.addColorStop(.45, 'rgba(0,0,0,0)'); shadow.addColorStop(1, 'rgba(0,0,0,.55)');
    c.fillStyle = shadow; c.fillRect(x - r, y - r, r * 2, r * 2); c.restore();
    if (world.id === 'helios') { c.strokeStyle = alpha('#fff3b0', .35); c.lineWidth = 1; c.beginPath(); c.arc(x, y, r + 2 + Math.sin(t * 3) * 1, 0, TAU); c.stroke(); }
    c.restore();
  }

  function drawCrate(c, x, y, s, shake, color) {
    c.save(); c.translate(x + shake * (Math.random() - .5), y + shake * (Math.random() - .5)); c.rotate(shake * .01 * (Math.random() - .5));
    const top = mix(color, '#ffffff', .35), left = mix(color, '#000000', .2), right = mix(color, '#000000', .45);
    c.fillStyle = top; c.beginPath(); c.moveTo(0, -s); c.lineTo(s, -s * .5); c.lineTo(0, 0); c.lineTo(-s, -s * .5); c.closePath(); c.fill();
    c.fillStyle = left; c.beginPath(); c.moveTo(-s, -s * .5); c.lineTo(0, 0); c.lineTo(0, s); c.lineTo(-s, s * .5); c.closePath(); c.fill();
    c.fillStyle = right; c.beginPath(); c.moveTo(s, -s * .5); c.lineTo(0, 0); c.lineTo(0, s); c.lineTo(s, s * .5); c.closePath(); c.fill();
    c.strokeStyle = alpha('#ffffff', .5); c.lineWidth = 1.5; c.beginPath(); c.moveTo(-s * .5, -s * .75); c.lineTo(s * .5, -s * .25); c.moveTo(0, 0); c.lineTo(0, s); c.stroke();
    c.restore();
  }

  window.__zroMinerDraw = { drawUnit, drawCollectible, drawPlanet, drawCrate };

  window.__zroMinerUI = env => {
    const A = window.__zroArcade, { clamp, fmt, minerWorlds: W, minerBuildings: B, minerCollectibles: C, hexNodes: H, hexSectors: SEC, achievementDefs: ACH, overclockAt } = A;
    const { icon } = env;
    let game = null, host = null, root = null, scene = null, sc = null, view = 'hardware', buyN = 1, dpr = 1, size = { w: 400, h: 480 };
    let time = 0, uiClock = 0, resize = null, worldShown = -1, structureKey = '', armedReboot = 0, popId = null;
    let particles = [], texts = [], rings = [], flash = 0, punch = 0, punchV = 0, warp = null, reveal = null, banner = null, shakeT = 0;
    let stars = [], motes = [];
    const $ = sel => root?.querySelector(sel);

    function buildStars() {
      const rnd = seeded(41); stars = Array.from({ length: 90 }, () => ({ x: rnd(), y: rnd() * .78, r: .4 + rnd() * 1.3, p: rnd() * TAU, s: .6 + rnd() * 2.2 }));
      motes = Array.from({ length: 22 }, () => ({ x: rnd(), y: .55 + rnd() * .4, v: .004 + rnd() * .01, p: rnd() * TAU }));
    }
    buildStars();

    // ---- Mount / layout ------------------------------------------------
    function mount(surface, state) {
      game = state; host = surface;
      root = document.createElement('div'); root.className = 'mn'; root.id = 'miner-panel';
      root.innerHTML = `<div class="mn-stage"><canvas class="mn-scene" aria-label="Mining core. Tap to mine."></canvas>
          <div class="mn-hud"><div class="mn-place"><canvas class="mn-globe" width="36" height="36"></canvas><span class="mn-wname"></span></div>
          <div class="mn-amount">0</div><div class="mn-rate"></div><div class="mn-buffs"></div></div>
          <div class="mn-heat" title="Tap heat · rapid taps hit harder"><i></i></div>
          <div class="mn-comet-hint" hidden>${icon('star', 12)}</div></div>
        <div class="mn-side"><nav class="mn-tabs">
          ${[['hardware', 'cpu', 'Hardware'], ['hex', 'hex', 'Hex tree'], ['worlds', 'rocket', 'Worlds'], ['vault', 'box', 'Vault'], ['feats', 'trophy', 'Achievements']]
            .map(([id, ic, label]) => `<button data-view="${id}" title="${label}" aria-label="${label}">${icon(ic, 15)}<i class="mn-dot"></i></button>`).join('')}
          </nav><div class="mn-pane"></div><div class="mn-tip" hidden></div>
          <footer class="mn-foot"><span class="mn-stats"></span><button class="mn-reboot" title="Reboot: reset this run for shards. Hex tree, vault and achievements stay.">${icon('reset', 13)}<span></span></button></footer></div>`;
      surface.prepend(root);
      scene = $('.mn-scene'); sc = scene.getContext('2d');
      scene.addEventListener('pointerdown', pointerDown);
      root.querySelectorAll('[data-view]').forEach(b => b.onclick = () => setView(b.dataset.view));
      $('.mn-reboot').onclick = rebootClick;
      $('.mn-pane').addEventListener('pointerover', tipOver); $('.mn-pane').addEventListener('pointerout', tipOut);
      resize = new ResizeObserver(fit); resize.observe($('.mn-stage'));
      fit(); worldShown = game.world; setView(view, true); refresh(true);
      if (game.offlineGain > 0) { show('Welcome back', `+${fmt(game.offlineGain)} mined while away`); game.offlineGain = 0; }
    }
    function unmount() { resize?.disconnect(); resize = null; root?.remove(); root = scene = sc = null; particles = []; texts = []; rings = []; warp = reveal = banner = null; }
    function setGame(state) { game = state; worldShown = game.world; structureKey = ''; refresh(true); }
    function fit() {
      if (!scene) return;
      const box = $('.mn-stage').getBoundingClientRect(); dpr = Math.min(2, devicePixelRatio || 1);
      size = { w: Math.max(200, box.width), h: Math.max(240, box.height) };
      scene.width = Math.round(size.w * dpr); scene.height = Math.round(size.h * dpr);
      scene.style.width = size.w + 'px'; scene.style.height = size.h + 'px';
    }
    const coreAt = () => ({ x: size.w / 2, y: size.h * .47, r: Math.min(size.w, size.h) * .135 });

    // ---- Effects --------------------------------------------------------
    function burst(x, y, n, color, speed = 160, kind = 'shard') {
      for (let i = 0; i < n && particles.length < 180; i++) {
        const a = Math.random() * TAU, v = speed * (.35 + Math.random() * .8);
        particles.push({ x, y, vx: Math.cos(a) * v, vy: Math.sin(a) * v - speed * .35, life: .6 + Math.random() * .5, max: 1.1, size: 2 + Math.random() * 3.5, rot: Math.random() * TAU, vr: (Math.random() - .5) * 12, color, kind });
      }
    }
    function float(x, y, text, color = '#ffffff', sizePx = 15) { if (texts.length > 24) texts.shift(); texts.push({ x, y, text, color, life: 1, max: 1, size: sizePx, vx: (Math.random() - .5) * 20 }); }
    function show(text, sub = '', color) { banner = { text, sub, t: 0, color }; }

    function tapAt(x, y) {
      if (!game || !env.active()) return;
      const r = game.tap(), world = W[game.world];
      punchV -= 7; flash = Math.min(.5, flash + .12);
      burst(x, y, 6, world.ore, 170); float(x, y - 8, '+' + fmt(r.amount), mix(world.ore, '#ffffff', .6), 14 + Math.min(8, game.heat * 8));
      if (game.heat >= 1 && Math.random() < .3) rings.push({ x: coreAt().x, y: coreAt().y, r: coreAt().r, vr: 160, life: .5, max: .5, color: '#ffb36b' });
      if (r.crate) { show('Crate found', 'Open it in the vault', '#ffcf4a'); markDirty(); }
      celebrate(r.achievements); env.saveSoon();
    }
    function celebrate(list) {
      if (!list?.length) return;
      const a = ACH.find(x => x.id === list.at(-1)); show(a ? a.name : 'Achievement', `+${list.length}% production`, '#ffcf4a');
      env.note('Achievement · ' + (a?.name || '')); markDirty();
    }
    function pointerDown(e) {
      if (e.button !== 0 || !game) return;
      const box = scene.getBoundingClientRect(), x = e.clientX - box.left, y = e.clientY - box.top;
      const cm = cometPos();
      if (cm && Math.hypot(x - cm.x, y - cm.y) < 30) { catchComet(cm); return; }
      const core = coreAt();
      if (Math.hypot(x - core.x, y - core.y) < core.r * 1.35) tapAt(x, y);
    }
    function catchComet(cm) {
      const fx = game.catchComet(); if (!fx) return;
      burst(cm.x, cm.y, 26, '#ffcf4a', 230, 'spark'); rings.push({ x: cm.x, y: cm.y, r: 10, vr: 260, life: .6, max: .6, color: '#ffcf4a' });
      flash = .35; show(fx.label, fx.kind === 'windfall' ? '+' + fmt(fx.amount) : fx.kind === 'crate' ? 'Open it in the vault' : `${Math.round(fx.t)} seconds`, '#ffcf4a');
      celebrate(fx.achievements); markDirty(); env.saveSoon();
    }
    function cometPos() {
      const cm = game?.comet; if (!cm) return null;
      const k = clamp(1 - cm.ttl / 13, 0, 1), dir = cm.seed > .5 ? 1 : -1;
      const x = dir > 0 ? -40 + k * (size.w + 80) : size.w + 40 - k * (size.w + 80);
      return { x, y: size.h * (.12 + cm.seed * .18) + Math.sin(k * TAU * 1.5) * 14, dir };
    }

    // ---- Actions --------------------------------------------------------
    function buy(i) {
      if (!env.active()) return;
      const n = buyN === 'max' ? 'max' : buyN;
      if (game.buy(i, n)) { const row = root.querySelector(`[data-row="${i}"]`); row?.classList.remove('bump'); void row?.offsetWidth; row?.classList.add('bump'); env.saveSoon(); refresh(); }
    }
    function overclock(i) {
      if (!env.active()) return;
      if (game.buyOverclock(i)) { const c = coreAt(); rings.push({ x: c.x, y: c.y, r: c.r, vr: 220, life: .7, max: .7, color: W[game.world].ore }); show(`${B[i].name} overclocked`, `×${2 ** game.overclock[i]} output`); env.saveSoon(); markDirty(); }
    }
    function launch() {
      if (!env.active() || warp) return;
      const cost = game.travelCost(); if (game.energy < cost) return;
      warp = { t: 0, swapped: false }; env.saveSoon();
    }
    function openCrate() {
      if (!env.active() || reveal || !game.crates) return;
      const result = game.openCrate(); if (!result) return;
      reveal = { t: 0, result }; env.saveNow(); markDirty();
    }
    function buyHex(id) {
      if (!env.active()) return;
      if (game.buyHex(id)) {
        const n = H.find(h => h.id === id); env.note(`${SEC[n.sector]?.name || 'Root'} node installed`);
        popId = id; setTimeout(() => { if (popId === id) popId = null; }, 600);
        celebrate(game.check()); env.saveNow(); markDirty();
      }
    }
    function rebootClick() {
      const gain = game.rebootGain(); if (!gain) return;
      const now = performance.now();
      if (now - armedReboot > 3500) { armedReboot = now; refresh(); setTimeout(() => refresh(), 3600); return; }
      armedReboot = 0; game.reboot(); warp = { t: 0, swapped: true, reboot: true }; worldShown = game.world; show('Rebooted', `+${gain} shards for the hex tree`, '#b69cff'); env.saveNow(); markDirty();
    }
    function markDirty() { structureKey = ''; refresh(); }

    // ---- Panels -----------------------------------------------------------
    function setView(v, force) {
      view = v; root.querySelectorAll('[data-view]').forEach(b => b.classList.toggle('on', b.dataset.view === v));
      if (!force) structureKey = ''; refresh(true);
    }
    function keyFor() {
      return [view, game.world, game.bestWorld, buyN, game.hex.length, game.found.length, game.crates, game.achievements.length,
        B.map((_, i) => game.unlocked(i) ? 1 : 0).join(''), game.overclock.join(''), game.shards, game.items.map(n => n > 0 ? 1 : 0).join('')].join('|');
    }
    function refresh(force) {
      if (!root || !game) return;
      const key = keyFor();
      if (force || key !== structureKey) { structureKey = key; buildPane(); }
      updatePane();
    }
    function spriteCanvas(i, sizePx = 34) {
      const cv = document.createElement('canvas'); cv.width = cv.height = sizePx * 2; cv.style.width = cv.style.height = sizePx + 'px';
      const c = cv.getContext('2d'); c.scale(2, 2); drawUnit(c, B[i].kind, sizePx / 2, sizePx / 2 + 1, sizePx * .36, W[B[i].world].ore, .3);
      return cv;
    }
    function buildPane() {
      const pane = $('.mn-pane'); const scroll = pane.scrollTop; pane.replaceChildren();
      pane.dataset.view = view;
      if (view === 'hardware') buildHardware(pane);
      else if (view === 'hex') buildHex(pane);
      else if (view === 'worlds') buildWorlds(pane);
      else if (view === 'vault') buildVault(pane);
      else buildFeats(pane);
      pane.scrollTop = scroll;
    }
    function buildHardware(pane) {
      const seg = document.createElement('div'); seg.className = 'mn-seg';
      seg.innerHTML = [1, 10, 100, 'max'].map(n => `<button data-n="${n}" class="${buyN === n ? 'on' : ''}">${n === 'max' ? 'Max' : '×' + n}</button>`).join('');
      seg.querySelectorAll('button').forEach(b => b.onclick = () => { buyN = b.dataset.n === 'max' ? 'max' : +b.dataset.n; markDirty(); });
      pane.append(seg);
      const list = document.createElement('div'); list.className = 'mn-list'; pane.append(list);
      for (let w = game.world; w >= 0; w--) {
        if (game.world > 0) { const h = document.createElement('div'); h.className = 'mn-group'; h.innerHTML = `<canvas width="28" height="28"></canvas><span>${W[w].name}</span>`; const gc = h.querySelector('canvas').getContext('2d'); gc.scale(2, 2); drawPlanet(gc, W[w], w, 7, 7, 5); list.append(h); }
        for (let j = 0; j < 4; j++) {
          const i = w * 4 + j;
          const row = document.createElement('div'); row.className = 'mn-row'; row.dataset.row = i;
          const main = document.createElement('button'); main.className = 'mn-buy'; main.dataset.buy = i;
          main.append(spriteCanvas(i));
          const name = document.createElement('span'); name.className = 'mn-name';
          name.innerHTML = `<b>${B[i].name}</b><span class="mn-pips">${overclockAt.map((_, k) => `<i class="${k < game.overclock[i] ? 'on' : ''}"></i>`).join('')}</span>`;
          const meta = document.createElement('span'); meta.className = 'mn-meta'; meta.innerHTML = '<b class="mn-owned"></b><small class="mn-cost"></small>';
          main.append(name, meta); main.onclick = () => buy(i);
          const oc = document.createElement('button'); oc.className = 'mn-oc'; oc.dataset.oc = i; oc.innerHTML = `${icon('bolt', 12)}<small></small>`; oc.onclick = () => overclock(i);
          row.append(main, oc); list.append(row);
        }
      }
      if (game.world + 1 < W.length) {
        const next = W[game.world + 1], row = document.createElement('div'); row.className = 'mn-row sealed';
        row.innerHTML = `<div class="mn-buy" aria-disabled="true"><span class="mn-lockglyph">${icon('lock', 14)}</span><span class="mn-name"><b>4 machines on ${game.bestWorld >= game.world + 1 ? next.name : 'the next world'}</b></span><span class="mn-meta"><small>${icon('rocket', 11)}</small></span></div>`;
        row.onclick = () => setView('worlds'); list.append(row);
      }
    }
    function hexPoints(x, y, r) { return Array.from({ length: 6 }, (_, k) => { const a = (60 * k - 30) * Math.PI / 180; return `${(x + r * Math.cos(a)).toFixed(1)},${(y + r * Math.sin(a)).toFixed(1)}`; }).join(' '); }
    function buildHex(pane) {
      const head = document.createElement('div'); head.className = 'mn-hexhead';
      head.innerHTML = `<span class="mn-shards" title="Shards · earned by landing on worlds and rebooting">${icon('gem', 14)}<b></b></span><span class="mn-legend">${SEC.map(s => `<i style="--c:${s.color}" title="${s.name}"></i>`).join('')}</span>`;
      pane.append(head);
      const s = 14.6, cx = 150, cy = 132, svgNs = 'http://www.w3.org/2000/svg';
      const svg = document.createElementNS(svgNs, 'svg'); svg.setAttribute('viewBox', '0 0 300 264'); svg.classList.add('mn-hex');
      svg.innerHTML = H.map(n => {
        const x = cx + n.x * s, y = cy + n.y * s, color = n.sector < 0 ? '#e4e4e4' : SEC[n.sector].color;
        const mark = n.ring === 0 ? `<text x="${x}" y="${y + 4}" text-anchor="middle" class="mn-root">z</text>` : n.keystone ? `<circle cx="${x}" cy="${y}" r="${n.ring === 5 ? 4.2 : 3.2}" class="mn-key"/>` : '';
        return `<g data-h="${n.id}"${n.id === popId ? ' data-pop' : ''} style="--c:${color}"><polygon class="hx" points="${hexPoints(x, y, s * .9)}"/>${mark}</g>`;
      }).join('');
      svg.querySelectorAll('[data-h]').forEach(g => g.onclick = () => buyHex(g.dataset.h));
      pane.append(svg);
    }
    function buildWorlds(pane) {
      W.forEach((w, i) => {
        const known = i <= game.bestWorld + 1, row = document.createElement('div');
        row.className = 'mn-wrow' + (i === game.world ? ' current' : i < game.world ? ' done' : i === game.world + 1 ? ' next' : ' far');
        row.innerHTML = `<canvas width="88" height="88"></canvas><div class="mn-wbody"><b>${known ? w.name : 'Unknown'}</b>
          <span class="mn-chips">${i ? `<span title="Production doubles">×2</span><span title="Shards on arrival">${icon('gem', 11)}${w.shards}</span><span title="Crate on arrival">${icon('box', 11)}1</span>` : '<span>Home</span>'}</span>
          ${i === game.world + 1 ? `<div class="mn-bar"><i></i></div><small class="mn-need"></small>` : ''}</div>
          ${i === game.world + 1 ? `<button class="mn-launch" title="Launch">${icon('rocket', 15)}</button>` : i === game.world ? `<span class="mn-here">${icon('check', 14)}</span>` : ''}`;
        const c = row.querySelector('canvas').getContext('2d'); c.scale(2, 2); drawPlanet(c, w, i, 22, 22, 15, time, known);
        row.querySelector('.mn-launch')?.addEventListener('click', launch);
        pane.append(row);
      });
    }
    function buildVault(pane) {
      const head = document.createElement('div'); head.className = 'mn-crate';
      head.innerHTML = `<canvas width="96" height="96"></canvas><div><b class="mn-crates"></b><small>Earned from taps, comets and landings</small></div><button class="primary mn-open">${icon('box', 13)} Open</button>`;
      const c = head.querySelector('canvas').getContext('2d'); c.scale(2, 2); drawCrate(c, 24, 26, 15, 0, '#c88a3a');
      head.querySelector('.mn-open').onclick = openCrate; pane.append(head);
      const grid = document.createElement('div'); grid.className = 'mn-vault';
      W.forEach((w, wi) => {
        const items = C.filter(x => x.world === wi), complete = items.every(x => game.found.includes(x.id));
        const line = document.createElement('div'); line.className = 'mn-vrow' + (complete ? ' complete' : '');
        const globe = document.createElement('canvas'); globe.width = globe.height = 36; const gc = globe.getContext('2d'); gc.scale(2, 2); drawPlanet(gc, w, wi, 9, 9, 6, 0, wi <= game.bestWorld + 1); line.append(globe);
        items.forEach(it => {
          const found = game.found.includes(it.id), cv = document.createElement('canvas'); cv.width = cv.height = 76; cv.className = 'mn-item' + (found ? ' found' : '');
          cv.dataset.tip = found ? `${it.name}|+6% production` : wi <= game.bestWorld ? 'Undiscovered|Open crates to find it' : `Sealed|Reach ${W[wi].name}`;
          const ic = cv.getContext('2d'); ic.scale(2, 2); drawCollectible(ic, it.kind, 19, 19, 12, w.ore, found); line.append(cv);
        });
        const set = document.createElement('span'); set.className = 'mn-set'; set.textContent = '×1.25'; set.title = 'Set bonus'; line.append(set);
        grid.append(line);
      });
      pane.append(grid);
    }
    function buildFeats(pane) {
      const head = document.createElement('div'); head.className = 'mn-feathead'; head.innerHTML = `<b>${game.achievements.length}<small> / ${ACH.length}</small></b><span>+${game.achievements.length}% production</span>`; pane.append(head);
      const grid = document.createElement('div'); grid.className = 'mn-feats';
      grid.innerHTML = ACH.map(a => { const done = game.achievements.includes(a.id); return `<span class="mn-feat ${done ? 'done' : ''}" data-tip="${a.name}|${a.detail}">${icon(done ? 'trophy' : 'lock', 13)}</span>`; }).join('');
      pane.append(grid);
    }

    function updatePane() {
      const world = W[game.world];
      $('.mn-wname').textContent = world.name;
      const globe = $('.mn-globe').getContext('2d'); globe.setTransform(2, 0, 0, 2, 0, 0); globe.clearRect(0, 0, 18, 18); drawPlanet(globe, world, game.world, 9, 9, 6, time);
      $('.mn-amount').textContent = fmt(game.energy);
      $('.mn-rate').textContent = '+' + fmt(game.rate()) + ' /s';
      $('.mn-heat i').style.transform = `scaleX(${game.heat.toFixed(3)})`;
      $('.mn-heat').classList.toggle('hot', game.heat > .85);
      const buffs = $('.mn-buffs'); const sig = game.buffs.map(b => b.kind).join();
      if (buffs.dataset.sig !== sig) { buffs.dataset.sig = sig; buffs.innerHTML = game.buffs.map(b => `<span class="mn-buff ${b.kind}">${icon(b.kind === 'surge' ? 'bolt' : 'flame', 11)}×${b.mult}<i></i></span>`).join(''); }
      buffs.querySelectorAll('.mn-buff i').forEach((el, k) => { const b = game.buffs[k]; if (b) el.style.transform = `scaleX(${(b.t / b.max).toFixed(3)})`; });
      // Tab badges: something to do there.
      const dot = (v, on) => root.querySelector(`[data-view="${v}"]`)?.classList.toggle('alert', !!on);
      dot('hex', H.some(n => game.hexState(n.id) === 'ready'));
      dot('worlds', game.energy >= game.travelCost());
      dot('vault', game.crates > 0);
      dot('hardware', B.some((_, i) => game.overclockReady(i) && game.energy >= game.overclockCost(i)));
      const rebootGain = game.rebootGain(), rb = $('.mn-reboot');
      rb.hidden = !rebootGain && !game.reboots; rb.disabled = !rebootGain;
      rb.classList.toggle('armed', performance.now() - armedReboot < 3500);
      rb.querySelector('span').textContent = performance.now() - armedReboot < 3500 ? `Confirm +${rebootGain}` : rebootGain ? `+${rebootGain}` : 'Reboot';
      $('.mn-stats').textContent = `${game.shards} shards · run ${clock(game.runTime)}`;

      if (view === 'hardware') {
        const total = game.baseRate() || 1, mult = game.multiplier();
        root.querySelectorAll('[data-row]').forEach(row => {
          const i = +row.dataset.row, n = buyN === 'max' ? Math.max(1, game.affordable(i)) : buyN, cost = game.cost(i, n);
          row.querySelector('.mn-owned').textContent = game.items[i] || '';
          row.querySelector('.mn-cost').textContent = (buyN === 'max' && n > 1 ? `×${n} ` : '') + fmt(cost);
          row.classList.toggle('poor', game.energy < cost);
          row.style.setProperty('--share', (game.buildingRate(i) * mult / total * 100).toFixed(1) + '%');
          const oc = row.querySelector('.mn-oc'), ready = game.overclockReady(i), occ = game.overclockCost(i);
          oc.hidden = !ready; oc.disabled = game.energy < occ; oc.querySelector('small').textContent = fmt(occ);
          oc.title = `Overclock · ×2 ${B[i].name} output` + (i === 0 ? ' and tap power' : '');
          row.querySelector('.mn-buy').title = `${B[i].name} · ${fmt(B[i].rate * 2 ** game.overclock[i] * mult)}/s each`;
        });
      } else if (view === 'hex') {
        root.querySelector('.mn-shards b').textContent = game.shards;
        root.querySelectorAll('.mn-hex [data-h]').forEach(g => { const st = game.hexState(g.dataset.h); if (g.dataset.st !== st) { g.dataset.st = st; g.setAttribute('class', st); } });
      } else if (view === 'worlds') {
        const next = root.querySelector('.mn-wrow.next');
        if (next) { const cost = game.travelCost(); next.querySelector('.mn-bar i').style.transform = `scaleX(${clamp(game.energy / cost, 0, 1).toFixed(3)})`; next.querySelector('.mn-need').textContent = `${fmt(game.energy)} / ${fmt(cost)}`; next.querySelector('.mn-launch').disabled = game.energy < cost || !!warp; }
      } else if (view === 'vault') {
        root.querySelector('.mn-crates').textContent = game.crates === 1 ? '1 crate' : `${game.crates} crates`;
        root.querySelector('.mn-open').disabled = !game.crates || !!reveal;
      }
    }
    const clock = s => s >= 3600 ? `${Math.floor(s / 3600)}h ${Math.floor(s % 3600 / 60)}m` : `${Math.floor(s / 60)}m ${Math.floor(s % 60)}s`;
    function tipOver(e) {
      const tip = $('.mn-tip'), target = e.target.closest('[data-tip],[data-h]'); if (!target) return;
      let title, body, extra = '';
      if (target.dataset.h) {
        const n = H.find(h => h.id === target.dataset.h), st = game.hexState(n.id);
        title = n.ring ? `${SEC[n.sector].name}${n.keystone ? ' keystone' : ''}` : 'Root'; body = n.detail;
        extra = st === 'owned' ? 'Installed' : st === 'sealed' ? `Opens on ${W[n.ring - 1].name}` : st === 'locked' ? 'Connect a neighbour first' : `${n.cost} shard${n.cost > 1 ? 's' : ''}`;
      } else [title, body] = target.dataset.tip.split('|');
      tip.innerHTML = `<b>${title}</b><span>${body}</span>${extra ? `<small>${extra}</small>` : ''}`; tip.hidden = false;
      const side = $('.mn-side').getBoundingClientRect(), r = target.getBoundingClientRect();
      tip.style.left = clamp(r.left - side.left + r.width / 2 - 85, 6, side.width - 176) + 'px'; tip.style.top = (r.bottom - side.top + 6) + 'px';
    }
    function tipOut(e) { if (!e.relatedTarget?.closest?.('[data-tip],[data-h]')) $('.mn-tip').hidden = true; }

    // ---- Simulation step ------------------------------------------------
    function update(dt) {
      if (!game) return;
      time += dt;
      if (env.active() && !warp?.reboot) { const unlocked = game.tick(dt); celebrate(unlocked); }
      punchV += (-punch * 180 - punchV * 14) * dt; punch += punchV * dt; flash = Math.max(0, flash - dt * 1.6); shakeT = Math.max(0, shakeT - dt);
      for (const p of particles) { p.vy += 380 * dt; p.x += p.vx * dt; p.y += p.vy * dt; p.vx *= Math.exp(-1.5 * dt); p.rot += p.vr * dt; p.life -= dt; }
      particles = particles.filter(p => p.life > 0);
      for (const t of texts) { t.y -= 52 * dt; t.x += t.vx * dt; t.life -= dt * 1.05; } texts = texts.filter(t => t.life > 0);
      for (const r of rings) { r.r += r.vr * dt; r.life -= dt; } rings = rings.filter(r => r.life > 0);
      if (banner) { banner.t += dt; if (banner.t > 2.6) banner = null; }
      if (warp) {
        warp.t += dt;
        if (!warp.swapped && warp.t > .9) {
          warp.swapped = true; const r = game.travel();
          if (r) { worldShown = game.world; show(`Landed on ${r.world.name}`, `Production ×2 · +${r.shards} shards · crate`, r.world.ore); celebrate(game.check()); env.saveNow(); markDirty(); }
        }
        if (warp.t > 1.8) { warp = null; worldShown = game.world; markDirty(); }
      }
      if (reveal) {
        reveal.t += dt;
        if (!reveal.burst && reveal.t > .95) {
          reveal.burst = true; const c = coreAt(), col = reveal.result.item ? W[reveal.result.item.world].ore : '#ffcf4a';
          burst(c.x, c.y, 40, col, 280, 'spark'); rings.push({ x: c.x, y: c.y, r: 20, vr: 320, life: .7, max: .7, color: col }); flash = .6; shakeT = .25;
          show(reveal.result.item ? reveal.result.item.name : 'Supplies', reveal.result.item ? '+6% production' : '+' + fmt(reveal.result.amount), col);
        }
        if (reveal.t > 3.2) { reveal = null; markDirty(); }
      }
      uiClock += dt; if (uiClock > .2) { uiClock = 0; refresh(); }
      const hint = $('.mn-comet-hint'); if (hint) hint.hidden = !game.comet;
    }

    // ---- Scene rendering ------------------------------------------------
    function draw() {
      if (!sc || !game) return;
      const c = sc, w = size.w, h = size.h, world = W[worldShown < 0 ? game.world : worldShown];
      c.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (shakeT > 0) c.translate((Math.random() - .5) * 6 * shakeT * 4, (Math.random() - .5) * 6 * shakeT * 4);
      const sky = c.createLinearGradient(0, 0, 0, h); sky.addColorStop(0, world.sky[0]); sky.addColorStop(1, world.sky[1]); c.fillStyle = sky; c.fillRect(-10, -10, w + 20, h + 20);
      // Stars (stretched into streaks during travel).
      const warpK = warp ? Math.sin(Math.min(1, warp.t / 1.8) * Math.PI) : 0, core = coreAt();
      for (const s of stars) {
        const x = s.x * w, y = s.y * h, a = .25 + .55 * Math.abs(Math.sin(time * s.s * .5 + s.p));
        if (warpK > .02) {
          const dx = x - core.x, dy = y - core.y, len = Math.hypot(dx, dy) || 1, l = warpK * 70 * s.r;
          c.strokeStyle = `rgba(255,255,255,${(a * .9).toFixed(2)})`; c.lineWidth = s.r; c.beginPath(); c.moveTo(x, y); c.lineTo(x + dx / len * l, y + dy / len * l); c.stroke();
        } else { c.fillStyle = `rgba(255,255,255,${a.toFixed(2)})`; c.fillRect(x, y, s.r, s.r); }
      }
      // Next world teaser in the sky.
      if (game.world + 1 < W.length && !warp) drawPlanet(c, W[game.world + 1], game.world + 1, w * .84, h * .14, Math.min(w, h) * .035, time, game.bestWorld >= game.world);
      // Ground.
      const R = w * 1.15, gy = h + R * .78, gg = c.createRadialGradient(w / 2, gy - R * .3, R * .2, w / 2, gy, R);
      gg.addColorStop(0, world.ground[0]); gg.addColorStop(1, world.ground[1]);
      c.fillStyle = gg; c.beginPath(); c.arc(w / 2, gy, R, 0, TAU); c.fill();
      c.strokeStyle = alpha(world.glow, .45); c.lineWidth = 1.5; c.beginPath(); c.arc(w / 2, gy, R, Math.PI * 1.15, Math.PI * 1.85); c.stroke();
      const crater = seeded(game.world * 31 + 7);
      for (let i = 0; i < 7; i++) { const a = Math.PI * (1.25 + crater() * .5), rr = R - 6 - crater() * 26, cx = w / 2 + Math.cos(a) * rr, cy = gy + Math.sin(a) * rr; c.fillStyle = alpha('#000000', .2); c.beginPath(); c.ellipse(cx, cy, 8 + crater() * 14, 2.5 + crater() * 3, 0, 0, TAU); c.fill(); }
      for (const m of motes) { const x = ((m.x + time * m.v) % 1) * w, y = m.y * h + Math.sin(time + m.p) * 6; c.fillStyle = alpha(world.ore, .18); c.fillRect(x, y, 1.6, 1.6); }

      // Orbits: units behind the core first, then the core, then in front.
      const units = [];
      for (let j = 0; j < 4; j++) {
        const i = game.world * 4 + j, count = game.items[i]; if (!count) continue;
        const shown = Math.min(count, 10), orbit = core.r * (1.75 + j * .38), speed = (.35 - j * .06) * (1 + game.heat * .6) * (game.buffs.some(b => b.kind === 'surge') ? 2.2 : 1);
        for (let k = 0; k < shown; k++) { const a = time * speed + k / shown * TAU + j * .8; units.push({ i, j, x: core.x + Math.cos(a) * orbit, y: core.y + Math.sin(a) * orbit * .36, z: Math.sin(a) }); }
      }
      units.sort((a, b) => a.z - b.z);
      const unitSize = j => 6.5 + j * .9;
      for (const u of units) if (u.z < 0) drawUnit(c, B[u.i].kind, u.x, u.y, unitSize(u.j) * (1 + game.overclock[u.i] * .04), world.ore, time + u.x * .01, .55 + .45 * (1 + u.z));
      for (let j = 0; j < 4; j++) { if (!game.items[game.world * 4 + j]) continue; c.strokeStyle = alpha(world.ore, .07); c.lineWidth = 1; c.beginPath(); c.ellipse(core.x, core.y, core.r * (1.75 + j * .38), core.r * (1.75 + j * .38) * .36, 0, 0, TAU); c.stroke(); }
      if (reveal) drawReveal(c, core); else drawCore(c, core, world);
      for (const u of units) if (u.z >= 0) drawUnit(c, B[u.i].kind, u.x, u.y, unitSize(u.j) * (1 + game.overclock[u.i] * .04), world.ore, time + u.x * .01, 1);

      // Comet.
      const cm = cometPos();
      if (cm) {
        const tail = c.createLinearGradient(cm.x, cm.y, cm.x - cm.dir * 90, cm.y - 6); tail.addColorStop(0, 'rgba(255,214,102,.75)'); tail.addColorStop(1, 'rgba(255,214,102,0)');
        c.strokeStyle = tail; c.lineWidth = 7; c.lineCap = 'round'; c.beginPath(); c.moveTo(cm.x, cm.y); c.lineTo(cm.x - cm.dir * 90, cm.y - 6); c.stroke(); c.lineCap = 'butt';
        const glow = c.createRadialGradient(cm.x, cm.y, 0, cm.x, cm.y, 26); glow.addColorStop(0, 'rgba(255,240,180,1)'); glow.addColorStop(.3, 'rgba(255,207,74,.8)'); glow.addColorStop(1, 'rgba(255,207,74,0)');
        c.fillStyle = glow; c.beginPath(); c.arc(cm.x, cm.y, 26, 0, TAU); c.fill();
        c.save(); c.translate(cm.x, cm.y); c.rotate(time * 2); c.fillStyle = '#fff'; c.beginPath(); for (let k = 0; k < 8; k++) { const a = k / 8 * TAU, r = k % 2 ? 3 : 9; k ? c.lineTo(Math.cos(a) * r, Math.sin(a) * r) : c.moveTo(Math.cos(a) * r, Math.sin(a) * r); } c.closePath(); c.fill(); c.restore();
      }
      // Effects.
      for (const r of rings) { c.strokeStyle = alpha(r.color, Math.max(0, r.life / r.max) * .8); c.lineWidth = 2.5; c.beginPath(); c.arc(r.x, r.y, r.r, 0, TAU); c.stroke(); }
      for (const p of particles) {
        c.globalAlpha = clamp(p.life / p.max * 1.4, 0, 1); c.fillStyle = p.color;
        if (p.kind === 'spark') { c.beginPath(); c.arc(p.x, p.y, p.size * .6, 0, TAU); c.fill(); }
        else { c.save(); c.translate(p.x, p.y); c.rotate(p.rot); c.beginPath(); c.moveTo(0, -p.size); c.lineTo(p.size * .7, 0); c.lineTo(0, p.size); c.lineTo(-p.size * .7, 0); c.closePath(); c.fill(); c.restore(); }
      }
      c.globalAlpha = 1; c.textAlign = 'center'; c.textBaseline = 'middle';
      for (const t of texts) { c.globalAlpha = clamp(t.life * 1.6, 0, 1); c.font = `600 ${t.size}px Outfit,sans-serif`; c.fillStyle = 'rgba(0,0,0,.45)'; c.fillText(t.text, t.x + 1, t.y + 1.5); c.fillStyle = t.color; c.fillText(t.text, t.x, t.y); }
      c.globalAlpha = 1;
      if (banner) {
        const k = banner.t < .25 ? banner.t / .25 : banner.t > 2.1 ? Math.max(0, (2.6 - banner.t) / .5) : 1, y = h * .76 - (1 - k) * 10;
        c.globalAlpha = k; c.font = '600 19px Outfit,sans-serif'; c.fillStyle = 'rgba(0,0,0,.5)'; c.fillText(banner.text, w / 2 + 1, y + 1.5); c.fillStyle = banner.color || '#ffffff'; c.fillText(banner.text, w / 2, y);
        if (banner.sub) { c.font = '500 12px Outfit,sans-serif'; c.fillStyle = 'rgba(255,255,255,.7)'; c.fillText(banner.sub, w / 2, y + 20); }
        c.globalAlpha = 1;
      }
      if (warpK > 0) { c.fillStyle = `rgba(255,255,255,${(Math.max(0, 1 - Math.abs(warp.t - .9) / .35) * .85).toFixed(3)})`; c.fillRect(-10, -10, w + 20, h + 20); }
      if (flash > 0) { c.fillStyle = `rgba(255,255,255,${(flash * .18).toFixed(3)})`; c.fillRect(-10, -10, w + 20, h + 20); }
    }

    function drawCore(c, core, world) {
      const bob = Math.sin(time * 1.3) * 3, x = core.x, y = core.y + bob, scale = 1 + clamp(punch, -.2, .2) * .5, R = core.r * scale, heat = game.heat;
      const surge = game.buffs.some(b => b.kind === 'surge');
      const glow = c.createRadialGradient(x, y, R * .3, x, y, R * (2.2 + heat * .6 + (surge ? .5 : 0)));
      glow.addColorStop(0, mixA(world.glow, '#ffb36b', clamp((heat - .6) / .4, 0, 1), .45 + heat * .25)); glow.addColorStop(1, alpha(world.glow, 0));
      c.fillStyle = glow; c.beginPath(); c.arc(x, y, R * 2.8, 0, TAU); c.fill();
      // Rotating dashed ring.
      c.save(); c.translate(x, y); c.rotate(time * .3); c.setLineDash([3, 9]); c.strokeStyle = alpha(world.ore, .35); c.lineWidth = 1.2; c.beginPath(); c.arc(0, 0, R * 1.35, 0, TAU); c.stroke(); c.setLineDash([]); c.restore();
      if (heat > 0) { c.strokeStyle = heat > .85 ? '#ffd28a' : alpha('#ffb36b', .4 + heat * .5); c.lineWidth = 3; c.lineCap = 'round'; c.beginPath(); c.arc(x, y, R * 1.2, -Math.PI / 2, -Math.PI / 2 + TAU * heat); c.stroke(); c.lineCap = 'butt'; }
      // Faceted crystal: six triangles shaded against a top-left light.
      const spin = time * .25, dark = mix(world.ore, '#000000', .62), light = mix(world.ore, '#ffffff', .5);
      const v = k => [x + Math.cos(spin + k * Math.PI / 3) * R, y + Math.sin(spin + k * Math.PI / 3) * R * .98];
      for (let k = 0; k < 6; k++) {
        const mid = spin + (k + .5) * Math.PI / 3, lit = .5 + .5 * (-Math.cos(mid) * .6 - Math.sin(mid) * .8);
        const [ax, ay] = v(k), [bx, by] = v(k + 1);
        c.fillStyle = mix(dark, light, clamp(lit, 0, 1)); c.beginPath(); c.moveTo(x, y); c.lineTo(ax, ay); c.lineTo(bx, by); c.closePath(); c.fill();
      }
      const inner = R * .48;
      c.fillStyle = 'rgba(255,255,255,.16)'; c.beginPath();
      for (let k = 0; k < 6; k++) { const a = spin + k * Math.PI / 3; k ? c.lineTo(x + Math.cos(a) * inner, y + Math.sin(a) * inner) : c.moveTo(x + Math.cos(a) * inner, y + Math.sin(a) * inner); }
      c.closePath(); c.fill();
      c.strokeStyle = 'rgba(255,255,255,.28)'; c.lineWidth = 1; c.beginPath();
      for (let k = 0; k < 6; k++) { const [ax, ay] = v(k); c.moveTo(x, y); c.lineTo(ax, ay); } c.stroke();
      c.strokeStyle = alpha(world.ore, .9); c.lineWidth = 1.5; c.beginPath(); for (let k = 0; k <= 6; k++) { const [ax, ay] = v(k); k ? c.lineTo(ax, ay) : c.moveTo(ax, ay); } c.stroke();
      // Glint sweeping across.
      const g = (time * .35) % 1; if (g < .25) { const gx = x - R + g / .25 * R * 2; c.save(); c.beginPath(); for (let k = 0; k <= 6; k++) { const [ax, ay] = v(k); k ? c.lineTo(ax, ay) : c.moveTo(ax, ay); } c.clip(); const sh = c.createLinearGradient(gx - 14, 0, gx + 14, 0); sh.addColorStop(0, 'rgba(255,255,255,0)'); sh.addColorStop(.5, 'rgba(255,255,255,.35)'); sh.addColorStop(1, 'rgba(255,255,255,0)'); c.fillStyle = sh; c.fillRect(gx - 14, y - R, 28, R * 2); c.restore(); }
    }

    function drawReveal(c, core) {
      const t = reveal.t, r = reveal.result, x = core.x, y = core.y;
      if (t < .95) { drawCrate(c, x, y + 10, core.r * .9, t * 14, '#c88a3a'); return; }
      const k = clamp((t - .95) / .35, 0, 1), s = core.r * (.2 + .9 * (1 - (1 - k) ** 3)) * (1 + Math.sin(t * 3) * .03);
      const col = r.item ? W[r.item.world].ore : '#ffcf4a';
      const fade = Math.min(1, (3.2 - t) / .6), L = core.r * 2.6 * k, ray = c.createRadialGradient(0, 0, core.r * .3, 0, 0, Math.max(1, L));
      ray.addColorStop(0, alpha(col, .22 * fade)); ray.addColorStop(1, alpha(col, 0));
      c.save(); c.translate(x, y); c.rotate(t * .5); c.fillStyle = ray;
      for (let i = 0; i < 12; i++) { c.rotate(TAU / 12); c.beginPath(); c.moveTo(0, 0); c.lineTo(L, -L * .09); c.lineTo(L, L * .09); c.closePath(); c.fill(); }
      c.restore();
      if (r.item) drawCollectible(c, r.item.kind, x, y, s, col, true, t);
      else { c.fillStyle = '#ffcf4a'; c.beginPath(); c.arc(x, y, s * .6, 0, TAU); c.fill(); }
    }

    function key(e) {
      if (['Space', 'Enter'].includes(e.code) && !e.repeat && !e.target.closest?.('button')) { const c = coreAt(); tapAt(c.x + (Math.random() - .5) * c.r, c.y + (Math.random() - .5) * c.r); return true; }
      const tabs = ['hardware', 'hex', 'worlds', 'vault', 'feats'], d = /^Digit([1-5])$/.exec(e.code);
      if (d) { setView(tabs[+d[1] - 1]); return true; }
      return false;
    }
    function resumeAfter(seconds) {
      if (!game || seconds < 5) return;
      // A short look away (address bar, another window) keeps full output;
      // longer absences earn at the offline rate like a closed tab.
      const near = Math.min(seconds, 300), nearGain = game.baseRate() * near; game.gain(nearGain);
      const gain = nearGain + (seconds > near ? game.offline(seconds - near) : 0); if (gain > 0) show('Welcome back', `+${fmt(gain)} mined while away`); game.offlineGain = 0; refresh();
    }
    return { mount, unmount, setGame, update, draw, key, resumeAfter, refresh: () => refresh(true) };
  };
})();
