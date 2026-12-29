import { extensionListing } from "../store/extensionListing";
import { useEffect, useState, type ReactNode } from "react";
import { motion, AnimatePresence } from "framer-motion";
import {
  Settings as SettingsIcon, Shield, Search, Bot, Trash2, KeyRound, Cookie,
  Puzzle, Pin, FolderOpen, PanelRight, AppWindow, EyeOff, Eye, Fingerprint, Download,
  Check, Delete, Lock, Users, Moon, Plus, Copy, RefreshCw, Globe,
  Clock, BarChart2, LayoutGrid, Archive, Code, type LucideIcon,
} from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { RENDERER_LAB, useBrowserStore, hashPasscode, FOLDER_COLORS, TOOL_KEYS } from "../store/tabs";
import { launchExtension, useExtStore } from "../store/extensions";
import CookieEditor from "./CookieEditor";
import BackupSection from "./BackupSection";
import { Panel, Filter, Switch, Empty } from "./Panel";
import { ClearDataSection } from "./ClearDataSection";

type Section = [string, string, LucideIcon, string, ReactNode];
const pages = [["General",SettingsIcon],["Profiles",Users],["Privacy",Shield],["Extensions",Puzzle],["Advanced",Code]] as const;

export default function SettingsPanel({ onClose, request }: {onClose:()=>void; request:{page:string}}) {
  const settings = useBrowserStore(s => s.settings);
  const setSettings = useBrowserStore(s => s.setSettings);
  const [page, select] = useState(request.page);
  const [query, search] = useState("");
  const [error, fail] = useState("");
  useEffect(() => { select(request.page); search(""); }, [request]);
  const [busy, setBusy] = useState(false);
  async function passwords() {
    const enabled = !settings.passwordAutosave;
    setBusy(true); fail("");
    try { await invoke("set_password_autosave", {enabled}); setSettings({passwordAutosave:enabled}); }
    catch(e) { fail(String(e)); } finally { setBusy(false); }
  }
  const sections: Section[] = [
    ["General","Browser",Globe,"search engine google bing duckduckgo", <div className="zp-line"><span className="zp-grow">Default search engine</span><div className="zp-choice">
      {(["google","duckduckgo","bing"] as const).map((e,i) => <Choice key={e} active={settings.searchEngine === e}
        onClick={() => setSettings({searchEngine:e})} label={["Google","DuckDuckGo","Bing"][i]} />)}
    </div></div>],
    ["General","Default browser",Globe,"windows links", <div className="zp-line"><span className="zp-grow">Default browser</span><button className="zp-btn"
      onClick={() => invoke("set_default_browser").catch(e => fail(String(e)))}>Open Windows settings</button></div>],
    ["General","Tab performance",Moon,"performance speed memory tabs cpu sleep idle loading freeze ram", <Performance />],
    ["General","Pinned tools",LayoutGrid,"pin toolbar history downloads stats shields incognito ai", <ToolbarGrid />],
    ["General","Backup & restore",Archive,"save import export file settings migrate", <BackupSection />],
    ["Profiles","Browser profiles",Users,"account switch create delete", <ProfilesSection />],
    ["Privacy","Privacy & security",Shield,"private incognito pin password autofill lock", <>
      <Switch label="Save passwords & autofill" checked={settings.passwordAutosave} disabled={busy} toggle={passwords} />
      <IncognitoLockRow /></>],
    ["Privacy","Clear browsing data",Trash2,"cache cookies storage site reload", <ClearDataSection />],
    ["Privacy","Saved passwords",KeyRound,"autofill sign in logins", <PasswordsSection />],
    ["Privacy","Site cookies",Cookie,"edit current page", <CookieEditor />],
    ["Extensions","Extensions",Puzzle,"plugins store unpacked add ons reload remove pin", <ExtensionsSection />],
    ["Advanced","Updates",RefreshCw,"version check update", <UpdatesSection />],
    ["Advanced","Custom CSS",Code,"style theme browser ui", <ChromeCssEditor />],
    ["Advanced","AI assistant",Bot,"ollama mz-code openai models provider api key endpoint", <>
      <div className="zp-choice">{([["ollama","Ollama"],["mzcode","mz-code"],["openai","Custom API"]] as const)
        .map(([key,label]) => <Choice key={key} label={label} active={settings.aiProvider === key} onClick={() => setSettings({aiProvider:key})}/>)}</div>
      {settings.aiProvider === "openai" ? <>
        <Label>API endpoint</Label><TextInput value={settings.aiBaseUrl} placeholder="http://localhost:1234/v1" onChange={aiBaseUrl=>setSettings({aiBaseUrl})}/>
        <Label>API key</Label><TextInput value={settings.aiApiKey} placeholder="Optional for local models" password onChange={aiApiKey=>setSettings({aiApiKey})}/>
      </> : settings.aiProvider === "mzcode" && <Hint>Uses your local mz agent with shell, web and file access.</Hint>}</>],
  ];
  const q = query.trim().toLowerCase();
  const visible = sections.filter(([category,name,,tags]) => q ? q.split(/\s+/).every(word =>
    [category,name,tags].join(" ").toLowerCase().includes(word)) : page === category);
  return <Panel title="Settings" icon={SettingsIcon} onClose={onClose}
    nav={<nav>{pages.map(([p,Icon]) => <button key={p} aria-pressed={page === p && !q}
      onClick={() => {select(p);search("");fail("");}}><Icon/>{p}</button>)}</nav>}
    heading={q ? "Search results" : page}
    tools={<Filter label="Search settings" value={query} set={search}/>}>
    <div className="zp-scroll" key={q ? "search" : page}>
      {error && <p role="alert" className="zp-error">{error}</p>}
      {visible.map(([,name,Icon,,content]) => <section key={name} data-section={name} className="zp-section">
        {name !== page && name !== "Default browser" && <h3><Icon/>{name}</h3>}{content}</section>)}
      {!visible.length && <Empty icon={Search}>No matching settings</Empty>}
    </div>
  </Panel>;
}

