import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Trash2 } from "lucide-react";
import { useBrowserStore } from "../store/tabs";

export function ClearDataSection() {
  const url = useBrowserStore(s => s.tabs.find(t => t.id === s.activeTabId)?.url ?? "");
  return <SiteData key={url} url={url}/>;
}

function SiteData({url}:{url:string}) {
  let host = "";
  try { const u = new URL(url); if (/^https?:$/.test(u.protocol)) host = u.host; } catch {}
  const [all, setAll] = useState(false);
  const [kinds, set] = useState(["cache"]);
  const [confirm, ask] = useState(false);
  const [busy, wait] = useState(false);
  const [message, status] = useState("");
  async function clear() {
    wait(true); ask(false); status("");
    try { await invoke("clear_site_data", {scope:all?"all":"site", kinds, url}); status("Selected data cleared."); }
    catch(e) { status(String(e)); } finally { wait(false); }
  }
  return <>
    <div className="zp-line"><div className="zp-choice">{[false,true].map(global => <button key={String(global)}
      aria-pressed={all===global} disabled={busy} onClick={() => {setAll(global);ask(false);status("");}}>
      {global?"All sites":"This site"}</button>)}</div>
    {!all && <small className="zp-cut">{host || "Open a website to clear its data."}</small>}
    </div>
    <div className="zp-clear-types">{["cache","cookies","storage"].map((key,i) => <label className="zp-line" key={key}>
      <input type="checkbox" checked={kinds.includes(key)} disabled={busy} onChange={() => {
        ask(false); status(""); set(kinds.includes(key)?kinds.filter(k=>k!==key):[...kinds,key]);
      }}/>{[all ? "Cache" : "Site cache & fresh reload","Cookies","Site storage"][i]}</label>)}</div>
    {confirm ? <div className="zp-confirm">Clear selected data for {all?"all sites":host}?
      {kinds.some(k=>k!=="cache") && <small>You may be signed out and lose saved site data.</small>}
      <div className="zp-line"><button className="zp-btn danger" onClick={clear}>Clear data</button>
        <button className="zp-btn" onClick={() => ask(false)}>Cancel</button></div>
    </div> : <button className="zp-btn" onClick={() => ask(true)} disabled={busy || !kinds.length || (!all&&!host)}>
      <Trash2 size={14}/>{busy?"Clearing…":"Clear selected"}</button>}
    {message && <small role="status">{message}</small>}
  </>;
}
