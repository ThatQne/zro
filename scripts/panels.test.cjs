const assert = require('node:assert/strict');
const { test } = require('node:test');
const ts = require('typescript');
const fs = require('node:fs');
const tick = () => new Promise(resolve => setImmediate(resolve));

function harness(name, invoke) {
  const code = ts.transpileModule(fs.readFileSync('src/store/' + name + '.ts', 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const hooks = {}, timers = new Set(), api = {};
  const mock = {
    '@tauri-apps/api/core': { invoke },
    '@tauri-apps/api/event': { listen: async (key, cb) => { hooks[key] = cb; } },
    zustand: require('zustand')
  };
  const page = { hidden:false, addEventListener: (key, cb) => { hooks[key] = cb; } };
  new Function('exports','require','document','window','setTimeout','clearTimeout',code)(
    api, key => mock[key], page, page,
    (fn,ms) => { const timer=Object.assign(()=>fn(),{ms}); timers.add(timer); return timer; }, fn => timers.delete(fn));
  return { ...api, hooks, timers };
}

function source() {
  return {
    settings:{ searchEngine:'google', pinnedTools:['history','memory'], liveTabLimit:3, backgroundLoadLimit:1,
      hibernateAfterMin:10, idleFreezeMin:3, aiApiKey:'SECRET', customChromeCss:'SECRET',
      profiles:[{id:'default', name:'Default',color:'#454545'}] },
    folders:[{id:'f',name:'Projects',icon:'folder',color:'#445566', isOpen:true}],
    history:[{url:'https://example.test/', title:'Original',visitedAt:33}],
    tabs:[{url:'https://example.test/', title:'Saved', folderId:'f',id:'open'},
      {url:'https://SECRET.test/',title:'Private', incognito:true},
      {url:'https://user:SECRET@example.test/',title:'Credentials'}]
  };
}

test('backup allowlist, validation and additive import keep existing tabs and profiles intact', () => {
  const {makeBackup,parseBackup,mergeSession} = harness('backup');
  const s = source();
  const raw = JSON.stringify(makeBackup(s,['a'.repeat(32)],[]));
  assert.doesNotMatch(raw,/SECRET|memory/);
  const data = parseBackup(raw);
  let counter = 0;
  const next = mergeSession(s,data,()=>String(++counter));
  assert.equal(next.history.length,1);
  assert.equal(next.tabs.length,4);
  assert.equal(next.tabs[0],s.tabs[0]);
  assert.equal(next.tabs[3].hibernated,true);
  assert.notEqual(next.tabs[3].folderId,'f');
  assert.equal(next.tabs[3].folderId,next.folders[1].id);
  assert.equal(next.profiles.length,1);
  for (const patch of [{version:2},{tabs:[{title:'Bad',url:'javascript:alert(1)'}]},
    {tabs:[{title:'Orphan',url:'https://example.test',folderId:'missing'}]},
    {profiles:[]},{history:Array(5001).fill(s.history[0])},{pinned:['bad-id']}]) {
    assert.throws(()=>parseBackup(JSON.stringify({...JSON.parse(raw),...patch})));
  }
});

test('session burst: one encoding, serialized writes and a final blur flush', async t => {
  const writes = [];
  let release, projects = 0;
  const {tauriStorage,hooks,timers} = harness('tauriStorage', async (cmd,{data}) => {
    assert.equal(cmd,'save_session');
    writes.push(JSON.parse(data).state.title);
    if (writes.length===1) await new Promise(resolve => { release=resolve; });
  });
  const project = s => { projects++; return { ...s, tabs:s.tabs.map(tab=>({...tab,isLoading:false})) }; };
  const storage = tauriStorage('test',project);
  const history = Array.from({length:5000},(_,i)=>({title:'Zro '+i,url:'https://example.test/'+i,visitedAt:i}));
  const tabs = Array.from({length:100},(_,i)=>({id:'tab-'+i,url:'https://example.test/'+i}));
  const snapshot = title => ({title,history,tabs});
  const before = performance.now();
  let bytes=0;
  for(let i=0;i<100;i++) bytes+=JSON.stringify({state:project(snapshot(i)),version:0}).length;
  const old = performance.now()-before;
  assert.ok(bytes>0);
  projects=0;
  const start = performance.now();
  for(let i=0;i<100;i++) storage.setItem('test',{state:snapshot(i),version:0});
  assert.equal(projects,0);
  assert.equal(timers.size,1);
  hooks.blur();
  t.diagnostic('100 changes / 100 tabs / 5000 visits: eager encode '+old.toFixed(2)+'ms; coalesced including mock write '+(performance.now()-start).toFixed(2)+'ms');
  assert.equal(projects,1);
  assert.deepEqual(writes,[99]);
  for (const i of [100,101]) { storage.setItem('test',{state:snapshot(i),version:0}); hooks.blur(); }
  assert.deepEqual(writes,[99]);
  release();
  await tick();
  assert.deepEqual(writes,[99,101]);
  assert.equal(timers.size,0);
});

const item = id => ({id,url:'https://example.test/file',path:'C:\\Downloads\\'+id,filename:String(id),state:'active',started_at:10});
test('same-URL downloads match paths; failed commands and late progress cannot fake changes', async () => {
  const {hooks,useDownloadsStore} = harness('downloads',async cmd=>{
    if(cmd==='list_downloads') return [item(1),item(2)];
    throw Error('not available');
  });
  await tick();
  const get = useDownloadsStore.getState;
  const event = payload => hooks['download-event']({payload});
  const progress = {kind:'progress',uri:item(1).url,received:100};
  event(progress);
  event({...progress,path:'C:/Unknown'});
  assert.ok(get().items.every(i=>i.received===undefined));
  event({...progress,path:'c:/downloads/2'});
  event({...progress,path:item(2).path,received:40});
  assert.equal(get().items[0].received,100);
  event({...progress,id:1,path:item(2).path,received:75});
  assert.equal(get().items.find(i=>i.id===1).received,75);
  await get().control(2,'pause');
  assert.ok(!get().items[0].paused);
  event({kind:'finished',item:{...item(2),state:'done'}});
  event({...progress,path:item(2).path,received:200});
  await get().deleteFile(2);
  assert.equal(get().items[0].received,100);
  assert.equal(get().items[0].state,'done');
  assert.match(get().error,/not available/);
});
test('transfer finishing during initial snapshot triggers a fresh read and stops polling', async () => {
  let release;
  const done={...item(2),state:'done'};
  const {hooks,useDownloadsStore,timers}=harness('downloads',async()=>{
    if(!release) return new Promise(resolve=>{release=resolve;});
    return [{...item(1),state:'done'},done];
  });
  await tick();
  hooks['download-event']({payload:{kind:'finished',item:done}});
  release([item(2)]);
  await tick();
  assert.deepEqual(useDownloadsStore.getState().items.map(i=>i.state),['done','done']);
  assert.equal(timers.size,0);
});

test('last byte schedules reconciliation without claiming completion',async()=>{
  let row=item(1);
  const {hooks,useDownloadsStore,timers}=harness('downloads',async()=>[row]);
  await tick();
  const before=[...timers][0];
  hooks['download-event']({payload:{kind:'progress',path:row.path,received:100,total:100}});
  assert.equal(useDownloadsStore.getState().items[0].state,'active');
  assert.ok(!timers.has(before));
  assert.equal([...timers][0].ms,500);
  row={...row,state:'done'};
  await [...timers][0]();
  assert.equal(useDownloadsStore.getState().items[0].state,'done');
});
