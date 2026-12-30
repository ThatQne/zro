import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface DownloadItem {
  id: number;
  url: string;
  path: string;
  filename: string;
  state: "active" | "done" | "failed";
  started_at: number;
  reason?: string | null;
  // live progress (active only) — fed by "progress" events from WebView2
  received?: number;      // bytes so far
  total?: number;         // total bytes (0/undefined = unknown length)
  paused?: boolean;       // user paused it (still "active")
  speed?: number;         // bytes/sec, smoothed
  _lastTs?: number;       // internal: last speed-sample time (perf.now ms)
  _lastBytes?: number;    // internal: bytes at last speed sample
}

type Command = "cancel" | "pause" | "resume";
interface DownloadsStore {
  items: DownloadItem[];
  unseen: number;
  latestId: number | null;
  error: string | null;
  markSeen: () => void;
  clearFinished: () => Promise<void>;
  deleteFile: (id:number) => Promise<void>;
  remove: (id:number) => Promise<void>;
  control: (id:number, action:Command) => Promise<void>;
}

let revision = 0;
let fetching = false;
let refreshQueued = false;
let retry: ReturnType<typeof setTimeout> | undefined;
const patch = (items:DownloadItem[], id:number, changes:Partial<DownloadItem>) =>
  items.map(i => i.id === id && i.state === "active" ? {...i,...changes} : i);

async function command(name:string, args:Record<string,unknown>) {
  try { await invoke(name,args); revision++; useDownloadsStore.setState({error:null}); return true; }
  catch(e) { useDownloadsStore.setState({error:String(e)}); return false; }
}
export const useDownloadsStore = create<DownloadsStore>()((set,get) => ({
  items:[], unseen:0, latestId:null, error:null,
  markSeen: () => set({unseen:0}),
  clearFinished: async () => {
    const ids = new Set(get().items.filter(i=>i.state!=="active").map(i=>i.id));
    if (await command("clear_downloads",{all:false})) {
      set(s=>({items:s.items.filter(i=>!ids.has(i.id))}));
      void refreshDownloads();
    }
  },
  deleteFile: async id => {
    if (await command("delete_download",{id})) set(s=>({items:s.items.filter(i=>i.id!==id)}));
  },
  remove: async id => {
    if (await command("remove_download",{id})) set(s=>({items:s.items.filter(i=>i.id!==id)}));
  },
  control: async (id,action) => {
    if (!await command("control_download",{id,action})) return;
    if (action === "cancel") void refreshDownloads();
    else set(s=>({items:patch(s.items,id,{paused:action==="pause",speed:0,_lastTs:undefined})}));
  },
}));

interface DownloadEvent {
  kind:string; id?:number; item?:DownloadItem; uri?:string; path?:string; received?:number; total?:number;
}
function order(a:DownloadItem,b:DownloadItem) { return b.started_at-a.started_at || b.id-a.id; }
function onDownload(p:DownloadEvent) {
  if (p.kind === "progress") {
    useDownloadsStore.setState(s=>{
      const path = p.path?.replace(/\//g, "\\").toLowerCase();
      const active = s.items.filter(i=>i.state==="active" && (p.id !== undefined ? i.id === p.id : path ?
        i.path.replace(/\//g, "\\").toLowerCase()===path : !!p.uri && i.url===p.uri));
      if (active.length!==1) return s;
      const it = active[0], now = performance.now(), rec = Math.max(0,p.received??0);
      if (rec < (it.received??0)) return s;
      const next: Partial<DownloadItem> = {received:rec};
      if (p.total && p.total>0) next.total=p.total;
      if (it._lastTs==null || now-it._lastTs>=400) {
        if (it._lastTs!=null) next.speed=Math.max(0,(rec-(it._lastBytes??0))*1000/(now-it._lastTs));
        next._lastTs=now; next._lastBytes=rec;
      }
      return {items:patch(s.items,it.id,next)};
    });
    return;
  }
  const {item,kind}=p;
  if (!item) return;
  revision++;
  useDownloadsStore.setState(s=>{
    const old=s.items.find(i=>i.id===item.id);
    if (old && old.state!=="active") return s;
    const fresh=kind==="started" && !old;
    const merged={...old,...item,paused:false};
    return {items:[merged,...s.items.filter(i=>i.id!==item.id)].sort(order),
      ...(fresh ? {unseen:s.unseen+1,latestId:item.id} : {})};
  });
}

// Only live transfers need reconciliation. Never let a stale snapshot undo
// a completion, resurrect a removed item, or lose a newer start.
export async function refreshDownloads() {
  if (fetching) { refreshQueued = true; return; }
  fetching=true;
  const before=revision;
  try {
    const items=await invoke<DownloadItem[]>("list_downloads");
    if (before!==revision) { refreshQueued = true; return; }
    useDownloadsStore.setState(s=>{
      const old=new Map(s.items.map(i=>[i.id,i]));
      return {items:items.map(i=>{
        const previous=old.get(i.id);
        if (previous && previous.state!=="active" && i.state==="active") return previous;
        return {...previous,...i};
      }).sort(order)};
    });
  } catch(e) { useDownloadsStore.setState({error:String(e)}); }
  finally {
    fetching=false;
    if (refreshQueued) { refreshQueued = false; void refreshDownloads(); }
    else schedule();
  }
}
function schedule() {
  if (retry!==undefined) clearTimeout(retry);
  retry=undefined;
  if (!document.hidden && useDownloadsStore.getState().items.some(i=>i.state==="active")) {
    const settling = useDownloadsStore.getState().items.some(atEnd);
    retry=setTimeout(refreshDownloads,settling ? 500 : 3000);
  }
}
const atEnd = (i: DownloadItem) => i.state==="active" && !i.paused &&
  !!i.total && (i.received ?? 0) >= i.total;
useDownloadsStore.subscribe((s,prev)=>{
  if (s.items!==prev.items && (s.items.length!==prev.items.length || s.latestId!==prev.latestId ||
    s.items.some((it,n)=>it.state!==prev.items[n].state || atEnd(it)!==atEnd(prev.items[n])))) schedule();
});
document.addEventListener("visibilitychange",()=>{ if (!document.hidden) void refreshDownloads(); else schedule(); });
void listen<DownloadEvent>("download-event",e=>onDownload(e.payload)).then(refreshDownloads);