function Performance() {
  const s = useBrowserStore(state => state.settings);
  const update = useBrowserStore(state => state.setSettings);
  const rows = [
    ["liveTabLimit","Keep background tabs awake",[2,3,5,8,0],"No cap"],
    ["backgroundLoadLimit","Parallel background loads",[0,1,2,3],"On click"],
    ["hibernateAfterMin","Unload inactive tabs",[0,5,10,20],"Never"],
    ["idleFreezeMin","Freeze when PC is idle",[0,1,3,5],"Never"],
  ] as const;
  return <>
    <div className="zp-line"><div className="zp-grow">Compact tabs
      <small>Keep one recent background page warm. Unload eligible older pages after 15 seconds.</small></div>
      <button className="zp-switch" role="switch" aria-label="Compact tabs" aria-checked={!!s.compactTabs}
        onClick={()=>update({compactTabs:!s.compactTabs,...(!s.compactTabs && !s.liveTabLimit ? {liveTabLimit:3} : {})})}><i style={{display:"block"}}/></button>
    </div>
    {rows.filter(([key])=> !s.compactTabs || key !== "liveTabLimit").map(([key,label,values,zero]) => <div className="zp-line" key={key}>
    <span className="zp-grow">{label}</span><div role="group" aria-label={label} className="zp-choice">
    {values.map(v => <Choice key={v} active={s[key]===v} onClick={()=>update({[key]:v})}
      label={!v ? zero : key.endsWith("Min") ? v + " min" : String(v)}/>)}</div>
  </div>)}<small>Playing media and protected tabs can stay awake.</small></>;
}

function ToolbarGrid() {
  const pinned = useBrowserStore(s => s.settings.pinnedTools);
  const update = useBrowserStore(s => s.setSettings);
  const meta = {shield:[Shield,"Shields"],incognito:[EyeOff,"Incognito"],history:[Clock,"History"],
    downloads:[Download,"Downloads"],stats:[BarChart2,"Stats"],ai:[Bot,"AI"]} as const;
  return <div className="zp-grid">{TOOL_KEYS.map(key => {
    const [Icon,label] = meta[key], on = pinned.includes(key);
    return <button key={key} aria-pressed={on} onClick={() => update({pinnedTools:on ? pinned.filter(x=>x!==key) : [...pinned,key]})}>
      <Icon size={15}/>{label}</button>;
  })}</div>;
}

