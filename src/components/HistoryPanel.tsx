import { useDeferredValue, useMemo, useState } from "react";
import { CalendarDays, Clock3, Globe, History, Search, Trash2, X } from "lucide-react";
import { useBrowserStore, type HistoryEntry } from "../store/tabs";
import { Panel, Filter, Empty } from "./Panel";
import { ClearDataSection } from "./ClearDataSection";

const clock = new Intl.DateTimeFormat(undefined,{hour:"numeric",minute:"2-digit"});
const calendar = new Intl.DateTimeFormat(undefined,{month:"short",day:"numeric",year:"numeric"});
function dateKey(d: Date) {
  return [d.getFullYear(), String(d.getMonth()+1).padStart(2,"0"), String(d.getDate()).padStart(2,"0")].join("-");
}
function host(url: string) { try { return new URL(url).hostname.replace(/^www\./,""); } catch { return url; } }
const ranges = [["Last hour",1],["Last day",24],["Last 7 days",168],["All time",0]] as const;

export default function HistoryPanel({onClose}:{onClose:()=>void}) {
  const history = useBrowserStore(s=>s.history);
  const {createTab, clearHistory, removeHistory} = useBrowserStore.getState();
  const [input, search] = useState("");
  const [day, pick] = useState("");
  const [range, setRange] = useState(1);
  const [clearing, show] = useState(false);
  const [limit, more] = useState(75);
  const query = useDeferredValue(input.trim().toLowerCase());
  const groups = useMemo(() => {
    const out = new Map<string, HistoryEntry[]>();
    const start = day ? new Date(day + "T00:00:00") : null;
    const end = start && new Date(start);
    if (end) end.setDate(end.getDate()+1);
    let count = 0;
    for (const entry of history) {
      if (start && end && (entry.visitedAt < +start || entry.visitedAt >= +end)) continue;
      if (query && !entry.url.toLowerCase().includes(query) && !entry.title.toLowerCase().includes(query)) continue;
      if (++count > limit) break;
      const key = dateKey(new Date(entry.visitedAt));
      if (!out.has(key)) out.set(key,[]);
      out.get(key)!.push(entry);
    }
    return { rows:[...out.entries()], more:count > limit };
  },[history,query,day,limit]);
  const today = new Date(), yesterday = new Date(); yesterday.setDate(today.getDate()-1);
  const dates = [["All history", ""], ["Today",dateKey(today)],["Yesterday",dateKey(yesterday)]];
  return <Panel title="History" icon={History} onClose={onClose}
    heading={clearing?"Clear browsing data":dates.find(([,date])=>date===day)?.[0] ?? calendar.format(new Date(day+"T00:00:00"))}
    nav={<nav>{dates.map(([label,date])=><button key={label} aria-pressed={!clearing && day===date} onClick={()=>{show(false);pick(date);more(75);}}>
      {date?<CalendarDays/>:<Clock3/>}{label}</button>)}
      <label className="zp-date"><input type="date" aria-label="Filter by date" max={dateKey(today)} value={day}
        onChange={e=>{show(false);pick(e.target.value);more(75);}}/></label>
      <hr/><button aria-pressed={clearing} onClick={()=>show(!clearing)}><Trash2/>Clear browsing data</button></nav>}
    tools={!clearing && <Filter label="Search titles and sites" value={input} set={q=>{search(q);more(75);}}/>}>
    {clearing ? <div className="zp-scroll">
      <section className="zp-section"><h3>Clear history</h3>
        <label className="zp-line"><span className="zp-grow">Time range</span>
          <select value={range} onChange={e=>setRange(Number(e.target.value))}>{ranges.map(([label,v])=>
            <option key={v} value={v}>{label}</option>)}</select></label>
        <small>Clears visits across all searches and dates in this range.</small>
        <div className="zp-line"><button className="zp-btn danger" onClick={()=>{
          clearHistory(range?Date.now()-range*3600000:undefined);show(false);}}>Clear history</button>
          <button className="zp-btn" onClick={()=>show(false)}>Cancel</button></div>
      </section>
      <section className="zp-section"><h3>Site data</h3><ClearDataSection/></section>
    </div> :
      <div className="zp-scroll" key={query+day}>
        {!groups.rows.length && <Empty icon={query||day?Search:Clock3}>{query||day?"No matching visits":"No history yet"}</Empty>}
        {groups.rows.map(([key,entries])=><section key={key}>
          <div className="zp-caption">{key===dateKey(today)?"Today":key===dateKey(yesterday)?"Yesterday":calendar.format(entries[0].visitedAt)}</div>
          {entries.map(entry=>{
            const domain = host(entry.url);
            return <div className="zp-entry" key={entry.visitedAt+entry.url}>
              <button className="zp-line zp-grow" title={entry.url} onClick={()=>{void createTab(entry.url);onClose();}}>
                <time>{clock.format(entry.visitedAt)}</time>
                <Globe size={14} color="#808080"/>
                <span className="zp-cut zp-grow">{entry.title || domain}</span>
                <small className="zp-cut zp-domain">{domain}</small>
              </button>
              <button title="Remove visit" className="zp-icon" onClick={()=>removeHistory(entry.visitedAt,entry.url)}><X/></button>
            </div>;
          })}
        </section>)}
        {groups.more && <button className="zp-btn zp-line" onClick={()=>more(limit+75)}>Show more</button>}
      </div>
    }
  </Panel>;
}
