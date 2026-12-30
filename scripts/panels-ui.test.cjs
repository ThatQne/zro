// Optional smoke test: pnpm build, then node scripts/panels-ui.test.cjs
// Requires Playwright and Edge. Uses a throwaway profile and no external network.
const {chromium} = require('playwright');
const assert = require('node:assert/strict');
const path = require('node:path');
const {test} = require('node:test');

test('production panels and tab reorder with simulated native events', async t => {
  const browser = await chromium.launch({channel:'msedge',headless:true});
  t.after(()=>browser.close());
  const page = await browser.newPage({viewport:{width:1260,height:850}});
  page.setDefaultTimeout(4800);
  const errors = [];
  page.on('pageerror',e=>{errors.push(String(e)); console.error(e.message);});
  await page.route('**/*',route=>{
    const url=new URL(route.request().url());
    if(url.origin!=='https://zro.test' || !/^\/(assets\/[\w.-]+)?$/.test(url.pathname)) return route.abort();
    return route.fulfill({path:path.resolve('dist',url.pathname.slice(1)||'index.html')});
  });
  await page.addInitScript(()=>{
    const tabs=['Alpha','Bravo','Charlie','Delta'].map((title,n)=>({id:'tab-'+n,title,url:n
      ? 'https://example.test/'+n : 'https://chromewebstore.google.com/detail/sample/'+'a'.repeat(32)}));
    const state={tabs,activeTabId:tabs[0].id,folders:[],history:tabs.slice(1).map((t,n)=>({...t,visitedAt:Date.now()-n*300000}))};
    const downloads=['active','done','failed'].map((state,n)=>({id:n+1,path:'C:/test/'+n,
      url:'https://example.test/file',filename:['Recording.mp4','Notes for the design review and the upcoming major release.pdf','Sample.zip'][n],
      state,started_at:Date.now()-60000*n,total:10_000_000,received:3_500_000,reason:state==='failed'?'Network unavailable':null}));
    window.calls=[];
    let id=0;
    const callbacks = new Map();
    window.nativeEvents = {};
    window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}};
    window.__TAURI_INTERNALS__={
      metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
      transformCallback:cb=>{callbacks.set(++id,cb);return id;},unregisterCallback(key){callbacks.delete(key);},
      async invoke(cmd,args={}){
        window.calls.push(cmd);
        switch(cmd){
          case 'load_session':return args.name==='zro-store'?JSON.stringify({state,version:0}):null;
          case 'list_extensions':return [{id:'b'.repeat(32),name:args.profile==='qa'?'Isolated extension':'Sample extension',enabled:true,has_icon:false,
            popup:'popup.html',options:'options.html',side_panel:'side.html'}];
          case 'create_browser_tab':window.createdTab=args;return null;
          case 'open_extension_popup':window.popupArgs=args;return null;
          case 'list_ollama_models':case 'list_openai_models':case 'search_suggest':return [];
          case 'get_memory_info':return {total_ram_mb:16384,used_ram_mb:8531,process_mb:42,webview_mb:552,cpu_pct:14,zro_cpu_pct:2};
          case 'get_process_breakdown':return {procs:[{pid:1,mb:40,sources:[tabs[0].url],kind:'renderer'}],suspended:[]};
          case 'get_shield_stats':return {blocked:17,scrubbed:2,ready:true};
          case 'list_downloads':return downloads;
          case 'export_backup':window.backup=args.data;return true;
          case 'import_backup':return window.backup;
          case 'plugin:event|listen':window.nativeEvents[args.event]=callbacks.get(args.handler);return ++id;
          case 'plugin:app|version':return '0.0.0-test';
          case 'log_js':console.log(args.msg);break;
          case 'get_page_meta':return null;
          case 'get_performance_trace':case 'list_passwords':case 'get_cookies':return [];
        }
        return null;
      }
    };
  });
  await page.goto('https://zro.test/');
  const click = name=>page.getByRole('button',{name,exact:true}).click();
  const open = async name=>{
    await page.locator('[title^="'+name+' (Ctrl"]').click();
    await page.locator('aside[aria-label="'+name+'"]').waitFor();
  };
  const check = async name=>{
    const panel=page.locator('aside.zp');
    await page.evaluate(()=>document.fonts.ready);
    await page.waitForTimeout(160);
    if (process.env.ZRO_PANEL_PREVIEWS) await page.screenshot({path:'src-tauri/target/panel-previews/'+name+'.png'});
    assert.deepEqual(await panel.locator('.zp-line,.zp-scroll,.zp-grid,.zp-head').evaluateAll(
      rows=>rows.filter(r=>r.scrollWidth>r.clientWidth+1).map(r=>r.innerText.slice(0,70))),[], name+' overflows');
  };
  const bar = page.getByPlaceholder('Search or enter URL');
  assert.equal(await page.getByRole('button',{name:'Add to Zro',exact:true}).count(),0);
  await page.waitForFunction(()=>window.nativeEvents['extension-review']);
  await page.evaluate(()=>window.nativeEvents['extension-review']({payload:{id:'tab-0',
    url:'https://chromewebstore.google.com/detail/sample/'+'a'.repeat(32)}}));
  await page.waitForFunction(()=>window.calls.includes('install_crx_extension'));
  await page.getByRole('button',{name:'Install extension',exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c==='install_crx_extension').length),1);
  await page.keyboard.press('Escape');
  await page.locator('aside.zp').waitFor({state:'hidden'});
  await bar.click();
  await page.waitForTimeout(60);
  for (const key of 'exam') {
    await page.keyboard.type(key);
    assert.equal(await bar.inputValue(),'example.test');
  }
  await page.keyboard.press('Escape');
  await open('Settings');
  await check('settings');
  assert.ok((await page.locator('aside.zp').boundingBox()).width>1100);
  await page.setViewportSize({width:900,height:600});
  await check('settings-compact');
  await page.setViewportSize({width:1260,height:850});
  await page.getByRole('group',{name:'Parallel background loads'}).getByText('On click').click();
  await click('DuckDuckGo');
  await click('Save backup');
  await page.getByText('Backup saved.').waitFor();
  assert.equal(await page.evaluate(()=>JSON.parse(window.backup).preferences.searchEngine),'duckduckgo');
  assert.equal(await page.evaluate(()=>JSON.parse(window.backup).preferences.backgroundLoadLimit),0);
  await click('Import file');
  await click('Import backup');
  await page.getByText(/Restored tabs/).waitFor();
  await click('Profiles');
  await check('profiles');
  await click('Extensions');
  await page.getByText('Sample extension',{exact:true}).waitFor();
  await check('extensions');
  await page.getByTitle('Open popup',{exact:true}).click();
  assert.equal(await page.evaluate(()=>window.popupArgs.profile),'default');
  assert.equal(await page.evaluate(()=>window.popupArgs.popup),'popup.html');
  assert.ok(await page.getByTitle('Extension options').isVisible());
  assert.ok(await page.getByTitle('Open panel in tab').isVisible());
  await click('Privacy');
  await check('privacy');
  await click('Advanced');
  await check('advanced');
  await page.getByLabel('Search settings').fill('idle');
  await page.getByText('Unload inactive tabs').waitFor();
  await click('Close Settings');
  await page.locator('aside.zp[aria-label="Settings"]').waitFor({state:'hidden'});
  await open('History');
  await check('history');
  await page.getByLabel('Search titles and sites').fill('bravo');
  await page.locator('aside .zp-entry').first().waitFor();
  await page.waitForTimeout(200);
  assert.equal(await page.locator('aside .zp-entry').count(),1);
  await click('Clear browsing data');
  await check('clear');
  await click('Close History');
  await open('Downloads');
  await check('downloads');
  await page.getByRole('button',{name:/^Interrupted/}).click();
  assert.equal(await page.locator('aside .zp-entry').count(),1);
  await page.getByRole('button',{name:/^All downloads/}).click();
  await page.getByTitle('Delete file from disk').click();
  await click('Keep file');
  await page.getByTitle('Pause',{exact:true}).click();
  await page.getByTitle('Resume',{exact:true}).click();
  await page.getByTitle('Remove from list',{exact:true}).last().click();
  assert.deepEqual(await page.evaluate(()=>window.calls.filter(c=>/install.*extension|delete_download/.test(c))),['install_crx_extension']);
  await click('Close Downloads');
  await page.getByTitle('Stats',{exact:true}).click();
  await page.getByText('Browser memory',{exact:true}).waitFor();
  await check('stats');
  await click('Close Performance');
  await page.locator('[title^="Shields active"]').click();
  await page.getByText('Requests blocked').waitFor();
  await check('shields');
  await click('Close Shields');
  await open('Settings');
  await page.keyboard.press('Escape');
  // The outgoing and incoming pages briefly coexist during the exit fade.
  await page.locator('aside.zp[aria-label="Settings"]').waitFor({state:'hidden'});
  await page.locator('aside.zp[aria-label="Shields"]').waitFor({state:'hidden'});
  await page.mouse.move(12,132);
  const row=n=>page.locator('[data-tab-id="tab-'+n+'"]');
  await row(0).waitFor();
  const from=await row(0).boundingBox(), to=await row(1).boundingBox();
  await page.mouse.move(from.x+60,from.y+14);
  await page.mouse.down();
  await page.mouse.move(to.x+60,to.y+to.height-4,{steps:6});
  await page.mouse.up();
  await page.waitForTimeout(450);
  assert.ok(await row(0).isVisible(),'sidebar must stay expanded after reorder');
  assert.ok((await row(0).boundingBox()).y>(await row(1).boundingBox()).y,'drop should move first tab down');
  await page.mouse.move(600,300);
  await row(0).waitFor({state:'hidden'});
  await open('History');
  await page.getByTitle('Alpha',{exact:true}).click();
  await page.getByRole('complementary',{name:'History'}).waitFor({state:'hidden'});
  await page.mouse.move(600,300);
  await page.getByTitle('AI',{exact:true}).click();
  await page.getByTitle('Close (chats are kept)').click();
  await open('Settings');
  await click('Profiles');
  const field = page.locator('aside.zp input:not([type=checkbox])').last();
  await field.fill("QA");
  await field.press("Enter");
  await page.waitForFunction(()=>window.createdTab?.profile==='qa');
  await page.waitForTimeout(220);
  if (!await page.getByRole('complementary',{name:'Settings'}).isVisible()) await open('Settings');
  await click('Extensions');
  await page.getByText('Isolated extension',{exact:true}).waitFor();
  assert.equal(await page.getByText('Sample extension',{exact:true}).count(),0);
  await page.getByTitle('Open popup',{exact:true}).click();
  assert.equal(await page.evaluate(()=>window.popupArgs.profile),'qa');
  await page.getByTitle('Extension options').click();
  await page.waitForFunction(()=>window.createdTab?.url?.startsWith("chrome-extension://"));
  assert.equal(await page.evaluate(()=>window.createdTab.url),'chrome-extension://'+'b'.repeat(32)+'/options.html');
  assert.equal(await page.evaluate(()=>window.createdTab.profile),'qa');
  assert.deepEqual(errors,[]);
});
