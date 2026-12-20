// Independent synthetic integration test, not a live performance trace.
// Run in Node with playwright available and Chrome/Edge installed.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const {execFileSync} = require('node:child_process');
const assert = require('node:assert/strict');
const http = require('node:http');
const {once} = require('node:events');
const delay = ms => new Promise(r => setTimeout(r,ms));
const median = a => a.sort((x,y)=>x-y)[Math.floor(a.length/2)];
const source = readFileSync(resolve(__dirname,'../renderer-lab/src/smoke.rs'),'utf8');
const js = source.match(/"\/main\.js"\s*=>\s*\(\s*"text\/javascript",\s*r#"([\s\S]*?)"#/)[1];
const html = source.match(/r#"(<!doctype html>.*?)"#/)[1];
const server = http.createServer((req,res)=>{
  const [type,body]=({
    '/api':['application/json','{"count":41}'],
    '/main.js':['text/javascript',js],
    '/worker.js':['text/javascript','onmessage=e=>postMessage(e.data*2)'],
  })[req.url] || ['text/html',html];
  res.writeHead(200,{'Content-Type':type,'Cache-Control':'no-store','Connection':'close'});
  res.end(body);
});
async function ready(page,n) {
  const start=performance.now();
  while(!await page.evaluate(n=>location.pathname==='/'+n && window.ready===true,n)) {
    if(performance.now()-start>10000)throw Error('JS test did not complete');
    await delay(12);
  }
}
async function run(channel){
  assert.ok(['chrome','msedge'].includes(channel));
  const browser=await chromium.launch({channel,headless:true});
  try{
    const ctx=await browser.newContext({viewport:{width:1224,height:748}});
    const pages=[],create=[],warm=[];
    for(let i=0;i<16;i++){
      const start=performance.now();
      const p=await ctx.newPage();
      await p.goto('http://127.0.0.1:'+server.address().port+'/'+i,{waitUntil:'commit'});
      await ready(p,i);
      create.push(Math.round(performance.now()-start));
      pages.push(p);
      if(!i)await p.evaluate(()=>{document.querySelector('#draft').value='my draft';scrollTo(0,320);});
    }
    for(let i=0;i<10;i++){
      const n=14+i%2;
      const start=performance.now();
      await pages[n].bringToFront();
      await ready(pages[n],n);
      warm.push(Math.round(performance.now()-start));
    }
    console.log(channel,browser.version(),'PASS 16 JS apps, median create-ready',median(create),'ms, median warm return',median(warm),'ms');
    await delay(24000);
    const session=await browser.newBrowserCDPSession();
    const {processInfo}=await session.send('SystemInfo.getProcessInfo');
    const ids=[...new Set(processInfo.map(p=>p.id).filter(n=>Number.isSafeInteger(n)&&n>0))];
    assert.ok(ids.length>1);
    // Only the test browser's own processes, never the user's running browser.
    const cmd='Get-Process -Id '+ids.join(',')+' -ErrorAction SilentlyContinue | ForEach-Object { [Math]::Floor($_.PrivateMemorySize64 / 1MB) }';
    const mb=execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',cmd],{encoding:'utf8',windowsHide:true}).trim().split(/\s+/).map(Number);
    assert.ok(mb.every(Number.isFinite));
    const t=performance.now();
    await pages[0].bringToFront();
    await ready(pages[0],0);
    const elapsed=Math.round(performance.now()-t);
    assert.ok(await pages[0].evaluate(()=>document.querySelector('#draft').value==='my draft' && scrollY>250));
    console.log(channel,mb.reduce((a,b)=>a+b,0),'MiB private commit;',mb.length,'processes; return',elapsed,'ms, PASS draft and scroll');
  } finally {await browser.close();}
}
(async()=>{
  server.listen(0,'127.0.0.1');await once(server,'listening');
  try {for(const name of process.argv.slice(2))await run(name);}
  finally {server.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
