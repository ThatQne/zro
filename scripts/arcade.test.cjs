const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { readFileSync } = require('node:fs');
const { resolve } = require('node:path');
const source = readFileSync(resolve(__dirname, '../src-tauri/src/browser/arcade_core.js'), 'utf8');
const context = { module: { exports: {} } };
vm.runInNewContext(source, context);
const {
  fmt, physics, tetris, factory, snake, mergeTiers, mergeRadius, mergePoints,
  minerWorlds, minerBuildings, minerCollectibles, overclockAt, hexNodes, hexSectors, hexNeighbors, achievementDefs, MINER_VERSION,
} = context.module.exports;
const fixed = (...values) => { let i = 0; return () => values[Math.min(i++, values.length - 1)]; };
const roundTrip = s => factory(JSON.parse(JSON.stringify(s)));
const same = (a, b, msg) => assert.equal(JSON.stringify(a), JSON.stringify(b), msg);

test('arcade core exits immediately on websites', () => {
  const window = {};
  vm.runInNewContext(source, { location: { href: 'https://example.com/' }, window });
  assert.equal(window.__zroArcade, undefined);
});

test('circle solver is bounded, finite and clamps long frame gaps', () => {
  const bodies = Array.from({ length: 36 }, (_, i) => ({ x: 180, y: 90, vx: i % 2 ? 200 : -200, vy: 0, r: 14 }));
  for (let i = 0; i < 1200; i++) physics(bodies, 1 / 120, 360, 520, 850, .12, null, 12, .45, 4);
  for (const b of bodies) {
    assert.ok(Object.values(b).every(Number.isFinite));
    assert.ok(b.x >= 26 && b.x <= 334 && b.y >= 26 && b.y <= 494);
  }
  const a = { x: 100, y: 100, vx: 10, vy: 10, r: 15 }, b = { ...a };
  physics([a], 500, 360, 520); physics([b], 1 / 60, 360, 520); assert.deepEqual(a, b);
});

test('circle contacts fire once per frame despite extra stabilization passes', () => {
  const a = { x: 100, y: 100, vx: 100, vy: 0, r: 15 }, b = { x: 125, y: 100, vx: -100, vy: 0, r: 15 };
  let contacts = 0; physics([a, b], 1 / 120, 360, 520, 0, 1, () => contacts++, 0, .5, 5);
  assert.equal(contacts, 1); assert.ok(a.vx < 0 && b.vx > 0); assert.ok(b.x - a.x >= 30 - 1e-6);
});

test('friction lets a resting stack settle instead of sliding', () => {
  const run = friction => {
    const base = { x: 180, y: 500, vx: 0, vy: 0, r: 20 }, top = { x: 186, y: 462, vx: 0, vy: 0, r: 20 };
    for (let i = 0; i < 240; i++) physics([base, top], 1 / 120, 360, 520, 980, .06, null, 0, friction, 4);
    return Math.abs(top.x - 186) + Math.abs(base.x - 180);
  };
  assert.ok(run(.45) < run(0), 'friction reduces sideways drift');
});

test('bodies pinned against a wall carry no velocity into it', () => {
  const floor = { x: 26, y: 533, vx: 0, vy: 0, r: 12 }, top = { x: 40, y: 505, vx: 0, vy: 0, r: 20 };
  for (let i = 0; i < 600; i++) physics([floor, top], 1 / 120, 360, 560, 980, .06, null, 14, .45, 4);
  assert.ok(Math.hypot(floor.vx, floor.vy) < 12 && Math.hypot(top.vx, top.vy) < 12, 'a wedged pile reads as resting');
});

test('Merge Drop follows the merge-drop size ladder and triangular scoring', () => {
  assert.equal(mergeTiers.length, 11);
  for (let i = 1; i < mergeTiers.length; i++) assert.ok(mergeTiers[i].r > mergeTiers[i - 1].r, 'every tier is larger');
  assert.equal(mergeTiers.at(-1).r / mergeTiers[0].r, 8, 'largest is eight times the smallest');
  assert.equal(mergeRadius(0, 332), .0375 * 332); assert.equal(mergeRadius(10, 400), 120); assert.equal(mergeRadius(99, 100), 30);
  assert.ok(mergeRadius(4, 332) * 2 < 332 / 4, 'spawn tiers stay small enough to stack');
  assert.deepEqual([0, 1, 2, 3, 10].map(mergePoints), [1, 3, 6, 10, 66]);
  assert.ok(new Set(mergeTiers.map(t => t.name)).size === 11);
});

