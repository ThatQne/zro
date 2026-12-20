import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, FileUp } from "lucide-react";
import { v4 as uuid } from "uuid";
import { useBrowserStore } from "../store/tabs";
import { useExtStore } from "../store/extensions";
import { makeBackup, parseBackup, mergeSession } from "../store/backup";

export default function BackupSection() {
  const [pending, preview] = useState<ReturnType<typeof parseBackup> | null>(null);
  const [message, status] = useState("");
  const [busy, setBusy] = useState(false);
  async function run(action: "save" | "read" | "merge") {
    setBusy(true); status("");
    try {
      if (action === "read") {
        const text = await invoke<string | null>("import_backup");
        if (text) preview(parseBackup(text));
        return;
      }
      const { useAiStore } = await import("../store/ai");
      for (const store of [useBrowserStore, useAiStore, useExtStore]) {
        if (!store.persist.hasHydrated()) await store.persist.rehydrate();
        if (!store.persist.hasHydrated()) throw Error("Session is not ready. Try again.");
      }
      const s = useBrowserStore.getState(), ext = useExtStore.getState(), ai = useAiStore.getState();
      if (action === "save") {
        const data = JSON.stringify(makeBackup(s,ext.pinned,ai.threads));
        parseBackup(data);
        if (await invoke<boolean>("export_backup",{data})) status("Backup saved.");
      } else if (pending) {
        const { profiles, ...merged } = mergeSession(s,pending,uuid);
        useBrowserStore.setState({ ...merged, settings:{ ...s.settings, ...pending.preferences, profiles } });
        useExtStore.setState({ pinned:[...new Set([...ext.pinned,...pending.pinned])] });
        const chats = pending.threads.slice(0, Math.max(0, 50 - ai.threads.length));
        useAiStore.setState({ threads:[...ai.threads,...chats.map(t => ({...t,id:"thread-"+uuid()}))] });
        preview(null); status("Imported. Restored tabs will load when selected." +
          (chats.length < pending.threads.length ? " Kept existing chats; skipped " + (pending.threads.length - chats.length) + " over the 50-chat limit." : ""));
      }
    } catch(e) { status(e instanceof SyntaxError ? "Not a valid JSON backup." : String(e)); }
    finally { setBusy(false); }
  }
  return <>
    <div className="zp-line zp-backup">
      <button className="zp-btn primary" disabled={busy} onClick={() => run("save")}><Download size={15}/>Save backup</button>
      <button className="zp-btn" disabled={busy} onClick={() => run("read")}><FileUp size={15}/>Import file</button>
    </div>
    {pending && <div className="zp-confirm">
      <b>Merge with this browser?</b>
      <span>{pending.tabs.length} tabs · {pending.folders.length} folders · {pending.history.length} visits · {pending.threads.length} chats</span>
      <small>Replaces search, toolbar and performance preferences. Adds tabs and chats. Keeps the newest 5,000 visits and saves up to 50 chats.</small>
      <div className="zp-line"><button className="zp-btn primary" disabled={busy} onClick={() => run("merge")}>Import backup</button>
        <button className="zp-btn" disabled={busy} onClick={() => preview(null)}>Cancel</button></div>
    </div>}
    {message && <div role="status">{message}</div>}
    <small>Unencrypted JSON · Tabs, folders, history, profiles, preferences, pins and chats. Excludes private tabs, saved passwords, cookies, custom CSS and extension files.</small>
  </>;
}
