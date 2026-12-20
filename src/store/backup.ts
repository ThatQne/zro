import type { Folder, Tab, Settings, HistoryEntry, Profile } from "./tabs";
import type { Thread } from "./ai";

type Source = { tabs: Tab[]; folders: Folder[]; settings: Settings; history: HistoryEntry[] };
const limits = { liveTabLimit: [0,2,3,5,8], backgroundLoadLimit: [0,1,2,3],
  hibernateAfterMin: [0,5,10,20], idleFreezeMin: [0,1,3,5] };
const tools = ["shield", "incognito", "history", "downloads", "stats", "ai"];
function preferences(s: Pick<Settings, keyof typeof limits | "searchEngine" | "pinnedTools">) {
  if (!["google","bing","duckduckgo"].includes(s.searchEngine)) throw Error("Invalid search engine.");
  for (const key of Object.keys(limits) as (keyof typeof limits)[]) {
    if (!limits[key].includes(s[key])) throw Error("Invalid performance settings.");
  }
  return { searchEngine: s.searchEngine, pinnedTools: tools.filter(t => s.pinnedTools.includes(t)),
    liveTabLimit: s.liveTabLimit, backgroundLoadLimit: s.backgroundLoadLimit,
    hibernateAfterMin: s.hibernateAfterMin, idleFreezeMin: s.idleFreezeMin };
}
function web(url: string) {
  try {
    const parsed = new URL(url);
    return typeof url === "string" && /^https?:$/.test(parsed.protocol) && !parsed.username && !parsed.password;
  } catch { return false; }
}
export function makeBackup(s: Source, pinned: string[], threads: Thread[]) {
  // Closed folders in older sessions can leave an orphaned tab. Like the
  // sidebar, preserve it as a loose tab rather than rejecting the whole export.
  const folders = new Map(s.folders.map(f => [f.id, f.profileId ?? "default"]));
  return { format: "zro-backup", version: 1, date: new Date().toISOString(),
    preferences: preferences(s.settings), profiles: s.settings.profiles.map(({id,name,color}) => ({id,name,color})),
    tabs: s.tabs.filter(t => !t.incognito && (web(t.url) || t.url === "zro://newtab"))
      .map(({url,title,profileId,folderId,keepAwake}) => ({url,title,profileId,keepAwake,
        folderId:folderId && folders.get(folderId) === (profileId ?? "default") ? folderId : undefined})),
    folders: s.folders.map(({id,name,color,icon,profileId,isOpen}) => ({id,name,color,icon,profileId,isOpen})),
    history: s.history.filter(h => web(h.url)).map(({url,title,visitedAt}) => ({url,title,visitedAt})),
    pinned, threads: threads.filter(t => t.msgs.length).slice(0,50).map(({title,msgs,createdAt,updatedAt}) => ({
      title,createdAt,updatedAt,msgs: msgs.slice(-100).map(({role,text}) => ({role,text})) })) };
}
function check(ok: unknown): asserts ok { if (!ok) throw Error("Incomplete or invalid zro backup."); }
function string(v: unknown, max = 16384): string { check(typeof v === "string" && v.length <= max); return v; }
function color(v: string) { return /^#[0-9a-f]{6}$/i.test(string(v, 16)) ? v : "#4f80f5"; }
function date(n: number) { check(Number.isSafeInteger(n) && n >= 0 && n < 8640000000000000); return n; }

export function parseBackup(raw: string) {
  const data = JSON.parse(raw) as ReturnType<typeof makeBackup>;
  check(data?.format === "zro-backup" && data.version === 1);
  for (const [list, max] of [[data.tabs, 5000], [data.history, 5000], [data.folders, 1000], [data.profiles, 100],
    [data.threads, 50], [data.pinned, 500]] as const) check(Array.isArray(list) && list.length <= max);
  check(Array.isArray(data.preferences?.pinnedTools));
  const prefs = preferences(data.preferences);
  const seen = new Set<string>();
  const profiles = data.profiles.map(p => {
    check(/^[a-z0-9-]+$/.test(string(p.id,128)) && !seen.has(p.id));
    seen.add(p.id);
    return {id: p.id, name: string(p.name,256), color: color(p.color)};
  });
  check(seen.has("default"));
  const folderProfiles = new Map<string,string>();
  const folders = data.folders.map(f => {
    check(seen.has(f.profileId ?? "default") && !!string(f.id,128) && !folderProfiles.has(f.id));
    folderProfiles.set(f.id, f.profileId ?? "default");
    return {id:f.id, name:string(f.name,512), icon:string(f.icon,128), color:color(f.color),
      profileId:f.profileId, isOpen:f.isOpen === true};
  });
  const tabs = data.tabs.map(t => {
    check(seen.has(t.profileId ?? "default") && (t.folderId === undefined ||
      folderProfiles.get(t.folderId) === (t.profileId ?? "default")));
    check(web(string(t.url, 65536)) || t.url === "zro://newtab");
    return { url:t.url, title:string(t.title), profileId:t.profileId, folderId:t.folderId, keepAwake:t.keepAwake === true };
  });
  const history = data.history.map(h => {
    check(web(string(h.url, 65536)));
    return { url:h.url, title:string(h.title), visitedAt:date(h.visitedAt) };
  });
  const threads = data.threads.map(t => {
    check(Array.isArray(t.msgs) && t.msgs.length <= 100);
    return {title:string(t.title), createdAt:date(t.createdAt), updatedAt:date(t.updatedAt), msgs:t.msgs.map(m => {
      check(["ai","user","tool"].includes(m.role));
      return {role:m.role, text:string(m.text,1_000_000)};
    })};
  });
  const pinned = data.pinned.map(id => { check(/^[a-p]{32}$/.test(string(id))); return id; });
  return { preferences:prefs, tabs, history, threads, folders, profiles, pinned };
}

export function mergeSession(s: Source, data: ReturnType<typeof parseBackup>, newId: () => string) {
  const profiles: Profile[] = [...s.settings.profiles];
  for (const p of data.profiles) if (!profiles.some(x => x.id === p.id)) profiles.push(p);
  const ids = new Map(data.folders.map(f => [f.id, "folder-" + newId()]));
  const folders = [...s.folders, ...data.folders.map(f => ({...f, id:ids.get(f.id)!}))];
  const tabs: Tab[] = [...s.tabs, ...data.tabs.map(t => ({...t, id:"tab-" + newId(),
    isLoading:false, hibernated:true, folderId:t.folderId ? ids.get(t.folderId) : undefined}))];
  const seen = new Set<string>();
  const history = [...s.history, ...data.history].sort((a,b) => b.visitedAt - a.visitedAt).filter(h => {
    const key = h.visitedAt + ":" + h.url;
    if (seen.has(key)) return false;
    seen.add(key); return true;
  }).slice(0,5000);
  return { profiles, folders, tabs, history };
}