test('number formatting uses short scale suffixes', () => {
  assert.deepEqual([0, 5.5, 999, 1234, 12345, 1.5e6, 2.25e15, 1e44].map(fmt), ['0', '5.5', '999', '1.23K', '12.3K', '1.50M', '2.25Qa', '100Td']);
  assert.equal(fmt(-2500), '-2.50K'); assert.equal(fmt(NaN), '0');
});

test('blocks honors starting level, uses a seven-piece bag and clears rows', () => {
  const game = tetris(() => .3, { startLevel: 6 }), types = [];
  assert.equal(game.level(), 6);
  for (let i = 0; i < 7; i++) { types.push(game.piece.type); game.spawn(); }
  assert.equal(new Set(types).size, 7);
  game.board[19].fill(1); game.board[19][9] = 0; game.piece = { matrix: [[1]], type: 1, x: 9, y: 0 };
  assert.equal(game.drop(), 1); assert.equal(game.lines, 1); assert.equal(game.score, 638); assert.equal(game.board.length, 20);
  same(game.lastClear, { rows: [19], count: 1, combo: 0 });
});

test('blocks rewards back-to-back clears with a combo bonus', () => {
  const game = tetris(() => .3);
  const clearOne = () => { game.board[19].fill(1); game.board[19][0] = 0; game.piece = { matrix: [[1]], type: 1, x: 0, y: 19 }; return game.lock(); };
  assert.equal(clearOne(), 1); assert.equal(game.combo, 0); const first = game.score;
  assert.equal(clearOne(), 1); assert.equal(game.combo, 1); assert.equal(game.score - first, 100 + 50);
  game.piece = { matrix: [[1]], type: 1, x: 0, y: 0 }; game.lock(); assert.equal(game.combo, -1); assert.equal(game.lastClear, null);
});

test('blocks rejects movement after game over and keeps live methods on hydration', () => {
  const game = tetris(); game.move(-1, 0); game.drop(); const saved = JSON.parse(JSON.stringify(game));
  const restored = tetris();
  for (const key of Object.keys(restored)) if (typeof restored[key] !== 'function' && Object.hasOwn(saved, key)) restored[key] = saved[key];
  assert.equal(typeof restored.move, 'function'); assert.equal(restored.move(0, 1), true);
  restored.board.forEach(row => row.fill(1)); restored.spawn(); assert.equal(restored.over, true);
  assert.equal(restored.move(0, 1), false); assert.equal(restored.rotate(), false); assert.equal(restored.drop(), 0);
});

test('hold can be used once per piece and persists through snapshots', () => {
  const s = tetris(() => .5), type = s.piece.type;
  assert.equal(s.hold(), true); assert.equal(s.held, type - 1); assert.equal(s.hold(), false);
  s.drop(); assert.equal(s.holdUsed, false); assert.equal(s.hold(), true); assert.equal(s.piece.type, type);
  const data = JSON.parse(JSON.stringify(s)), restored = tetris(); Object.assign(restored, data);
  assert.equal(restored.held, s.held); assert.equal(restored.holdUsed, true); assert.equal(restored.hold(), false);
});

