/* Deterministic, DOM-free arcade primitives. */
(() => {
  const node = typeof module !== 'undefined' && module.exports;
  if (!node && !window.__zroNewTabDocument) return;
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const num = (v, fallback = 0) => Number.isFinite(Number(v)) ? Number(v) : fallback;

  // Circle solver shared by Merge Drop and the logo easter egg. Mass scales
  // with area. Optional tangential friction lets stacks rest instead of
  // sliding like ice; extra passes keep tall stacks from sinking.
  function physics(bodies, dt, width, height, gravity = 850, bounce = .22, contact, inset = 0, friction = 0, passes = 3) {
    dt = clamp(dt, 0, 1 / 60);
    for (const b of bodies) {
      b.vy += gravity * dt;
      const drag = Math.exp(-.3 * dt);
      b.vx *= drag; b.vy *= drag;
      b.x += b.vx * dt; b.y += b.vy * dt;
      const left = inset + b.r, right = width - inset - b.r, top = inset + b.r, bottom = height - inset - b.r;
      if (b.x < left) { b.x = left; b.vx = Math.abs(b.vx) * bounce; }
      if (b.x > right) { b.x = right; b.vx = -Math.abs(b.vx) * bounce; }
      if (b.y < top) { b.y = top; b.vy = Math.abs(b.vy) * bounce; }
      if (b.y > bottom) {
        b.y = bottom; b.vy = -Math.abs(b.vy) * bounce; b.vx *= Math.exp(-(4 + friction * 10) * dt);
        if (Math.abs(b.vy) < 10) b.vy = 0;
      }
    }
    for (let pass = 0; pass < passes; pass++) {
      for (let i = 0; i < bodies.length; i++) for (let j = i + 1; j < bodies.length; j++) {
        const a = bodies[i], b = bodies[j], dx = b.x - a.x, dy = b.y - a.y, rr = a.r + b.r;
        const squared = dx * dx + dy * dy;
        if (squared >= rr * rr) continue;
        if (pass === 0 && contact) contact(a, b);
        const distance = Math.sqrt(squared), nx = distance > .001 ? dx / distance : 1, ny = distance > .001 ? dy / distance : 0;
        const ia = 1 / (a.r * a.r), ib = 1 / (b.r * b.r), sum = ia + ib, depth = rr - distance;
        a.x -= nx * depth * ia / sum; a.y -= ny * depth * ia / sum;
        b.x += nx * depth * ib / sum; b.y += ny * depth * ib / sum;
        const speed = (b.vx - a.vx) * nx + (b.vy - a.vy) * ny;
        if (speed < 0) {
          const impulse = -(1 + bounce) * speed / sum;
          a.vx -= impulse * nx * ia; a.vy -= impulse * ny * ia;
          b.vx += impulse * nx * ib; b.vy += impulse * ny * ib;
          if (friction && pass === 0) {
            const tx = -ny, ty = nx, slip = (b.vx - a.vx) * tx + (b.vy - a.vy) * ty;
            const jt = clamp(-slip / sum, -friction * impulse, friction * impulse);
            a.vx -= jt * tx * ia; a.vy -= jt * ty * ia;
            b.vx += jt * tx * ib; b.vy += jt * ty * ib;
          }
        }
      }
      // Clamp to the walls and drop any velocity still pointing into them,
      // so a wedged body reads as resting instead of fast.
      for (const b of bodies) {
        const left = inset + b.r, right = width - inset - b.r, top = inset + b.r, bottom = height - inset - b.r;
        if (b.x <= left) { b.x = left; if (b.vx < 0) b.vx = 0; }
        if (b.x >= right) { b.x = right; if (b.vx > 0) b.vx = 0; }
        if (b.y <= top) { b.y = top; if (b.vy < 0) b.vy = 0; }
        if (b.y >= bottom) { b.y = bottom; if (b.vy > 0) b.vy = 0; }
      }
    }
  }

  // ---- Merge Drop -----------------------------------------------------
  // Eleven tiers with the size ladder of the well-known merge-drop genre
  // (radius relative to jar width), spawning only the five smallest. Points
  // for creating tier n are the nth triangular number.
  const mergeTiers = [
    { r: .0375, name: 'Pebble', color: '#7aa7ff' }, { r: .05, name: 'Moonlet', color: '#5fd0ff' }, { r: .0625, name: 'Comet', color: '#7ee0a8' },
    { r: .0875, name: 'Asteroid', color: '#c9e86b' }, { r: .1, name: 'Dwarf', color: '#ffd166' }, { r: .1125, name: 'Rock world', color: '#ffa25f' },
    { r: .13125, name: 'Ocean world', color: '#ff7a7a' }, { r: .15, name: 'Gas giant', color: '#f472b6' }, { r: .2, name: 'Ringed giant', color: '#b388ff' },
    { r: .25, name: 'Nebula', color: '#8f7bff' }, { r: .3, name: 'Star', color: '#eef1ff' },
  ];
  const mergeRadius = (level, jarWidth) => mergeTiers[clamp(level | 0, 0, mergeTiers.length - 1)].r * jarWidth;
  const mergePoints = level => { const n = clamp(level | 0, 0, mergeTiers.length - 1) + 1; return n * (n + 1) / 2; };

  const shapes = [
    [[1, 1, 1, 1]], [[1, 1], [1, 1]], [[0, 1, 0], [1, 1, 1]],
    [[0, 1, 1], [1, 1, 0]], [[1, 1, 0], [0, 1, 1]],
    [[1, 0, 0], [1, 1, 1]], [[0, 0, 1], [1, 1, 1]],
  ];
  function tetris(random = Math.random, settings = {}) {
    const start = clamp(Number(settings.startLevel) || 1, 1, 10);
    const s = { board: Array.from({ length: 20 }, () => Array(10).fill(0)), bag: [],
      piece: null, next: null, held: null, holdUsed: false, score: 0, lines: 0, over: false, startLevel: start, combo: -1, lastClear: null };
    const draw = () => {
      if (!s.bag.length) {
        s.bag = [0, 1, 2, 3, 4, 5, 6];
        for (let i = 6; i > 0; i--) {
          const j = Math.floor(random() * (i + 1));
          [s.bag[i], s.bag[j]] = [s.bag[j], s.bag[i]];
        }
      }
      return s.bag.pop();
    };
    s.level = () => s.startLevel + Math.floor(s.lines / 10);
    s.fits = (matrix, x, y) => matrix.every((row, ry) => row.every((v, rx) => !v ||
      (x + rx >= 0 && x + rx < 10 && y + ry >= 0 && y + ry < 20 && !s.board[y + ry][x + rx])));
    s.spawn = () => {
      s.holdUsed = false;
      const type = s.next === null ? draw() : s.next;
      s.next = draw(); s.piece = { matrix: shapes[type].map(row => row.slice()), type: type + 1, x: 3, y: 0 };
      s.over = !s.fits(s.piece.matrix, 3, 0);
    };
    s.hold = () => {
      if (s.over || s.holdUsed) return false;
      const type = s.piece.type - 1, previous = s.held;
      if (previous === null) s.spawn();
      else { s.piece = {matrix: shapes[previous].map(row=>row.slice()), type: previous+1, x:3, y:0}; s.over = !s.fits(s.piece.matrix,3,0); }
      s.held = type; s.holdUsed = true; return true;
    };
    s.move = (dx, dy) => {
      const p = s.piece;
      if (s.over || !s.fits(p.matrix, p.x + dx, p.y + dy)) return false;
      p.x += dx; p.y += dy; return true;
    };
    s.rotate = () => {
      if (s.over) return false;
      const p = s.piece, m = p.matrix[0].map((_, x) => p.matrix.map(row => row[x]).reverse());
      for (const kick of [0, -1, 1, -2, 2]) if (s.fits(m, p.x + kick, p.y)) {
        p.matrix = m; p.x += kick; return true;
      }
      return false;
    };
    s.lock = () => {
      if (s.over) return 0;
      const p = s.piece;
      p.matrix.forEach((row, y) => row.forEach((v, x) => { if (v) s.board[p.y + y][p.x + x] = p.type; }));
      const rows = []; s.board.forEach((row, y) => { if (row.every(v => v)) rows.push(y); });
      const rest = s.board.filter(row => row.some(v => !v)), cleared = 20 - rest.length;
      while (rest.length < 20) rest.unshift(Array(10).fill(0));
      s.combo = cleared ? s.combo + 1 : -1;
      s.lastClear = cleared ? { rows, count: cleared, combo: s.combo } : null;
      s.board = rest; s.score += [0, 100, 300, 500, 800][cleared] * s.level() + (cleared && s.combo > 0 ? 50 * s.combo * s.level() : 0);
      s.lines += cleared; s.spawn();
      return cleared;
    };
    s.drop = () => { if (s.over) return 0; while (s.move(0, 1)) s.score += 2; return s.lock(); };
    s.spawn(); return s;
  }

  // ---- Cycle Miner ----------------------------------------------------
  // Space-mining incremental. Hardware per world, overclocks, world travel,
  // a permanent hexagonal tree bought with shards, earned crates that always
  // reveal the next missing collectible (never random, never purchasable),
  // comets, combos and reboots.
  const MINER_VERSION = 3;
  const minerWorlds = [
    { id: 'terra', name: 'Terra', travel: 0, shards: 0, sky: ['#06121f', '#0f2b40'], ground: ['#1d5a4c', '#0b2520'], ore: '#5fd0ff', glow: '#4f80f5' },
    { id: 'luna', name: 'Luna', travel: 1.5e6, shards: 2, sky: ['#07080b', '#171a22'], ground: ['#777c86', '#33363d'], ore: '#d6defa', glow: '#9fb4ff' },
    { id: 'ares', name: 'Ares', travel: 2.5e10, shards: 3, sky: ['#170806', '#3b150d'], ground: ['#a4492a', '#4c1d10'], ore: '#ff9364', glow: '#ff6a3d' },
    { id: 'jove', name: 'Jove', travel: 6e14, shards: 5, sky: ['#100a1a', '#2c1838'], ground: ['#b98a55', '#5f3e22'], ore: '#ffc775', glow: '#e09a4a' },
    { id: 'helios', name: 'Helios', travel: 8e18, shards: 8, sky: ['#1b0f03', '#3f2406'], ground: ['#f0a93a', '#a3541a'], ore: '#fff3b0', glow: '#ffcf4a' },
    { id: 'void', name: 'The Void', travel: 3e23, shards: 12, sky: ['#04020a', '#150a2c'], ground: ['#40237a', '#160b30'], ore: '#cf9bff', glow: '#9b5cff' },
  ];
  const buildingNames = [
    ['Pick drone', 'Drill rig', 'Excavator', 'Refinery'],
    ['Regolith rover', 'Crater bore', 'Mass driver', 'Helium plant'],
    ['Dust crawler', 'Ice mine', 'Core tap', 'Terraformer'],
    ['Storm kite', 'Ring skimmer', 'Gas siphon', 'Ion foundry'],
    ['Solar sail', 'Dyson panel', 'Plasma siphon', 'Star forge'],
    ['Quantum probe', 'Rift miner', 'Singularity', 'Reality press'],
  ];
  const minerBuildings = buildingNames.flatMap((list, world) => list.map((name, j) => {
    const k = world * 4 + j;
    return { id: 'b' + k, name, world, kind: j, base: Math.round(15 * 8 ** k), rate: .1 * 5.4 ** k };
  }));
  const overclockAt = [1, 10, 25, 50, 100, 150, 200];
  const overclockCost = [10, 60, 600, 5e4, 5e6, 5e8, 5e10];

  const collectibleNames = [
    ['Quartz eye', 'Fossil gear', 'Copper coil', 'First chip'],
    ['Moon glass', 'Lander bolt', 'Helium vial', 'Dust crown'],
    ['Rust opal', 'Ice core', 'Rover wheel', 'Red beacon'],
    ['Storm eye', 'Ring shard', 'Amber cell', 'Ion lattice'],
    ['Sun pearl', 'Flare thread', 'Corona lens', 'Fusion heart'],
    ['Null prism', 'Rift key', 'Echo cube', 'Last signal'],
  ];
  const minerCollectibles = collectibleNames.flatMap((list, world) => list.map((name, j) => ({ id: `c${world}_${j}`, name, world, kind: j })));

  // Hexagonal tree, axial coordinates, radius 5 (91 cells). Six sectors, one
  // per axis direction; ring sets strength, cost and the world that opens it.
  const HEX_RADIUS = 5;
  const hexSectors = [
    { id: 'power', name: 'Power', color: '#5b8def' }, { id: 'touch', name: 'Touch', color: '#5fd0ff' },
    { id: 'fortune', name: 'Fortune', color: '#ffcf4a' }, { id: 'logistics', name: 'Logistics', color: '#7ee0a8' },
    { id: 'drift', name: 'Drift', color: '#b69cff' }, { id: 'discovery', name: 'Discovery', color: '#ff9364' },
  ];
  const hexRingValue = {
    power: [0, .1, .15, .22, .3, .4], touch: [0, .3, .45, .6, .8, 1], fortune: [0, .06, .08, .1, .12, .15],
    logistics: [0, .015, .02, .025, .03, .035], drift: [0, .04, .05, .06, .07, .08], discovery: [0, .1, .12, .15, .18, .22],
  };
  const hexKeystone = {
    power: ['×1.5 all production', '×2.5 all production'], touch: ['Taps add 1% of rate', 'Taps add 4% of rate'],
    fortune: ['Comet effects last 50% longer', 'Comet surges ×12 instead of ×7'], logistics: ['Overclocks cost half', 'Price growth 15% → 13%'],
    drift: ['Offline cap +6 hours', 'Offline efficiency +25%'], discovery: ['+1 shard on every arrival', 'Reboot shards ×1.5'],
  };
  const hexEffectText = {
    power: v => `+${Math.round(v * 100)}% production`, touch: v => `+${Math.round(v * 100)}% tap power`,
    fortune: v => `Comets ${Math.round(v * 100)}% more often`, logistics: v => `Hardware ${(v * 100).toFixed(1)}% cheaper`,
    drift: v => `+${Math.round(v * 100)}% offline efficiency`, discovery: v => `+${Math.round(v * 100)}% collectible power`,
  };
  const hexNodes = [];
  for (let q = -HEX_RADIUS; q <= HEX_RADIUS; q++) {
    for (let r = Math.max(-HEX_RADIUS, -q - HEX_RADIUS); r <= Math.min(HEX_RADIUS, -q + HEX_RADIUS); r++) {
      const ring = Math.max(Math.abs(q), Math.abs(r), Math.abs(q + r));
      const x = Math.sqrt(3) * (q + r / 2), y = 1.5 * r;
      const angle = (Math.atan2(y, x) + Math.PI * 2) % (Math.PI * 2);
      const sector = ring ? Math.floor(((angle + Math.PI / 6 + 1e-6) % (Math.PI * 2)) / (Math.PI / 3)) % 6 : -1;
      const keystone = ring > 0 && (q === 0 || r === 0 || q + r === 0) && (ring === 3 || ring === 5);
      const cost = ring ? [0, 1, 2, 3, 5, 8][ring] * (keystone ? 3 : 1) : 0;
      const kind = sector < 0 ? null : hexSectors[sector].id;
      const detail = !kind ? 'Network root' : keystone ? hexKeystone[kind][ring === 3 ? 0 : 1] : hexEffectText[kind](hexRingValue[kind][ring]);
      hexNodes.push({ id: `h${q}_${r}`, q, r, ring, sector, kind, keystone, x, y, cost, detail });
    }
  }
  const hexIndex = new Map(hexNodes.map(n => [n.id, n]));
  const hexNeighbors = id => {
    const n = hexIndex.get(id); if (!n) return [];
    return [[1, 0], [1, -1], [0, -1], [-1, 0], [-1, 1], [0, 1]].map(([dq, dr]) => `h${n.q + dq}_${n.r + dr}`).filter(k => hexIndex.has(k));
  };

  const achievementDefs = [
    ...[[1, 'First tap'], [100, 'Warm hands'], [1000, 'Tapper'], [10000, 'Machine hands']]
      .map(([n, name], i) => ({ id: 'tap' + i, name, detail: `Tap ${n.toLocaleString('en-US')} times`, test: s => s.taps >= n })),
    ...[1e3, 1e6, 1e9, 1e12, 1e15, 1e18, 1e21, 1e24].map((n, i) => ({ id: 'mined' + i,
      name: ['Spark', 'Seam', 'Motherlode', 'Mountain', 'Continent', 'Planet', 'Star', 'Galaxy'][i], detail: `Mine 1${['K', 'M', 'B', 'T', 'Qa', 'Qi', 'Sx', 'Sp'][i]} cycles in total`, test: s => s.lifetime >= n })),
    ...[10, 50, 100, 250, 500, 1000].map((n, i) => ({ id: 'own' + i, name: ['Crew', 'Squad', 'Fleet', 'Armada', 'Empire', 'Swarm'][i], detail: `Own ${n} machines at once`, test: s => s.items.reduce((a, b) => a + b, 0) >= n })),
    ...minerWorlds.slice(1).map((w, i) => ({ id: 'world' + (i + 1), name: `Reach ${w.name}`, detail: `Land on ${w.name}`, test: s => s.bestWorld >= i + 1 })),
    ...[1, 10, 50, 200].map((n, i) => ({ id: 'comet' + i, name: ['Stargazer', 'Comet chaser', 'Meteor hand', 'Sky miner'][i], detail: `Catch ${n} comets`, test: s => s.comets >= n })),
    ...[1, 12, 24].map((n, i) => ({ id: 'crate' + i, name: ['Unboxed', 'Curator', 'Complete vault'][i], detail: `Find ${n} collectibles`, test: s => s.found.length >= n })),
    ...[1, 3, 10].map((n, i) => ({ id: 'reboot' + i, name: ['New beginning', 'Cycle of cycles', 'Eternal'][i], detail: `Reboot ${n} times`, test: s => s.reboots >= n })),
    ...[1, 10, 30, 60, 90].map((n, i) => ({ id: 'hex' + i, name: ['Root access', 'Branching', 'Lattice', 'Hive mind', 'Every cell'][i], detail: `Install ${n} hex node${n > 1 ? 's' : ''}`, test: s => s.hex.length - 1 >= n })),
    { id: 'heat', name: 'Overheat', detail: 'Max out tap heat', test: s => s.peakHeat >= 1 },
  ];

  // Seconds-based model: every value in state is JSON-safe for saves.
  function factory(data = {}, random = Math.random) {
    const legacy = data && Object.keys(data).length && num(data.v) !== MINER_VERSION;
    if (legacy) data = { legacyBonus: true };
    const s = {
      v: MINER_VERSION,
      energy: Math.max(0, num(data.energy)), runTotal: Math.max(0, num(data.runTotal)), lifetime: Math.max(0, num(data.lifetime)),
      taps: Math.max(0, num(data.taps) | 0), tapCrate: Math.max(0, num(data.tapCrate) | 0),
      items: minerBuildings.map((_, i) => Math.max(0, num(data.items?.[i]) | 0)),
      overclock: minerBuildings.map((_, i) => clamp(num(data.overclock?.[i]) | 0, 0, overclockAt.length)),
      world: clamp(num(data.world) | 0, 0, minerWorlds.length - 1), bestWorld: clamp(num(data.bestWorld) | 0, 0, minerWorlds.length - 1),
      shards: Math.max(0, num(data.shards) | 0), hex: [], found: [], crates: Math.max(0, num(data.crates) | 0),
      achievements: [], comets: Math.max(0, num(data.comets) | 0), reboots: Math.max(0, num(data.reboots) | 0),
      buffs: [], cometIn: num(data.cometIn, 90), comet: null, heat: 0, peakHeat: Math.max(0, num(data.peakHeat)),
      playTime: Math.max(0, num(data.playTime)), runTime: Math.max(0, num(data.runTime)),
      lastSaved: num(data.lastSaved) || Date.now(), offlineGain: 0,
    };
    s.bestWorld = Math.max(s.bestWorld, s.world);
    s.hex = ['h0_0', ...new Set((Array.isArray(data.hex) ? data.hex : []).filter(id => hexIndex.has(id) && id !== 'h0_0'))];
    s.found = [...new Set((Array.isArray(data.found) ? data.found : []).filter(id => minerCollectibles.some(c => c.id === id)))];
    s.achievements = Array.isArray(data.achievements) ? [...new Set(data.achievements.filter(id => achievementDefs.some(a => a.id === id)))] : [];
    if (Array.isArray(data.buffs)) s.buffs = data.buffs.filter(b => b && ['surge', 'frenzy'].includes(b.kind)).map(b => ({ kind: b.kind, mult: Math.max(1, num(b.mult, 1)), t: clamp(num(b.t), 0, 600), max: clamp(num(b.max, b.t), 1, 600) }));
    if (data.comet && num(data.comet.ttl) > 0) s.comet = { ttl: clamp(num(data.comet.ttl), 0, 14), seed: num(data.comet.seed) };
    if (data.legacyBonus) { s.crates = 3; s.legacy = true; }
    else if (data.legacy) s.legacy = true;

    const owns = id => s.hex.includes(id);
    const hexSum = kind => s.hex.reduce((sum, id) => { const n = hexIndex.get(id); return n && n.kind === kind && !n.keystone ? sum + hexRingValue[kind][n.ring] : sum; }, 0);
    const key = (kind, ring) => s.hex.some(id => { const n = hexIndex.get(id); return n && n.keystone && n.kind === kind && n.ring === ring; });
    s.hasKey = key;
    s.growth = () => key('logistics', 5) ? 1.13 : 1.15;
    s.discount = () => s.hex.reduce((m, id) => { const n = hexIndex.get(id); return n && n.kind === 'logistics' && !n.keystone ? m * (1 - hexRingValue.logistics[n.ring]) : m; }, 1);
    s.buffMult = kind => s.buffs.reduce((m, b) => b.kind === kind ? m * b.mult : m, 1);
    s.collectibleMult = () => {
      const per = .06 * (1 + hexSum('discovery'));
      const sets = minerWorlds.filter((_, w) => minerCollectibles.filter(c => c.world === w).every(c => s.found.includes(c.id))).length;
      return (1 + s.found.length * per) * 1.25 ** sets;
    };
    s.multiplier = () => (1 + s.achievements.length * .01) * 2 ** s.world * (1 + hexSum('power')) *
      (key('power', 3) ? 1.5 : 1) * (key('power', 5) ? 2.5 : 1) * s.collectibleMult() * (s.legacy ? 1.1 : 1);
    s.buildingRate = i => minerBuildings[i].rate * s.items[i] * 2 ** s.overclock[i];
    s.baseRate = () => minerBuildings.reduce((sum, _, i) => sum + s.buildingRate(i), 0) * s.multiplier();
    s.rate = () => s.baseRate() * s.buffMult('surge');
    s.clickPower = () => {
      const pct = (key('touch', 3) ? .01 : 0) + (key('touch', 5) ? .04 : 0);
      return ((1 + hexSum('touch')) * 2 ** s.overclock[0] * s.multiplier() + s.baseRate() * pct) * (1 + s.heat) * s.buffMult('frenzy');
    };
    s.unlocked = i => minerBuildings[i].world <= s.world;
    s.cost = (i, n = 1) => {
      const g = s.growth(), first = minerBuildings[i].base * g ** s.items[i] * s.discount();
      return Math.ceil(n === 1 ? first : first * (g ** n - 1) / (g - 1));
    };
    s.affordable = i => {
      if (!s.unlocked(i)) return 0;
      const g = s.growth(), first = minerBuildings[i].base * g ** s.items[i] * s.discount();
      return Math.max(0, Math.floor(Math.log(s.energy * (g - 1) / first + 1) / Math.log(g)));
    };
    s.buy = (i, n = 1) => {
      if (!s.unlocked(i)) return false;
      if (n === 'max') n = s.affordable(i);
      n = Math.max(0, n | 0); if (!n) return false;
      const cost = s.cost(i, n); if (s.energy < cost) return false;
      s.energy -= cost; s.items[i] += n; s.check(); return true;
    };
    s.overclockCost = i => { const lv = s.overclock[i]; return lv >= overclockAt.length ? Infinity : Math.ceil(minerBuildings[i].base * overclockCost[lv] * (key('logistics', 3) ? .5 : 1)); };
    s.overclockReady = i => s.overclock[i] < overclockAt.length && s.items[i] >= overclockAt[s.overclock[i]];
    s.buyOverclock = i => { if (!s.overclockReady(i)) return false; const c = s.overclockCost(i); if (s.energy < c) return false; s.energy -= c; s.overclock[i]++; s.check(); return true; };
    s.gain = n => { if (!(n > 0)) return; s.energy += n; s.runTotal += n; s.lifetime += n; };
    s.tap = () => {
      s.heat = clamp(s.heat + .05, 0, 1); s.peakHeat = Math.max(s.peakHeat, s.heat); s.heatIdle = 0;
      const n = s.clickPower(); s.gain(n); s.taps++;
      let crate = false;
      if (s.nextCollectible() && ++s.tapCrate >= 1000) { s.tapCrate = 0; s.crates++; crate = true; }
      return { amount: n, crate, achievements: s.check() };
    };
    s.cometInterval = random => (100 + random() * 160) / (1 + hexSum('fortune'));
    s.tick = (dt, rnd = random) => {
      dt = clamp(num(dt), 0, 28800);
      s.playTime += dt; s.runTime += dt;
      s.gain(s.rate() * dt);
      s.heatIdle = (s.heatIdle || 0) + dt; s.heat = Math.max(0, s.heat - dt * (s.heatIdle > .6 ? .55 : .1));
      for (const b of s.buffs) b.t -= dt; s.buffs = s.buffs.filter(b => b.t > 0);
      if (s.comet) { s.comet.ttl -= dt; if (s.comet.ttl <= 0) { s.comet = null; s.cometIn = s.cometInterval(rnd); } }
      else { s.cometIn -= dt; if (s.cometIn <= 0) s.comet = { ttl: 13, seed: rnd() }; }
      return s.check();
    };
    s.catchComet = (rnd = random) => {
      if (!s.comet) return null;
      s.comet = null; s.comets++; s.cometIn = s.cometInterval(rnd);
      const long = key('fortune', 3) ? 1.5 : 1, roll = rnd(), crateChance = .08 * (1 + hexSum('discovery'));
      let effect;
      if (roll < crateChance) { s.crates++; effect = { kind: 'crate', label: 'Crate found' }; }
      else if (roll < .5) { const mult = key('fortune', 5) ? 12 : 7, t = 40 * long; s.buffs.push({ kind: 'surge', mult, t, max: t }); effect = { kind: 'surge', label: `Surge ×${mult}`, t }; }
      else if (roll < .86) { const amount = Math.max(25, Math.min(s.energy * .15, s.baseRate() * 900)); s.gain(amount); effect = { kind: 'windfall', label: 'Windfall', amount }; }
      else { const t = 13 * long; s.buffs.push({ kind: 'frenzy', mult: 25, t, max: t }); effect = { kind: 'frenzy', label: 'Tap frenzy ×25', t }; }
      effect.achievements = s.check(); return effect;
    };
    // Earned crates reveal the next missing collectible from opened worlds,
    // in a fixed order. Nothing is random and nothing can be bought. Shards
    // come only from arrivals and reboots, so the hex tree spans many runs.
    s.nextCollectible = () => minerCollectibles.find(c => c.world <= s.bestWorld && !s.found.includes(c.id)) || null;
    s.openCrate = () => {
      if (!s.crates) return null;
      s.crates--; const item = s.nextCollectible();
      if (item) { s.found.push(item.id); s.check(); return { item }; }
      // Vault complete for every opened world: pay out supplies instead.
      const amount = Math.max(50, s.baseRate() * 300); s.gain(amount); return { amount };
    };
    s.travelCost = () => s.world + 1 < minerWorlds.length ? minerWorlds[s.world + 1].travel : Infinity;
    s.travel = () => {
      const cost = s.travelCost(); if (s.energy < cost) return false;
      s.energy -= cost; s.world++; s.bestWorld = Math.max(s.bestWorld, s.world);
      const shards = minerWorlds[s.world].shards + (key('discovery', 3) ? 1 : 0);
      s.shards += shards; s.crates++; s.check(); return { world: minerWorlds[s.world], shards };
    };
    s.hexState = id => {
      const n = hexIndex.get(id); if (!n) return 'none';
      if (owns(id)) return 'owned';
      if (n.ring - 1 > s.bestWorld) return 'sealed';
      if (!hexNeighbors(id).some(owns)) return 'locked';
      return s.shards >= n.cost ? 'ready' : 'open';
    };
    s.buyHex = id => { if (s.hexState(id) !== 'ready') return false; s.shards -= hexIndex.get(id).cost; s.hex.push(id); s.check(); return true; };
    s.offlineCap = () => (2 + (key('drift', 3) ? 6 : 0)) * 3600;
    s.offlineEfficiency = () => Math.min(1, .1 + hexSum('drift') + (key('drift', 5) ? .25 : 0));
    s.offline = seconds => {
      const t = clamp(num(seconds), 0, s.offlineCap()), n = s.baseRate() * t * s.offlineEfficiency();
      s.gain(n); s.offlineGain = n; return n;
    };
    s.rebootGain = () => {
      if (s.runTotal < 1e12) return 0;
      const base = (Math.log10(s.runTotal) - 10) ** 2;
      return Math.floor(base * (key('discovery', 5) ? 1.5 : 1));
    };
    s.reboot = () => {
      const gain = s.rebootGain(); if (!gain) return false;
      s.shards += gain; s.reboots++; s.energy = s.runTotal = s.runTime = 0; s.world = 0; s.heat = 0;
      s.items = minerBuildings.map(() => 0); s.overclock = minerBuildings.map(() => 0); s.buffs = [];
      s.check(); return gain;
    };
    s.check = () => { const before = s.achievements.length; for (const a of achievementDefs) if (!s.achievements.includes(a.id) && a.test(s)) s.achievements.push(a.id); return s.achievements.slice(before); };
    s.check();
    return s;
  }

  function snake(data={}) {
    const s={body:[{x:10,y:12},{x:9,y:12},{x:8,y:12}],direction:{x:1,y:0},queued:null,food:{x:15,y:12},score:0,best:0,elapsed:0,over:false};
    s.turn=(x,y)=>{if(s.queued||x===-s.direction.x&&y===-s.direction.y)return false;s.queued={x,y};return true;};
    s.interval=()=>Math.max(.065,.17-s.score*.002);
    s.placeFood=()=>{const occupied=new Set(s.body.map(p=>p.y*20+p.x));const free=[];for(let i=0;i<400;i++)if(!occupied.has(i))free.push(i);if(!free.length){s.over=true;return;}const cell=free[(s.score*73+17)%free.length];s.food={x:cell%20,y:Math.floor(cell/20)};};
    s.step=dt=>{if(s.over)return false;s.elapsed+=clamp(dt,0,.05);const interval=s.interval();if(s.elapsed<interval)return false;s.elapsed-=interval;
      if(s.queued){s.direction=s.queued;s.queued=null;}const head={x:s.body[0].x+s.direction.x,y:s.body[0].y+s.direction.y};const eat=head.x===s.food.x&&head.y===s.food.y;
      const collision=s.body.slice(0,eat?s.body.length:-1).some(p=>p.x===head.x&&p.y===head.y);
      if(head.x<0||head.x>=20||head.y<0||head.y>=20||collision){s.over=true;return false;}
      s.prev=s.body.map(p=>({x:p.x,y:p.y}));
      s.body.unshift(head);if(eat){s.score++;s.best=Math.max(s.best,s.score);s.placeFood();}else s.body.pop();
      return eat?'eat':true;
    };
    for(const key of ['body','direction','queued','food','score','best','elapsed','over'])if(Object.hasOwn(data,key))s[key]=JSON.parse(JSON.stringify(data[key]));
    return s;
  }

  const suffixes = ['', 'K', 'M', 'B', 'T', 'Qa', 'Qi', 'Sx', 'Sp', 'Oc', 'No', 'Dc', 'Ud', 'Dd', 'Td'];
  const fmt = n => {
    n = Number(n) || 0; if (n < 0) return '-' + fmt(-n);
    if (n < 1000) return n < 10 && n % 1 ? n.toFixed(1) : Math.floor(n).toLocaleString('en-US');
    const tier = Math.min(suffixes.length - 1, Math.floor(Math.log10(n) / 3));
    if (tier >= suffixes.length - 1 && n >= 1e45) return n.toExponential(2).replace('e+', 'e');
    const v = n / 10 ** (tier * 3);
    return (v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)) + suffixes[tier];
  };

  const api = { clamp, fmt, physics, tetris, factory, snake, shapes, mergeTiers, mergeRadius, mergePoints,
    minerWorlds, minerBuildings, minerCollectibles, overclockAt, hexNodes, hexSectors, hexNeighbors, achievementDefs, MINER_VERSION };
  if (node) module.exports = api;
  else Object.defineProperty(window, '__zroArcade', { value: api, configurable: true });
})();
