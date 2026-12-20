import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronLeft, ChevronRight, Globe, BookOpen } from "lucide-react";
import { READER_HOME, useBrowserStore, type Tab } from "../store/tabs";
import { trackOverlay } from "../store/overlays";

type Sheet = {
  title:string; width:number; height:number; pages:number; ms:number;
  hit:boolean; url:string; image:string;
  links:{x:number;y:number;w:number;h:number;label:string;href:string}[];
};

export default function RustPage({tab}:{tab:Tab}) {
  const host=useRef<HTMLDivElement>(null);
  const [sheet,setSheet]=useState<Sheet>();
  const [error,setError]=useState("");
  const [page,setPage]=useState(0);
  const [width,setWidth]=useState(0);
  const revision=tab.reader!.revision;
  const id=tab.id, url=tab.url;
  useEffect(()=>{
    const el=host.current!;
    const clear=trackOverlay("rust-reader",el,10);
    let timer:number;
    function measure(){ setWidth(Math.min(920,Math.max(320,Math.floor(el.clientWidth-32)))); }
    const observer=new ResizeObserver(()=>{
      clearTimeout(timer);
      timer=window.setTimeout(measure,160);
    });
    observer.observe(el);
    measure();
    return ()=>{observer.disconnect();clearTimeout(timer);clear();};
  },[]);
  useEffect(()=>{
    if (!width) return;
    let stale=false;
    const store=useBrowserStore.getState();
    store.updateTab(id,{isLoading:true});
    setError("");
    invoke<Sheet>("rust_document",{url,width,page,reload:revision>0 && page===0})
      .then(result=>{
        if(stale) return;
        setSheet(result);
        if(host.current) host.current.scrollTop=0;
        store.updateTab(id,{title:result.title || new URL(url).hostname || "Rust reader",isLoading:false});
      }).catch(e=>{
        if(stale) return;
        setError(String(e)); setSheet(undefined);
        store.updateTab(id,{isLoading:false,title:"Rust reader"});
      });
    return ()=>{ stale=true; };
  },[id,url,width,page,revision]);
  const button={display:"inline-flex",alignItems:"center",gap:5,padding:"5px 9px",background:"#202020",border:"1px solid #303030",borderRadius:7,color:"#ccc",font:"inherit",cursor:"pointer"};
  return <div ref={host} aria-label="Rust reader" style={{position:"absolute",inset:0,background:"#101010",overflow:"auto",borderRadius:10}}>
    <div style={{display:"flex",alignItems:"center",gap:9,padding:"10px 18px",background:"#141414",borderBottom:"1px solid #252525",color:"#bbb",fontSize:13,position:"sticky",top:0,zIndex:1}}>
      <BookOpen size={15} color="#8eaeff"/>Rust reader
      <span style={{color:"#999",marginRight:"auto"}}>{tab.isLoading ? "Loading…" : sheet ? (sheet.hit ? "Cached · " : "")+sheet.ms+" ms" : ""}</span>
      {sheet && sheet.pages>1 && <>
        <button style={button} title="Previous page" disabled={!page} onClick={()=>setPage(page-1)}><ChevronLeft size={15}/></button>
        {page+1} / {sheet.pages}
        <button style={button} title="Next page" disabled={page+1>=sheet.pages} onClick={()=>setPage(page+1)}><ChevronRight size={15}/></button>
      </>}
      {url!==READER_HOME && <button style={button} onClick={()=>useBrowserStore.getState().createTab(url)}><Globe size={14}/>Open live</button>}
    </div>
    {error && <p role="alert" style={{padding:30,color:"#ddd",textAlign:"center"}}>{error}</p>}
    {sheet && <div style={{position:"relative",width:sheet.width,height:sheet.height,margin:"0 auto",overflow:"hidden"}}>
      <img draggable={false} alt={sheet.title} width={sheet.width} height={sheet.height} src={"data:image/png;base64,"+sheet.image}/>
      {sheet.links.map(l=><a key={l.href} href={l.href} title={l.href} aria-label={l.label}
        style={{position:"absolute",left:l.x,top:l.y,width:l.w,height:l.h,cursor:"pointer"}}
        onClick={e=>{e.preventDefault();const s=useBrowserStore.getState(); if(e.ctrlKey) void s.createTab(l.href,undefined,{reader:true,background:true}); else void s.navigate(l.href);}}
        onAuxClick={e=>{e.preventDefault();if(e.button===1) void useBrowserStore.getState().createTab(l.href,undefined,{reader:true,background:true});}}/>)}
    </div>}
  </div>;
}