test('snake rejects reversal, grows, reports eats, keeps the previous trail and restores', () => {
  const s = snake();
  assert.equal(s.turn(-1, 0), false); assert.equal(s.turn(0, -1), true); assert.equal(s.turn(0, 1), false);
  let result; for (let i = 0; i < 4; i++) result = s.step(.05) || result;
  assert.equal(result, true); assert.equal(s.body[0].y, 11); assert.equal(s.prev[0].y, 12, 'previous positions drive smooth motion');
  s.food = { x: 10, y: 10 }; const results = []; for (let i = 0; i < 4; i++) results.push(s.step(.05));
  assert.ok(results.includes('eat')); assert.equal(s.score, 1); assert.equal(s.body.length, 4);
  assert.ok(s.interval() < .17, 'speed rises with score');
  const restored = snake(JSON.parse(JSON.stringify(s))); assert.equal(JSON.stringify(restored.body), JSON.stringify(s.body));
  for (let i = 0; i < 100; i++) restored.step(.05); assert.equal(restored.over, true);
});

test('arcade hibernation snapshots remain bounded and use version two', () => {
  const capture = readFileSync(resolve(__dirname, '../src-tauri/src/browser/sleep_capture.js'), 'utf8');
  const busy = factory({ v: MINER_VERSION, energy: 1e30, items: minerBuildings.map(() => 200), overclock: minerBuildings.map(() => 7),
    hex: hexNodes.map(n => n.id), found: minerCollectibles.map(c => c.id), world: 5, bestWorld: 5 });
  const snapshot = vm.runInNewContext(capture, {
    __zroNewTabDocument: true, location: { href: 'http://tauri.localhost/newtab.html' }, scrollX: 0, scrollY: 45,
    __zroArcadeSave: () => ({ version: 2, selected: 'factory', games: { factory: JSON.parse(JSON.stringify(busy)) } }),
  });
  assert.equal(snapshot.arcade.version, 2); assert.equal(snapshot.y, 45);
  assert.ok(Array.isArray(snapshot.forms) && Array.isArray(snapshot.scrollers)); assert.ok(JSON.stringify(snapshot).length < 32768);
});

test('miner content: six worlds, four machines each, collectibles and achievements', () => {
  assert.equal(minerWorlds.length, 6); assert.equal(minerBuildings.length, 24); assert.equal(minerCollectibles.length, 24);
  assert.equal(new Set(minerBuildings.map(b => b.name)).size, 24);
  for (let i = 1; i < minerBuildings.length; i++) {
    assert.ok(minerBuildings[i].base > minerBuildings[i - 1].base && minerBuildings[i].rate > minerBuildings[i - 1].rate);
    assert.ok(minerBuildings[i].rate / minerBuildings[i].base < minerBuildings[i - 1].rate / minerBuildings[i - 1].base, 'later machines are pricier per cycle');
  }
  for (let i = 2; i < minerWorlds.length; i++) assert.ok(minerWorlds[i].travel > minerWorlds[i - 1].travel * 1000);
  assert.equal(achievementDefs.length, 39); assert.equal(new Set(achievementDefs.map(a => a.id)).size, 39);
});

test('miner starts small, buys machines with rising prices and locks later worlds', () => {
  const s = factory();
  assert.equal(s.v, MINER_VERSION); assert.equal(s.rate(), 0); assert.equal(s.clickPower(), 1);
  const tap = s.tap(); assert.equal(tap.amount, 1.05, 'first tap already carries a little heat'); assert.ok(tap.achievements.includes('tap0'));
  assert.equal(s.buy(0), false, 'cannot afford the first drone');
  s.gain(1000);
  const first = s.cost(0); assert.equal(first, 15); assert.equal(s.buy(0), true); assert.ok(s.cost(0) > first);
  assert.ok(s.rate() > 0);
  assert.equal(s.unlocked(4), false); assert.equal(s.buy(4), false, 'Luna machines need Luna');
  const before = s.items[0], affordable = s.affordable(0); assert.ok(affordable > 1);
  assert.equal(s.buy(0, 'max'), true); assert.equal(s.items[0], before + affordable); assert.ok(s.energy < s.cost(0));
  assert.equal(s.cost(0, 10) > s.cost(0) * 10, true, 'bulk price compounds');
});

