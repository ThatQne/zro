import { useEffect, useMemo, useState } from "react";
import { Panel, Switch } from "./Panel";
import { Activity, Cpu, MemoryStick, HardDrive, Moon } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useBrowserStore } from "../store/tabs";

interface MemoryInfo {
  total_ram_mb: number;
  used_ram_mb: number;
  process_mb: number;
  webview_mb: number;
  cpu_pct: number;
  zro_cpu_pct: number;
}

interface ProcRow {
  pid: number;
  kind: string;
  mb: number;
  sources: string[];
}

interface Breakdown {
  procs: ProcRow[];
  suspended: string[];
}

interface DiskItem {
  name: string;
  bytes: number;
}

function fmtBytes(b: number): string {
  if (b >= 1 << 30) return `${(b / (1 << 30)).toFixed(1)} GB`;
  if (b >= 1 << 20) return `${Math.round(b / (1 << 20))} MB`;
  if (b >= 1 << 10) return `${Math.round(b / (1 << 10))} KB`;
  return `${b} B`;
}

function hostOf(url: string): string {
  try { return new URL(url).hostname; } catch { return ""; }
}

interface Props {
  onClose: () => void;
}

function meterColor(pct: number): string {
  return pct > 85 ? "#e44" : pct > 65 ? "#e8a030" : "#4f80f5";
}