function ExtensionsSection() {
  const { items, pinned, icons, loading, error, reloading, reload, installCrx, installUnpacked, remove, setEnabled, togglePin } = useExtStore();
  const activeUrl = useBrowserStore(s => s.tabs.find(t => t.id === s.activeTabId)?.url);
  const createTab = useBrowserStore(s => s.createTab);
  const listing = extensionListing(activeUrl);
  const installed = listing && items.some(x => x.id === listing.id || x.store_id === listing.id);
  const [saving, setSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState("");
  useEffect(() => setSaveMessage(""), [activeUrl]);
  async function saveFirefox(slug: string) {
    setSaving(true);
    setSaveMessage("");
    try {
      await invoke("download_firefox_extension", {slug});
      setSaveMessage("Saved to Downloads");
    } catch (e) { setSaveMessage(String(e)); }
    finally { setSaving(false); }
  }
  return <>
    {listing && <div style={{overflowWrap:"anywhere",fontSize:12,marginBottom:8}}>
      <strong>{listing.name}</strong>
      {listing.store === "firefox" ?
        <p>Firefox XPI files can be saved for Firefox. Zro installs Chrome and Edge extensions.</p> :
        <p>{listing.store === "chrome" ? "Chrome Web Store" : "Microsoft Edge Add-ons"} · {listing.id}<br/>
          Only install extensions you trust. They may read or change data on websites you visit.</p>}
    </div>}
    {saveMessage && <div role="status">{saveMessage}</div>}
    <div className="zp-line">
      {listing?.store === "firefox" ? <button className="zp-btn primary zp-grow" disabled={saving}
        onClick={() => void saveFirefox(listing.id)}>{saving ? "Saving…" : "Save XPI"}</button>
        : listing ? <button className="zp-btn primary zp-grow" disabled={loading || installed}
          onClick={() => installCrx(listing.id, listing.store).catch(()=>{})}>{installed ? "Installed" : loading ? "Working…" : "Install extension"}</button>
        : <button className="zp-btn zp-grow" onClick={() => createTab("https://chromewebstore.google.com/")}><Globe size={15}/>Web Store</button>}
      <button className="zp-btn zp-grow" disabled={loading} onClick={() => installUnpacked().catch(()=>{})}><FolderOpen size={15}/>Load folder</button>
    </div>
    {error && <div role="alert" className="zp-error">{error}</div>}
    {!items.length && <Empty icon={Puzzle}>{loading ? "Checking extensions…" : "No extensions installed"}</Empty>}
    {items.map(ext => <div key={ext.id} className="zp-entry zp-extension">
      {icons[ext.id] ? <img width="28" height="28" src={icons[ext.id]} alt=""/> : <Puzzle size={22}/>}
      <div className="zp-grow"><span className="zp-cut" title={ext.name}>{ext.name}</span>
        <small className="zp-cut">{ext.enabled ? "Enabled" : "Disabled"} · {ext.unpacked ? "Local" : "Store"} {ext.version}</small>
      </div>
        <div className="zp-ext-actions">
          {ext.enabled && ext.popup && <button className="zp-icon" title="Open popup" onClick={e => void launchExtension(ext, e.currentTarget)}><AppWindow/></button>}
          {ext.enabled && ext.options && <button className="zp-icon" title="Extension options" onClick={() => createTab(`chrome-extension://${ext.id}/${ext.options}`)}><SettingsIcon/></button>}
          {ext.enabled && ext.side_panel && <button className="zp-icon" title="Open panel in tab" onClick={() => createTab(`chrome-extension://${ext.id}/${ext.side_panel}`)}><PanelRight/></button>}
          <button className="zp-icon" aria-pressed={pinned.includes(ext.id)} title="Pin to toolbar" onClick={() => togglePin(ext.id)}><Pin/></button>
          <button className="zp-icon" title="Reload" disabled={!!reloading[ext.id] || !ext.enabled} onClick={() => reload(ext.id)}><RefreshCw className={reloading[ext.id] ? "animate-spin" : ""}/></button>
          <button className="zp-icon danger" title="Remove extension" onClick={() => remove(ext.id)}><Trash2/></button>
        </div>
      <button className="zp-switch" role="switch" aria-label={ext.name} aria-checked={ext.enabled}
        onClick={() => setEnabled(ext.id,!ext.enabled)}><i style={{display:"block"}}/></button>
    </div>)}
  </>;
}

function Choice({active,onClick,label}:{active:boolean;onClick:()=>void;label:string}) {
  return <button aria-pressed={active} onClick={onClick}>{label}</button>;
}
function Hint({children}:{children:ReactNode}) { return <small>{children}</small>; }
function Label({children}:{children:ReactNode}) { return <div>{children}</div>; }
function IconBtn({children,onClick,title}:{children:ReactNode;onClick:()=>void;title:string;active?:boolean;danger?:boolean}) {
  return <button className="zp-icon" title={title} onClick={onClick}>{children}</button>;
}
function ToggleRow({label,sub,checked,onToggle}:{icon:ReactNode;label:string;sub?:string;checked:boolean;onToggle:()=>void}) {
  return <Switch label={label} checked={checked} toggle={onToggle} hint={sub}/>;
}

function ProfilesSection() {
  const { settings, setSettings, tabs, switchProfile, deleteProfile } = useBrowserStore();
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const profiles = settings.profiles;

  function addProfile() {
    const n = name.trim();
    if (!n) return;
    const id = n.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
    if (!id) { setErr("name needs letters or digits"); return; }
    if (profiles.some((p) => p.id === id)) { setErr("a profile with that name exists"); return; }
    const color = FOLDER_COLORS[profiles.length % FOLDER_COLORS.length];
    setSettings({ profiles: [...profiles, { id, name: n, color }] });
    switchProfile(id);
    setName("");
    setErr(null);
  }

  /** Confirmed delete: close the profile's tabs, drop it, wipe its data. */
  async function removeProfile(id: string) {
    if (id === "default") return;
    setConfirmId(null);
    setErr(null);
    await deleteProfile(id);
    try {
      await invoke("delete_profile_data", { profile: id });
    } catch {
      // Environment still holds file locks this session — list entry goes now,
      // the folder is re-deletable after restart
      setErr("profile data is in use — it will clear after a restart");
    }
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
      {profiles.map((p) => {
        const active = p.id === settings.activeProfileId;
        const openTabs = tabs.filter((t) => (t.profileId ?? "default") === p.id).length;
        const confirming = confirmId === p.id;
        return (
          <div key={p.id}>
            <div
              onClick={() => switchProfile(p.id)}
              style={{
                display: "flex", alignItems: "center", gap: 8, padding: "6px 8px",
                borderRadius: 7, cursor: "pointer",
                background: active ? "rgba(79,128,245,0.08)" : "rgba(255,255,255,0.02)",
                border: `1px solid ${active ? "rgba(79,128,245,0.35)" : "rgba(255,255,255,0.05)"}`,
              }}
            >
              <span style={{ width: 8, height: 8, borderRadius: "50%", background: p.color, flexShrink: 0 }} />
              <span style={{ flex: 1, fontSize: 13, color: active ? "#c0c8e8" : "#c3c8d1", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                {p.name}
              </span>
              <span style={{ fontSize: 13, color: "#a2a8b5", flexShrink: 0 }}>
                {openTabs > 0 ? `${openTabs} tab${openTabs !== 1 ? "s" : ""}` : ""}
              </span>
              {active && <Check size={15} color="#4f80f5" style={{ flexShrink: 0 }} />}
              {p.id !== "default" && (
                <button
                  onClick={(e) => { e.stopPropagation(); setConfirmId(confirming ? null : p.id); }}
                  title="Delete profile and its data"
                  style={{ background: "none", border: "none", cursor: "pointer", color: "#6a4444", display: "flex", padding: 2, flexShrink: 0 }}
                >
                  <Trash2 size={15} />
                </button>
              )}
            </div>
            {confirming && (
              <div style={{
                display: "flex", alignItems: "center", gap: 6, padding: "6px 8px", marginTop: 3,
                borderRadius: 7, background: "rgba(220,60,60,0.06)", border: "1px solid rgba(220,60,60,0.2)",
              }}>
                <span style={{ flex: 1, fontSize: 13, color: "#b07070", lineHeight: 1.4 }}>
                  {openTabs > 0
                    ? `Closes ${openTabs} open tab${openTabs !== 1 ? "s" : ""} and deletes all logins, cookies & site data.`
                    : "Deletes all logins, cookies & site data."}
                </span>
                <button
                  onClick={() => removeProfile(p.id)}
                  style={{ padding: "4px 9px", borderRadius: 5, cursor: "pointer", border: "none", background: "rgba(220,60,60,0.25)", color: "#e88", fontSize: 13, flexShrink: 0 }}
                >
                  Delete
                </button>
                <button
                  onClick={() => setConfirmId(null)}
                  style={{ padding: "4px 8px", borderRadius: 5, cursor: "pointer", border: "none", background: "rgba(255,255,255,0.05)", color: "#a2a8b5", fontSize: 13, flexShrink: 0 }}
                >
                  Cancel
                </button>
              </div>
            )}
          </div>
        );
      })}

      <div style={{ display: "flex", gap: 4, marginTop: 2 }}>
        <input
          value={name}
          onChange={(e) => { setName(e.target.value); setErr(null); }}
          onKeyDown={(e) => { if (e.key === "Enter") addProfile(); }}
          placeholder="New profile name…"
          spellCheck={false}
          style={{
            flex: 1, fontSize: 13, color: "#aaa",
            background: "rgba(255,255,255,0.04)", border: "1px solid rgba(255,255,255,0.07)",
            borderRadius: 5, padding: "5px 8px",
          }}
        />
        <button
          onClick={addProfile}
          disabled={!name.trim()}
          style={{
            display: "flex", alignItems: "center", gap: 3, padding: "0 9px", borderRadius: 5,
            cursor: name.trim() ? "pointer" : "default",
            background: "rgba(79,128,245,0.12)", border: "1px solid rgba(79,128,245,0.3)",
            color: name.trim() ? "#7a9cf5" : "#3a4a6a", fontSize: 13,
          }}
        >
          <Plus size={15} /> Add
        </button>
      </div>

      {err && <div style={{ fontSize: 13, color: "#c96a6a" }}>{err}</div>}
    </div>
  );
}

// ── Incognito lock ──────────────────────────────────────────────────────────

/** Compact PIN dots — fixed slot count, filled ones pop and highlight. */
function PinDots({ count, filled, shakeKey, size = 9 }: { count: number; filled: number; shakeKey: number; size?: number }) {
  return (
    <motion.div
      key={shakeKey}
      animate={shakeKey > 0 ? { x: [0, -8, 7, -5, 4, -2, 0] } : { x: 0 }}
      transition={{ duration: 0.3 }}
      style={{ display: "flex", gap: 6 }}
    >
      {Array.from({ length: count }).map((_, i) => {
        const on = i < filled;
        return (
          <motion.div
            key={i}
            animate={{
              scale: on ? [1, 1.3, 1] : 1,
              backgroundColor: on ? "rgba(180,120,240,0.95)" : "rgba(255,255,255,0.08)",
              borderColor: on ? "rgba(180,120,240,0.9)" : "rgba(150,80,220,0.3)",
            }}
            transition={{ duration: 0.15 }}
            style={{ width: size, height: size, borderRadius: "50%", border: "1px solid" }}
          />
        );
      })}
    </motion.div>
  );
}

/** Compact numpad — same satisfying tap feel as the incognito lock screen,
 *  sized down to fit inline in a settings row. */
function MiniPinPad({ onDigit, onBack }: { onDigit: (d: string) => void; onBack: () => void }) {
  const KEYS = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "back"] as const;
  return (
    <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 5, width: 132 }}>
      {KEYS.map((k, i) =>
        k === "" ? (
          <div key={i} />
        ) : (
          <motion.button
            key={i}
            onClick={() => (k === "back" ? onBack() : onDigit(k))}
            whileHover={{ backgroundColor: "rgba(150,80,220,0.16)" }}
            whileTap={{ scale: 0.85, backgroundColor: "rgba(150,80,220,0.3)" }}
            transition={{ duration: 0.08 }}
            style={{
              height: 26, borderRadius: 6, cursor: "pointer",
              background: "rgba(255,255,255,0.045)", border: "1px solid rgba(255,255,255,0.06)",
              color: "#c8b8e0", fontSize: 13, display: "flex", alignItems: "center", justifyContent: "center",
            }}
          >
            {k === "back" ? <Delete size={15} /> : k}
          </motion.button>
        )
      )}
    </div>
  );
}

