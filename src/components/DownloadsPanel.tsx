import { useEffect, useState } from "react";
import { Download, List, FolderOpen, FileCheck2, FileX2, Trash2, ExternalLink, Pause, Play, X, RefreshCw } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useDownloadsStore, DownloadItem, refreshDownloads } from "../store/downloads";
import { Panel, Empty, Filter } from "./Panel";

function fmtBytes(n: number): string {
  if (!n || n < 0) return "0 B";
  const u = ["B", "KB", "MB", "GB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n < 10 && i > 0 ? n.toFixed(1) : Math.round(n)} ${u[i]}`;
}

/** Seconds → "3s" / "2m 05s" / "1h 04m" left. */
function fmtEta(secs: number): string {
  if (!isFinite(secs) || secs < 0) return "";
  if (secs < 60) return `${Math.ceil(secs)}s left`;
  if (secs < 3600) {
    const m = Math.floor(secs / 60), s = Math.round(secs % 60);
    return `${m}m ${String(s).padStart(2, "0")}s left`;
  }
  const h = Math.floor(secs / 3600), m = Math.round((secs % 3600) / 60);
  return `${h}h ${String(m).padStart(2, "0")}m left`;
}

export default function DownloadsPanel({onClose}:{onClose:()=>void}) {
  const {items,markSeen,unseen,clearFinished,error}=useDownloadsStore();
  const [filter,setFilter]=useState("");
  const [view,select]=useState("all");
  const views = [["all","All downloads",List],["active","In progress",Download],["done","Completed",FileCheck2],["failed","Interrupted",FileX2]] as const;
  useEffect(()=>{ if (unseen) markSeen(); },[unseen,markSeen]);
  useEffect(()=>{ void refreshDownloads(); },[]);
  const q = filter.trim().toLowerCase();
  const rows=items.filter(i=>(view==="all" || view===i.state) && i.filename.toLowerCase().includes(q));
  return <Panel title="Downloads" onClose={onClose} icon={Download}
    heading={views.find(([id])=>id===view)?.[1]}
    nav={<nav>{views.map(([id,label,Icon])=>
      <button key={id} aria-pressed={view===id} onClick={()=>select(id)}>
        <Icon/>{label}<small>{id==="all"?items.length:items.filter(i=>i.state===id).length}</small>
      </button>)}
      {items.some(i=>i.state!=="active") && <><hr/><button onClick={clearFinished}><Trash2/>Clear finished from list</button></>}
    </nav>}
    tools={<Filter value={filter} set={setFilter} label="Find a download"/>} actions={
    <button className="zp-icon" onClick={refreshDownloads} title="Refresh transfers"><RefreshCw/></button>}>
    <div className="zp-scroll">
      {error && <div role="alert" className="zp-error">{error}</div>}
      {!rows.length && <Empty icon={Download}>{filter || view !== "all"?"No matching downloads":"No downloads this session"}</Empty>}
      {(["active","done","failed"] as const).map((state,n)=>{
        const group=rows.filter(i=>i.state===state);
        return group.length>0 && <section key={state}>
          {view==="all" && <div className="zp-caption">{["In progress","Completed","Interrupted"][n]} · {group.length}</div>}
          {group.map(item=><Row key={item.id} item={item}/>)}
        </section>;
      })}
    </div>
  </Panel>;
}

function Row({item:i}:{item:DownloadItem}) {
  const {remove,control,deleteFile}=useDownloadsStore.getState();
  const [confirm,ask]=useState(false);
  const [pending,wait]=useState(false);
  const active=i.state==="active",done=i.state==="done";
  const Icon=active?Download:done?FileCheck2:FileX2;
  const rec=i.received||0,total=i.total||0, pct=total?Math.min(100,Math.floor(rec*100/total)):0;
  const progress=[i.paused?"Paused":total && rec>=total?"Finalizing…":total?pct+"%":"Receiving",
    fmtBytes(rec)+(total?" / "+fmtBytes(total):""),
    !i.paused && i.speed ? fmtBytes(i.speed)+"/s" : "",
    !i.paused && i.speed && total>rec ? fmtEta((total-rec)/i.speed) : ""].filter(Boolean).join(" · ");
  async function run(fn:()=>Promise<unknown>) {
    wait(true);
    try {await fn();} catch(e) {useDownloadsStore.setState({error:String(e)});}
    finally {wait(false);}
  }
  const open=(cmd:string)=>run(()=>invoke(cmd,{path:i.path}));
  return <div>
    <div className="zp-entry">
      <span className="zp-file"><Icon size={17} color={active?"#9bbcff":done?"#8ad0b0":"#f59d93"}/></span>
      <div className="zp-grow">
        <span className="zp-cut" title={i.path}>{i.filename}</span>
        <small title={i.reason??undefined}>{active?progress:done?
          [i.total?fmtBytes(i.total):"", new Date(i.started_at).toLocaleString(undefined,{month:"short",day:"numeric",hour:"numeric",minute:"2-digit"})].filter(Boolean).join(" · ")
          :i.reason||"Download interrupted"}</small>
        {active && <div className={"zp-meter"+(!total&&!i.paused?" busy":"")}><i style={total?{width:pct+"%"}:{}}/></div>}
      </div>
      {active ? <>
        <button className="zp-icon" disabled={pending} title={i.paused?"Resume":"Pause"} onClick={()=>run(()=>control(i.id,i.paused?"resume":"pause"))}>{i.paused?<Play/>:<Pause/>}</button>
        <button className="zp-icon" disabled={pending} title="Cancel download" onClick={()=>run(()=>control(i.id,"cancel"))}><X/></button>
      </> : <>
        {done && <>
          <button className="zp-icon" title="Open file" onClick={()=>open("open_download")}><ExternalLink/></button>
          <button className="zp-icon" title="Show in folder" onClick={()=>open("reveal_download")}><FolderOpen/></button>
          <button className="zp-icon danger" title="Delete file from disk" onClick={()=>ask(!confirm)}><Trash2/></button>
        </>}
        <button className="zp-icon" title="Remove from list" onClick={()=>run(()=>remove(i.id))}><X/></button>
      </>}
    </div>
    {confirm && <div className="zp-confirm">Permanently delete {i.filename}?
      <small>{i.path}</small><div className="zp-line">
        <button className="zp-btn danger" disabled={pending} onClick={()=>run(()=>deleteFile(i.id))}>Delete file</button>
        <button className="zp-btn" onClick={()=>ask(false)}>Keep file</button></div></div>}
  </div>;
}
