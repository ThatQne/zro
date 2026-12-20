import { useEffect, useState } from "react";
import { Shield, ShieldCheck } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useBrowserStore } from "../store/tabs";
import { Panel, Switch } from "./Panel";

const rows = [
  ["shieldsAds","Block ads & trackers","Uses EasyList and EasyPrivacy."],
  ["shieldsFingerprint","Limit fingerprinting","Applies to new tabs."],
  ["shieldsHttps","Prefer HTTPS","Upgrade insecure links when supported."],
  ["shieldsStrip","Clean tracking links","Remove common tracking parameters."],
] as const;
export default function ShieldPanel({onClose}:{onClose:()=>void}) {
  const settings=useBrowserStore(s=>s.settings), set=useBrowserStore(s=>s.setSettings);
  const [stats,update]=useState<{blocked:number;scrubbed:number;ready:boolean}>();
  const on=settings.shieldsEnabled;
  useEffect(()=>{
    let alive=true;
    const pull=()=>{ if(!document.hidden) invoke<NonNullable<typeof stats>>("get_shield_stats").then(s=>{if(alive) update(s);}).catch(()=>{}); };
    pull();
    const timer=on ? setInterval(pull,4000) : undefined;
    return ()=>{alive=false;clearInterval(timer);};
  },[on]);
  return <Panel icon={Shield} title="Shields" onClose={onClose}>
    <div className="zp-scroll">
      <section className="zp-section">
        <Switch label="Shields" checked={on} toggle={()=>set({shieldsEnabled:!on})}
          hint={!on?"Off for all sites":settings.shieldsAds&&!stats?.ready?"Loading filter lists…":"On for all sites"}/>
        <div className="zp-stats"><div><b>{stats?.blocked.toLocaleString()??"—"}</b><small>Requests blocked</small></div>
          <div><b>{stats?.scrubbed.toLocaleString()??"—"}</b><small>Links updated</small></div>
          <ShieldCheck size={32} color={on?"#8aafff":"#737987"}/></div>
      </section>
      <section className="zp-section">{rows.map(([key,label,hint])=>
        <Switch key={key} label={label} hint={hint} disabled={!on} checked={settings[key]} toggle={()=>set({[key]:!settings[key]})}/>)}</section>
    </div>
  </Panel>;
}