test('overclocks need a machine count, cost cycles and double that machine', () => {
  const s = factory(); s.gain(1e9);
  assert.equal(s.overclockReady(0), false); s.buy(0);
  assert.equal(s.overclockReady(0), true); const rate = s.buildingRate(0), tap = s.clickPower();
  assert.equal(s.buyOverclock(0), true); assert.equal(s.buildingRate(0), rate * 2); assert.ok(s.clickPower() > tap, 'first machine overclock also boosts taps');
  assert.equal(s.overclockReady(0), false, `next overclock needs ${overclockAt[1]} machines`);
  s.items[0] = 10; assert.equal(s.overclockReady(0), true);
  s.energy = 0; assert.equal(s.buyOverclock(0), false);
});

test('world travel costs cycles and grants production, shards and a crate', () => {
  const s = factory(); s.items[0] = 10; const rate = s.rate();
  assert.equal(s.travel(), false); s.gain(minerWorlds[1].travel);
  const landed = s.travel();
  assert.equal(landed.world.id, 'luna'); assert.equal(landed.shards, minerWorlds[1].shards);
  assert.equal(s.world, 1); assert.equal(s.bestWorld, 1); assert.equal(s.crates, 1); assert.equal(s.shards, 2);
  assert.ok(s.rate() >= rate * 2, 'each world doubles production');
  assert.equal(s.unlocked(4), true); assert.ok(s.achievements.includes('world1'));
  const last = factory({ v: MINER_VERSION, world: 5 }); assert.equal(last.travelCost(), Infinity); assert.equal(last.travel(), false);
});

test('crates reveal collectibles in a fixed order, never beyond opened worlds, never random', () => {
  const a = factory({ v: MINER_VERSION, crates: 4 }), b = factory({ v: MINER_VERSION, crates: 4 });
  const opened = [];
  for (let i = 0; i < 4; i++) { const x = a.openCrate(), y = b.openCrate(); assert.equal(x.item.id, y.item.id); opened.push(x.item.id); }
  assert.deepEqual(opened, ['c0_0', 'c0_1', 'c0_2', 'c0_3']);
  assert.equal(a.openCrate(), null, 'no crates left');
  a.crates = 1; const rate = a.baseRate(), result = a.openCrate();
  assert.equal(result.item, undefined, 'Luna items need a landing first'); assert.ok(result.amount >= 50);
  assert.equal(a.shards, 0, 'vault overflow never pays shards');
  assert.ok(a.collectibleMult() > 1.24 * 1.06 ** 0, 'a full world set adds its bonus');
  void rate;
});

test('tap crates arrive every 1000 taps only while a collectible is still missing', () => {
  const s = factory();
  let crates = 0; for (let i = 0; i < 1000; i++) if (s.tap().crate) crates++;
  assert.equal(crates, 1); assert.equal(s.crates, 1);
  s.found = minerCollectibles.filter(c => c.world === 0).map(c => c.id);
  for (let i = 0; i < 1000; i++) assert.equal(s.tap().crate, false);
});

test('tap heat builds with rapid taps and cools when idle', () => {
  const s = factory();
  for (let i = 0; i < 10; i++) s.tap(); assert.ok(s.heat > .45 && s.heat < .55);
  const hot = s.clickPower(); s.tick(.3); assert.ok(s.heat < .5 && s.heat > .45, 'slow decay right after a tap');
  s.tick(3); assert.equal(s.heat, 0); assert.ok(s.clickPower() < hot);
  for (let i = 0; i < 25; i++) s.tap(); assert.equal(s.heat, 1); assert.ok(s.achievements.includes('heat'));
});

test('comets spawn on a timer and pay one of four effects', () => {
  const s = factory({ v: MINER_VERSION, cometIn: 5 }); s.items[0] = 5;
  s.tick(4, fixed(.5)); assert.equal(s.comet, null); s.tick(2, fixed(.5)); assert.ok(s.comet && s.comet.ttl === 13);
  s.tick(14, fixed(0)); assert.equal(s.comet, null, 'missed comets expire'); assert.ok(s.cometIn >= 100 && s.cometIn <= 260);
  const effects = [.01, .3, .7, .95].map(roll => { const g = factory({ v: MINER_VERSION, comet: { ttl: 5, seed: 0 } }); g.items[0] = 5; return [g, g.catchComet(fixed(.5, roll))]; });
  same(effects.map(([, e]) => e.kind), ['crate', 'surge', 'windfall', 'frenzy']);
  const [surged, surge] = effects[1]; assert.equal(surged.rate(), surged.baseRate() * 7); assert.equal(surge.t, 40);
  const [frenzied] = effects[3]; assert.equal(frenzied.buffMult('frenzy'), 25);
  surged.tick(41); assert.equal(surged.buffs.length, 0, 'buffs expire');
  assert.equal(effects[0][0].crates, 1); assert.ok(effects[2][0].energy >= 25);
  assert.equal(factory().catchComet(), null);
});