function IncognitoLockRow() {
  const { settings, setSettings } = useBrowserStore();
  const [showPass, setShowPass] = useState(false);
  const [pass, setPass] = useState("");

  // Changing (or clearing) an EXISTING passcode requires proving you know it
  // first — Settings has no lock of its own, so without this gate anyone at
  // the keyboard could silently swap out the fallback passcode.
  const [verifying, setVerifying] = useState(false);
  const [verifyPass, setVerifyPass] = useState("");
  const [verifyShake, setVerifyShake] = useState(0);
  const [verifyHelloBusy, setVerifyHelloBusy] = useState(false);
  const [verifyHelloErr, setVerifyHelloErr] = useState(false);

  async function toggle() {
    const next = !settings.incognitoLock;
    setSettings({ incognitoLock: next });
    // First-time enable with no passcode yet → prompt setup directly (there's
    // nothing to verify). Re-enabling with one already set needs no prompt —
    // changing it later goes through the verify gate via the row below.
    if (next && !settings.incognitoPasscode) setShowPass(true);
  }

  function openEditor() {
    if (settings.incognitoPasscode) {
      setVerifying(true);
      setVerifyPass("");
      setVerifyHelloErr(false);
    } else {
      setShowPass(true);
    }
  }

  function closeAll() {
    setVerifying(false);
    setShowPass(false);
    setPass("");
    setVerifyPass("");
  }

  function pushVerifyDigit(d: string) {
    const len = settings.incognitoPasscodeLen;
    if (verifyPass.length >= len) return;
    const next = verifyPass + d;
    setVerifyPass(next);
    if (next.length === len) {
      setTimeout(() => {
        if (hashPasscode(next) === settings.incognitoPasscode) {
          setVerifying(false);
          setShowPass(true);
          setVerifyPass("");
        } else {
          setVerifyShake((n) => n + 1);
          setTimeout(() => setVerifyPass(""), 300);
        }
      }, 100);
    }
  }

  async function verifyHello() {
    if (verifyHelloBusy) return;
    setVerifyHelloBusy(true);
    setVerifyHelloErr(false);
    try {
      const ok = await invoke<boolean>("verify_identity", { reason: "Confirm it's you before changing the passcode" });
      if (ok) {
        setVerifying(false);
        setShowPass(true);
      } else {
        setVerifyHelloErr(true);
      }
    } catch {
      setVerifyHelloErr(true);
    }
    setVerifyHelloBusy(false);
  }

  const passValid = /^\d{4,6}$/.test(pass);

  function savePass() {
    if (!passValid) return;
    setSettings({ incognitoPasscode: hashPasscode(pass), incognitoPasscodeLen: pass.length });
    closeAll();
  }

  function removePass() {
    setSettings({ incognitoPasscode: "", incognitoPasscodeLen: 0 });
    closeAll();
  }

  return (
    <div>
      <ToggleRow
        icon={<EyeOff size={15} />}
        label="Lock incognito"
        sub="Require Windows Hello or a passcode to enter incognito"
        checked={settings.incognitoLock}
        onToggle={toggle}
      />
      {settings.incognitoLock && (
        <div style={{ marginTop: 8, marginLeft: 19, display: "flex", flexDirection: "column", gap: 8 }}>
          {!verifying && !showPass && (
            <button
              onClick={openEditor}
              style={{ display: "flex", alignItems: "center", gap: 5, background: "none", border: "none", cursor: "pointer", color: "#a2a8b5", fontSize: 13, textAlign: "left", padding: 0 }}
            >
              <Lock size={10} /> {settings.incognitoPasscode ? "Change fallback passcode" : "Set a fallback passcode"}
            </button>
          )}

          {/* Verify-first gate — must prove the current passcode (or Hello)
              before the editor below will open. */}
          {verifying && (
            <div style={{
              display: "flex", flexDirection: "column", gap: 8, padding: "10px 10px 9px",
              borderRadius: 8, background: "rgba(150,80,220,0.05)", border: "1px solid rgba(150,80,220,0.2)",
            }}>
              <span style={{ fontSize: 13, color: "#8a7a9a" }}>Enter the current passcode to change it</span>
              <PinDots count={settings.incognitoPasscodeLen} filled={verifyPass.length} shakeKey={verifyShake} />
              <MiniPinPad
                onDigit={pushVerifyDigit}
                onBack={() => setVerifyPass((p) => p.slice(0, -1))}
              />
              <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                <button
                  onClick={verifyHello}
                  style={{
                    display: "flex", alignItems: "center", gap: 5, padding: "5px 9px", borderRadius: 5, cursor: "pointer",
                    background: "rgba(150,80,220,0.12)", border: "1px solid rgba(150,80,220,0.3)",
                    color: verifyHelloErr ? "#c96a6a" : "#b088e0", fontSize: 13,
                  }}
                >
                  <Fingerprint size={15} /> {verifyHelloBusy ? "Waiting…" : verifyHelloErr ? "Failed — retry" : "Use Hello instead"}
                </button>
                <button onClick={closeAll} style={{ background: "none", border: "none", cursor: "pointer", color: "#a2a8b5", fontSize: 13, padding: 0 }}>
                  Cancel
                </button>
              </div>
            </div>
          )}

          {/* New-passcode editor — same PIN-pad language as the lock screen
              instead of a plain text box. */}
          {showPass && (
            <div style={{
              display: "flex", flexDirection: "column", gap: 8, padding: "10px 10px 9px",
              borderRadius: 8, background: "rgba(150,80,220,0.05)", border: "1px solid rgba(150,80,220,0.2)",
            }}>
              <span style={{ fontSize: 13, color: "#8a7a9a" }}>New passcode — 4 to 6 digits</span>
              <PinDots count={6} filled={pass.length} shakeKey={0} />
              <MiniPinPad
                onDigit={(d) => setPass((p) => (p.length < 6 ? p + d : p))}
                onBack={() => setPass((p) => p.slice(0, -1))}
              />
              <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                <button
                  onClick={savePass}
                  disabled={!passValid}
                  style={{
                    padding: "5px 12px", borderRadius: 5, cursor: passValid ? "pointer" : "default",
                    background: "rgba(150,80,220,0.2)", border: "none",
                    color: passValid ? "#b088e0" : "#554a66", fontSize: 13,
                  }}
                >
                  Save
                </button>
                <button onClick={closeAll} style={{ background: "none", border: "none", cursor: "pointer", color: "#a2a8b5", fontSize: 13, padding: 0 }}>
                  Cancel
                </button>
                {settings.incognitoPasscode && (
                  <button onClick={removePass} style={{ background: "none", border: "none", cursor: "pointer", color: "#a55", fontSize: 13, padding: 0, marginLeft: "auto" }}>
                    Remove
                  </button>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function ChromeCssEditor() {
  const css = useBrowserStore(s => s.settings.customChromeCss);
  const enabled = useBrowserStore(s => s.settings.customChromeCssEnabled);
  const setSettings = useBrowserStore(s => s.setSettings);
  const [draft, setDraft] = useState(css);
  useEffect(() => setDraft(css), [css]);
  return <>
    <Hint>Styles zro's interface, not websites. Use trusted CSS only: it can hide controls or request external resources. Ctrl+Shift+F12 disables it even with a page focused.</Hint>
    <textarea aria-label="Custom browser UI CSS" value={draft} maxLength={65_536}
      onChange={e => setDraft(e.target.value)} spellCheck={false}
      placeholder={'[data-zro="toolbar"] { background: #182133 !important; }'}
      style={{ width: "100%", minHeight: 160, resize: "vertical", background: "#080808",
        color: "#bbb", border: "1px solid #333", borderRadius: 4, padding: 8,
        fontFamily: "monospace", fontSize: 13 }} />
    <div className="zp-choice">
      <Choice active={enabled} label="Apply CSS" onClick={() => setSettings({ customChromeCss: draft, customChromeCssEnabled: true })} />
      <Choice active={!enabled} label="Disable" onClick={() => setSettings({ customChromeCssEnabled: false })} />
      <Choice active={false} label="Clear" onClick={() => {
        setDraft(""); setSettings({ customChromeCss: "", customChromeCssEnabled: false });
      }} />
    </div>
  </>;
}

interface SavedPassword { id: string; origin: string; username: string; password: string; }

/** Read-only viewer for WebView2's own saved passwords (the chrome://passwords
 *  equivalent). Lists origin + username; reveal/copy decrypt one entry on
 *  demand via the Rust `reveal_password` command. No editing/deleting — writing
 *  to the live Login Data DB would risk corrupting the store. */
function PasswordsSection() {
  const [rows, setRows] = useState<SavedPassword[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [q, setQ] = useState("");
  const [shown, setShown] = useState<Record<string, string>>({}); // id → plaintext
  const [copied, setCopied] = useState<string | null>(null);
  // Saved logins are sensitive — the whole list stays hidden behind a Windows
  // Hello (fingerprint / face / PIN) check. Nothing is fetched until unlocked.
  const [unlocked, setUnlocked] = useState(false);
  const [unlocking, setUnlocking] = useState(false);

  async function unlock() {
    setUnlocking(true);
    setErr(null);
    try {
      const ok = await invoke<boolean>("verify_identity", {
        reason: "View your saved passwords",
      });
      if (!ok) { setUnlocking(false); return; } // user cancelled
      setUnlocked(true);
      const list = await invoke<SavedPassword[]>("list_passwords");
      setRows(list);
    } catch (e) {
      // Hello not configured on this PC — the OS account already scopes the
      // encrypted store to this user, so fall through rather than hard-lock.
      const msg = String(e);
      if (/hello|unavailable|only supported/i.test(msg)) {
        setUnlocked(true);
        invoke<SavedPassword[]>("list_passwords").then(setRows).catch((x) => setErr(String(x)));
      } else {
        setErr(msg);
      }
    } finally {
      setUnlocking(false);
    }
  }

  function lock() {
    setUnlocked(false);
    setRows(null);
    setShown({});
    setQ("");
  }

  if (!unlocked) {
    return (
      <div className="zp-line">
        <span className="zp-grow"><Lock size={14} style={{display:"inline",marginRight:8}}/>Saved logins are locked</span>
        {err && <Hint>Couldn't verify: {err}</Hint>}
        <button onClick={unlock} disabled={unlocking} className="zp-btn">
          <Fingerprint size={14}/> {unlocking ? "Waiting for Hello…" : "Unlock with Windows Hello"}
        </button>
      </div>
    );
  }

  async function reveal(id: string) {
    if (shown[id] !== undefined) {
      setShown((s) => { const n = { ...s }; delete n[id]; return n; });
      return;
    }
    try {
      const pw = await invoke<string>("reveal_password", { id });
      setShown((s) => ({ ...s, [id]: pw }));
    } catch (e) {
      setErr(String(e));
    }
  }

  async function copy(id: string) {
    try {
      const pw = shown[id] ?? (await invoke<string>("reveal_password", { id }));
      await navigator.clipboard.writeText(pw);
      setCopied(id);
      setTimeout(() => setCopied((c) => (c === id ? null : c)), 1200);
    } catch (e) {
      setErr(String(e));
    }
  }

  if (err) return <Hint>Couldn't read saved passwords: {err}</Hint>;
  if (rows === null) return <Hint>Loading…</Hint>;
  if (rows.length === 0)
    return <Hint>No saved passwords yet. Sites you sign into with autofill on will appear here.</Hint>;

  const ql = q.trim().toLowerCase();
  const filtered = ql
    ? rows.filter((r) => r.origin.toLowerCase().includes(ql) || r.username.toLowerCase().includes(ql))
    : rows;

  return (
    <div>
      <div style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 8 }}>
        <div style={{ position: "relative", flex: 1 }}>
          <Search size={15} style={{ position: "absolute", left: 8, top: 8, color: "#a2a8b5" }} />
          <input
            value={q}
            placeholder={`Search ${rows.length} password${rows.length === 1 ? "" : "s"}`}
            onChange={(e) => setQ(e.target.value)}
            spellCheck={false}
            style={{
              width: "100%", fontSize: 13, color: "#aaa",
              background: "rgba(255,255,255,0.04)", border: "1px solid rgba(255,255,255,0.07)",
              borderRadius: 5, padding: "6px 8px 6px 24px",
            }}
          />
        </div>
        <IconBtn title="Lock again" onClick={lock}>
          <Lock size={12} />
        </IconBtn>
      </div>

      <div style={{ display: "flex", flexDirection: "column", gap: 4, maxHeight: 260, overflowY: "auto" }}>
        {filtered.map((r) => {
          const open = shown[r.id] !== undefined;
          return (
            <div key={r.id} style={{
              background: "rgba(255,255,255,0.03)", border: "1px solid rgba(255,255,255,0.05)",
              borderRadius: 6, padding: "7px 8px",
            }}>
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div style={{ fontSize: 13, color: "#bcbcbc", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {r.origin}
                  </div>
                  <div style={{ fontSize: 13, color: "#6a6a6a", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {r.username || "(no username)"}
                  </div>
                </div>
                <IconBtn title={open ? "Hide" : "Reveal"} onClick={() => reveal(r.id)}>
                  {open ? <EyeOff size={12} /> : <Eye size={12} />}
                </IconBtn>
                <IconBtn title="Copy password" onClick={() => copy(r.id)}>
                  {copied === r.id ? <Check size={12} color="#69cf85" /> : <Copy size={12} />}
                </IconBtn>
              </div>
              {open && (
                <div style={{
                  marginTop: 6, fontSize: 13, color: "#e0e0e0", fontFamily: "monospace",
                  background: "rgba(0,0,0,0.35)", borderRadius: 4, padding: "5px 7px",
                  wordBreak: "break-all", userSelect: "all",
                }}>
                  {shown[r.id]}
                </div>
              )}
            </div>
          );
        })}
        {filtered.length === 0 && <Hint>No matches.</Hint>}
      </div>
      <Hint>Stored encrypted (AES-256-GCM), decrypted locally with your Windows account only when you reveal one. Read-only.</Hint>
    </div>
  );
}

function TextInput({ value, placeholder, onChange, password }: {
  value: string; placeholder: string; onChange: (v: string) => void; password?: boolean;
}) {
  return (
    <input
      type={password ? "password" : "text"}
      value={value}
      placeholder={placeholder}
      onChange={(e) => onChange(e.target.value)}
      spellCheck={false}
      style={{
        width: "100%", fontSize: 13, color: "#aaa",
        background: "rgba(255,255,255,0.04)", border: "1px solid rgba(255,255,255,0.07)",
        borderRadius: 5, padding: "6px 8px", marginBottom: 8,
      }}
    />
  );
}

function UpdatesSection() {
  if (RENDERER_LAB) return <small>Local renderer lab · automatic updates off</small>;
  return <ReleaseUpdates/>;
}
function ReleaseUpdates() {
  const [ver, setVer] = useState("");
  const [checking, setChecking] = useState(false);
  const [upToDate, setUpToDate] = useState(false);

  useEffect(() => {
    getVersion().then(setVer).catch(() => {});
    const onUtd = () => { setChecking(false); setUpToDate(true); };
    // any banner state change (update found) also ends the "checking" spinner
    const onFound = () => { setChecking(false); setUpToDate(false); };
    window.addEventListener("zro:update-uptodate", onUtd);
    window.addEventListener("zro:update-available", onFound);
    return () => {
      window.removeEventListener("zro:update-uptodate", onUtd);
      window.removeEventListener("zro:update-available", onFound);
    };
  }, []);

  function check() {
    setChecking(true);
    setUpToDate(false);
    window.dispatchEvent(new CustomEvent("zro:check-update"));
    // safety: drop the spinner even if nothing responds
    setTimeout(() => setChecking(false), 8000);
  }

  return (
    <div className="zp-line">
      <span className="zp-grow">zro {ver || "…"}</span>
      <button className="zp-btn" onClick={check} disabled={checking}>
        <RefreshCw size={13} className={checking ? "animate-spin" : ""} />
        {checking ? "Checking…" : "Check for updates"}
      </button>
      {upToDate && (
        <div style={{ display: "flex", alignItems: "center", gap: 5, marginTop: 8, fontSize: 13, color: "#4f80f5" }}>
          <Check size={12} /> You're on the latest version.
        </div>
      )}
    </div>
  );
}