export default function StatsPanel({ onClose }: Props) {
  const tabs = useBrowserStore(s => s.tabs);
  const activeTabId = useBrowserStore(s => s.activeTabId);
  const updateTab = useBrowserStore(s => s.updateTab);
  const [mem, setMem] = useState<MemoryInfo | null>(null);
  const [breakdown, setBreakdown] = useState<Breakdown | null>(null);
  const [disk, setDisk] = useState<DiskItem[] | null>(null);
  const [trim, setTrim] = useState<"idle" | "busy" | number>("idle");
  const pressure = useBrowserStore(s => s.memoryPressure);
  const [trace, setTrace] = useState<{ name: string; samples: number; p95_ms: number; max_ms: number }[]>([]);
  const [tracing, setTracing] = useState(false);

  useEffect(() => {
    let alive = true;
    invoke("set_performance_tracing", { enabled: tracing }).catch(() => {});
    if (!tracing) return;
    const timer = setInterval(() => {
      if (!document.hidden) invoke<typeof trace>("get_performance_trace").then(rows => { if (alive) setTrace(rows); }).catch(() => {});
    }, 2000);
    return () => { alive = false; clearInterval(timer); invoke("set_performance_tracing", { enabled: false }).catch(() => {}); };
  }, [tracing]);

  // Clears the rebuildable parts only (HTTP cache + service-worker caches) —
  // cookies and logins stay. This is manual; offline caches may be removed.
  function trimCache() {
    if (trim === "busy") return;
    setTrim("busy");
    invoke<number>("trim_cache")
      .then((freed) => {
        setTrim(freed);
        invoke<DiskItem[]>("get_disk_usage").then(setDisk).catch(() => {});
        setTimeout(() => setTrim("idle"), 4000);
      })
      .catch(() => setTrim("idle"));
  }

  useEffect(() => {
    function refresh() {
      if (document.hidden) return;
      invoke<MemoryInfo>("get_memory_info").then(setMem).catch(() => {});
      invoke<Breakdown>("get_process_breakdown").then(setBreakdown).catch(() => {});
    }
    refresh();
    const id = setInterval(refresh, 4000);
    return () => clearInterval(id);
  }, []);

  const ramPct = mem ? (mem.used_ram_mb / mem.total_ram_mb) * 100 : 0;
  const zroMb = mem ? mem.process_mb + mem.webview_mb : 0;
  const zroPct = mem ? (zroMb / mem.total_ram_mb) * 100 : 0;

  const frozenSet = useMemo(() => new Set(breakdown?.suspended ?? []), [breakdown]);
  const frozenCount = tabs.filter((t) => frozenSet.has(t.id)).length;
  const asleepCount = tabs.filter((t) => t.hibernated).length;

  // Attribute renderer processes to tabs by the pages they host. Same-site
  // tabs share one renderer (Chromium site isolation) — those show as one
  // row listing every tab in it. Everything non-renderer folds into a single
  // "engine" row: browser broker, GPU, network/storage utilities.
  const ramRows = useMemo(() => {
    if (!breakdown) return null;
    const rows: { key: string; label: string; mb: number; tabIds: string[]; frozen: boolean }[] = [];
    let engineMb = 0;
    let engineCount = 0;
    const byUrl = new Map<string, typeof tabs>(), byHost = new Map<string, typeof tabs>();
    for (const tab of tabs) {
      if (tab.hibernated || tab.pendingLoad) continue;
      const host = hostOf(tab.url);
      if (!byUrl.has(tab.url)) byUrl.set(tab.url, []);
      byUrl.get(tab.url)!.push(tab);
      if (!host) continue;
      if (!byHost.has(host)) byHost.set(host, []);
      byHost.get(host)!.push(tab);
    }
    for (const p of breakdown.procs) {
      if (p.kind !== "renderer") {
        engineMb += p.mb;
        engineCount++;
        continue;
      }
      // Process data can include subframes. Same-host guesses must not
      // offer to unload an unrelated page or a tab already asleep.
      const exact = new Set(p.sources.flatMap(url => byUrl.get(url) ?? []));
      const matched = exact.size ? [...exact] : [...new Set(p.sources.flatMap(url => byHost.get(hostOf(url)) ?? []))];
      if (matched.length > 0) {
        rows.push({
          key: `p${p.pid}`,
          label: matched.map((t) => t.title || hostOf(t.url) || "tab").join(" · "),
          mb: p.mb,
          tabIds: [...exact].filter(t => !t.audible && !t.mediaPlaying && !t.hadMedia && !t.keepAwake &&
            !t.isLoading && !t.sleepProtected).map(t => t.id),
          frozen: matched.every((t) => frozenSet.has(t.id)),
        });
      } else {
        const host = hostOf(p.sources[0] ?? "");
        rows.push({
          key: `p${p.pid}`,
          label: host ? `${host} (background)` : "Page renderer",
          mb: p.mb,
          tabIds: [],
          frozen: false,
        });
      }
    }
    rows.sort((a, b) => b.mb - a.mb);
    if (engineCount > 0) {
      rows.push({
        key: "engine",
        label: `Engine (browser · GPU · ${engineCount} procs)`,
        mb: engineMb,
        tabIds: [],
        frozen: false,
      });
    }
    return rows;
  }, [breakdown, tabs, frozenSet]);

  /** Put a whole renderer row to sleep — hibernates every tab it hosts. */
  function sleepRow(tabIds: string[]) {
    for (const id of tabIds) {
      const current = useBrowserStore.getState();
      const tab = current.tabs.find(t => t.id === id);
      if (!tab || id === current.activeTabId || tab.isLoading || tab.audible || tab.mediaPlaying || tab.hadMedia ||
          tab.sleepProtected || tab.hibernated || tab.keepAwake) continue;
      invoke("hibernate_tab", { id })
        .then(() => {
          if (id !== useBrowserStore.getState().activeTabId) updateTab(id, { hibernated: true, suspended: false });
        })
        .catch(() => {});
    }
    setTimeout(() => {
      invoke<Breakdown>("get_process_breakdown").then(setBreakdown).catch(() => {});
    }, 800);
  }

  return <Panel icon={Activity} title="Performance" heading="Overview" onClose={onClose} nav={<nav>{([
      ["system","System",Cpu],["processes","Processes",MemoryStick],["storage","Storage",HardDrive],["timings","Timings",Activity]
    ] as const).map(([id,label,Icon])=><button key={String(id)} onClick={()=>document.getElementById(String(id))?.scrollIntoView({block:"start"})}><Icon/>{String(label)}</button>)}</nav>}>
    <div className="zp-scroll">
      <div className="zp-stats">
        <div><b>{mem ? zroMb.toLocaleString() + " MB" : "—"}</b><small>Browser memory</small></div>
        <div><b>{mem ? mem.zro_cpu_pct.toFixed(1)+"%" : "—"}</b><small>CPU use</small></div>
        <div><b>{asleepCount}/{tabs.length}</b><small>Unloaded tabs</small></div>
      </div>
      <section className="zp-section" id="system">
        <h3><Cpu/>System</h3>
        {mem && <>
          <Meter label="CPU" pct={mem.cpu_pct} value={Math.round(mem.cpu_pct)+"%"}/>
          <Meter label="RAM" pct={ramPct} value={Math.round(ramPct)+"%"}/>
          <Meter label="zro" pct={zroPct} value={zroMb.toLocaleString()+" MB"}/>
        </>}
        <small>Memory pressure: {pressure} · {frozenCount} frozen</small>
      </section>
      <section className="zp-section" id="processes">
        <h3><MemoryStick/>Memory by process</h3>
        {ramRows?.map(r=><div key={r.key} className="zp-line">
          <span className="zp-grow zp-cut" title={r.label}>{r.label}</span>
          {r.frozen && <small>Frozen</small>}<span>{r.mb.toLocaleString()} MB</span>
          {r.tabIds.some(id=>id!==activeTabId) && <button className="zp-icon" onClick={()=>sleepRow(r.tabIds)}
            title="Unload eligible background tabs"><Moon/></button>}
        </div>)}
        <small>Pages from the same site can share a process.</small>
      </section>
      <section className="zp-section" id="storage">
        <h3><HardDrive/>Storage</h3>
        {disk ? <>
          {disk.map(d=><div className="zp-line" key={d.name}><span className="zp-grow">{d.name}</span>{fmtBytes(d.bytes)}</div>)}
          <button className="zp-btn" disabled={trim==="busy"} onClick={trimCache}>
            {typeof trim==="number" ? fmtBytes(trim)+" cleared" : trim==="busy"?"Clearing…":"Clear cached files"}</button>
          <small>Includes offline caches. Keeps logins and cookies.</small>
        </> : <button className="zp-btn" onClick={()=>invoke<DiskItem[]>("get_disk_usage").then(setDisk).catch(()=>setDisk([]))}>Measure disk usage</button>}
      </section>
      <section className="zp-section" id="timings">
        <Switch label="Record timings" checked={tracing} toggle={()=>setTracing(v=>!v)} hint="Stops when this panel closes."/>
        {tracing && trace.map(t=><div key={t.name}>{t.name}<small>p95 {t.p95_ms.toFixed(2)} ms · max {t.max_ms.toFixed(2)} ms · {t.samples} samples</small></div>)}
      </section>
    </div>
  </Panel>;
}
function Meter({label,value,pct}:{label:string;value:string;pct:number}) {
  return <div><div className="zp-line"><span className="zp-grow">{label}</span>{value}</div>
    <div className="zp-meter"><i style={{width:Math.min(100,Math.max(0,pct))+"%",background:meterColor(pct)}}/></div></div>;
}