test('hex tree: 91 cells, 12 keystones, ring gating by world and adjacency', () => {
  assert.equal(hexNodes.length, 91); assert.equal(hexSectors.length, 6);
  assert.equal(hexNodes.filter(n => n.keystone).length, 12);
  assert.equal(hexNodes.reduce((sum, n) => sum + n.cost, 0), 576);
  for (const sector of hexSectors) assert.equal(hexNodes.filter(n => n.kind === sector.id).length, 15);
  assert.equal(hexNeighbors('h0_0').length, 6); assert.equal(hexNeighbors('h5_0').length, 3);
  const s = factory({ v: MINER_VERSION, shards: 20 });
  assert.equal(s.hexState('h0_0'), 'owned');
  const ring1 = hexNodes.find(n => n.ring === 1 && n.kind === 'power'), ring2 = hexNodes.find(n => n.ring === 2 && hexNeighbors(n.id).includes(ring1.id));
  assert.equal(s.hexState(ring2.id), 'sealed', 'ring 2 opens on Luna');
  assert.equal(s.hexState(ring1.id), 'ready');
  const before = s.multiplier(); assert.equal(s.buyHex(ring1.id), true); assert.equal(s.shards, 19); assert.ok(s.multiplier() > before);
  assert.equal(s.buyHex(ring1.id), false, 'cannot buy twice');
  s.bestWorld = 1; assert.equal(s.hexState(ring2.id), 'ready');
  const far = hexNodes.find(n => n.ring === 2 && !hexNeighbors(n.id).some(id => s.hex.includes(id)));
  assert.equal(s.hexState(far.id), 'locked', 'needs a connected neighbour');
  s.shards = 0; assert.equal(s.hexState(ring2.id), 'open'); assert.equal(s.buyHex(ring2.id), false);
});

test('keystones change rules: discount, overclock price, offline cap', () => {
  const key = (kind, ring) => hexNodes.find(n => n.keystone && n.kind === kind && n.ring === ring).id;
  const s = factory({ v: MINER_VERSION, hex: [key('logistics', 3), key('logistics', 5), key('drift', 3)] });
  assert.equal(s.growth(), 1.13); assert.equal(s.overclockCost(0), Math.ceil(minerBuildings[0].base * 10 * .5));
  assert.equal(s.offlineCap(), 8 * 3600);
});

test('offline progress is capped at two hours at ten percent by default', () => {
  const s = factory(); s.items[0] = 100; const base = s.baseRate();
  const gained = s.offline(999999);
  assert.ok(Math.abs(gained - base * 7200 * .1) < 1e-6); assert.equal(s.offlineGain, gained);
  assert.equal(s.offline(-5), 0);
});

test('reboot trades a long run for shards and keeps permanent progress', () => {
  const s = factory({ v: MINER_VERSION, world: 3, bestWorld: 3, energy: 5e14, runTotal: 1e14, lifetime: 1e14, shards: 1, found: ['c0_0'] });
  s.items[0] = 40;
  assert.equal(factory({ v: MINER_VERSION, runTotal: 9e11 }).rebootGain(), 0);
  assert.equal(s.rebootGain(), 16);
  const ring1 = hexNodes.find(n => n.ring === 1).id; s.buyHex(ring1);
  const gain = s.reboot(); assert.equal(gain, 16);
  assert.equal(s.shards, 16); assert.equal(s.reboots, 1); assert.equal(s.world, 0); assert.equal(s.bestWorld, 3);
  assert.equal(s.energy, 0); assert.equal(s.items[0], 0); assert.ok(s.hex.includes(ring1)); same(s.found, ['c0_0']);
  assert.equal(s.reboot(), false, 'nothing left to reboot');
  assert.ok(s.achievements.includes('reboot0'));
});

test('miner saves round-trip exactly and drop unknown data', () => {
  const s = factory({ v: MINER_VERSION, comet: { ttl: 6, seed: .4 } });
  s.gain(5e7); s.buy(0, 'max'); s.buyOverclock(0); s.travel(); s.openCrate(); s.buffs.push({ kind: 'surge', mult: 7, t: 20, max: 40 });
  const rate = s.rate(); s.hex.push('bogus'); s.found.push('nope'); s.achievements.push('fake');
  const r = roundTrip(s);
  for (const key of ['energy', 'runTotal', 'lifetime', 'world', 'bestWorld', 'shards', 'crates', 'taps', 'comets']) assert.equal(r[key], s[key], key);
  same(r.items, s.items); same(r.overclock, s.overclock); same(r.buffs, [{ kind: 'surge', mult: 7, t: 20, max: 40 }]);
  assert.equal(r.hex.includes('bogus'), false); assert.equal(r.found.includes('nope'), false); assert.equal(r.achievements.includes('fake'), false);
  assert.equal(r.comet.ttl, 6); assert.equal(r.rate(), rate);
  const hostile = factory({ v: MINER_VERSION, energy: 'lots', items: [-5, 1e400, 'x'], world: 99, overclock: [99] });
  assert.equal(hostile.energy, 0); assert.equal(hostile.items[0], 0); assert.equal(hostile.world, 5); assert.equal(hostile.overclock[0], overclockAt.length);
  assert.ok(Number.isFinite(hostile.rate()));
});

test('older miner saves start a fresh game with a welcome gift', () => {
  const old = factory({ energy: 1e9, total: 1e9, items: [9, 9, 9], upgrades: ['tap2'], research: 4 });
  assert.equal(old.energy, 0); assert.equal(old.items[0], 0); assert.equal(old.crates, 3); assert.equal(old.legacy, true);
  const kept = roundTrip(old); assert.equal(kept.legacy, true); assert.equal(kept.crates, 3);
  assert.equal(factory({}).legacy, undefined, 'a new game is not a legacy game');
});

test('pacing: an active player needs well over ten minutes for Luna and hours for Ares', () => {
  let seed = 1; const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const s = factory({}, rnd), cps = 5, marks = {};
  const best = () => {
    let pick = null; const base = Math.max(s.baseRate(), .1);
    const offer = (cost, gain, act) => { const score = cost / Math.max(gain, 1e-9) + cost / base; if (!pick || score < pick.score) pick = { score, cost, act }; };
    for (let i = 0; i < minerBuildings.length; i++) if (s.unlocked(i)) offer(s.cost(i), minerBuildings[i].rate * 2 ** s.overclock[i] * s.multiplier(), () => s.buy(i));
    for (let i = 0; i < minerBuildings.length; i++) if (s.overclockReady(i)) offer(s.overclockCost(i), s.buildingRate(i) * s.multiplier() + (i ? 0 : cps * 2 ** s.overclock[0] * s.multiplier()), () => s.buyOverclock(i));
    return pick;
  };
  for (let t = 1; t <= 4 * 3600 && !marks.ares; t++) {
    for (let k = 0; k < cps; k++) s.tap();
    s.tick(1, rnd); if (s.comet) s.catchComet(rnd); while (s.crates) s.openCrate();
    for (const n of hexNodes) if (s.hexState(n.id) === 'ready') s.buyHex(n.id);
    if (s.energy >= s.travelCost()) marks[s.travel().world.id] = t;
    for (let g = 0; g < 50; g++) { const b = best(); if (!b || b.cost > s.energy) break; b.act(); }
  }
  assert.ok(marks.luna > 20 * 60, `Luna took ${marks.luna}s`);
  assert.ok(!marks.ares || marks.ares > 90 * 60, `Ares took ${marks.ares}s`);
});
