import { create } from "zustand";
import { persist } from "zustand/middleware";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useBrowserStore } from "./tabs";
import { tauriStorage } from "./tauriStorage";

export interface Extension {
  id: string;
  store_id?: string | null;
  name: string;
  enabled: boolean;
  version: string;
  popup: string | null;
  options?: string | null;
  side_panel?: string | null;
  has_icon: boolean;
  /** Dev extension loaded from a user folder (vs a Web Store CRX we manage) */
  unpacked: boolean;
}

interface ExtStore {
  items: Extension[];
  /** Extension ids pinned to the top bar (own icon) */
  pinned: string[];
  /** Data-URL icon cache, keyed by ext id */
  icons: Record<string, string>;
  loading: boolean;
  error: string | null;

  /** Ids currently mid-reload — spins the reload button. */
  reloading: Record<string, true>;

  refresh: () => Promise<void>;
  reload: (extId: string) => Promise<void>;
  installCrx: (extId: string, store?: "chrome" | "edge") => Promise<void>;
  installUnpacked: () => Promise<void>;
  remove: (extId: string) => Promise<void>;
  setEnabled: (extId: string, enabled: boolean) => Promise<void>;
  togglePin: (extId: string) => void;
  isInstalled: (extId: string) => boolean;
}

const currentProfile = () => useBrowserStore.getState().settings.activeProfileId || "default";
let refreshGeneration = 0;

export function launchExtension(ext: Extension, anchor: HTMLElement) {
  if (!ext.enabled) return;
  if (!ext.popup) {
    const page = ext.side_panel || ext.options;
    if (page) return useBrowserStore.getState().createTab(`chrome-extension://${ext.id}/${page}`);
    window.dispatchEvent(new Event("zro:manage-extensions"));
    return;
  }
  const r = anchor.getBoundingClientRect();
  const profile = currentProfile();
  return invoke("open_extension_popup", {
    extId: ext.id, profile, popup: ext.popup, anchorX: r.left, anchorY: r.bottom + 6,
  }).catch(error => {
    if (profile !== currentProfile()) return;
    window.dispatchEvent(new Event("zro:manage-extensions"));
    useExtStore.setState({ error: String(error) });
  });
}
export const useExtStore = create<ExtStore>()(
  persist(
    (set, get) => ({
      items: [],
      pinned: [],
      icons: {},
      loading: false,
      error: null,
      reloading: {},

      refresh: async () => {
        const serial = ++refreshGeneration;
        const profile = currentProfile();
        set({ loading: true });
        try {
          const items = await invoke<Extension[]>("list_extensions", { profile });
          if (serial !== refreshGeneration) return;
          set({ items, loading: false, error: null });
          // Fetch any icons we don't have yet
          for (const ext of items) {
            if (ext.has_icon && !get().icons[ext.id]) {
              invoke<string | null>("get_extension_icon", { extId: ext.id, profile })
                .then((icon) => {
                  if (icon && serial === refreshGeneration) set((s) => ({ icons: { ...s.icons, [ext.id]: icon } }));
                })
                .catch(() => {});
            }
          }
          // Pins may belong to an extension still being reloaded or restored.
          // Explicit removal below is the only operation that should drop one.
        } catch (e) {
          if (serial !== refreshGeneration) return;
          set({ loading: false, error: String(e) });
        }
      },

      reload: async (extId) => {
        const profile = currentProfile();
        if (get().reloading[extId]) return;
        set((s) => ({ reloading: { ...s.reloading, [extId]: true }, error: null }));
        try {
          const ext = await invoke<Extension>("reload_extension", { extId, profile });
          if (profile !== currentProfile()) return;
          set(s => {
            const icons = {...s.icons};
            delete icons[extId]; delete icons[ext.id];
            return {icons, pinned:s.pinned.map(id => id===extId ? ext.id : id)};
          });
          await get().refresh();
        } catch (e) {
          if (profile !== currentProfile()) return;
          set({ error: String(e) });
        } finally {
          if (profile === currentProfile()) set((s) => {
            const { [extId]: _drop, ...rest } = s.reloading;
            return { reloading: rest };
          });
        }
      },

      installCrx: async (extId, store = "chrome") => {
        const profile = currentProfile();
        set({ loading: true, error: null });
        try {
          await invoke<Extension>("install_crx_extension", { extId, profile, store });
          await get().refresh();
        } catch (e) {
          if (profile !== currentProfile()) return;
          set({ loading: false, error: String(e) });
          throw e;
        }
      },

      installUnpacked: async () => {
        const profile = currentProfile();
        set({ loading: true, error: null });
        try {
          await invoke<Extension | null>("install_unpacked_extension", { profile });
          await get().refresh();
        } catch (e) {
          if (profile !== currentProfile()) return;
          set({ loading: false, error: String(e) });
          throw e;
        }
      },

      remove: async (extId) => {
        const profile = currentProfile();
        try {
          if (!await invoke<boolean>("remove_extension", { extId, profile }) || profile !== currentProfile()) return;
          set((s) => ({
            pinned: s.pinned.filter((p) => p !== extId),
            icons: Object.fromEntries(Object.entries(s.icons).filter(([id]) => id !== extId)),
          }));
          await get().refresh();
        } catch (e) {
          if (profile !== currentProfile()) return;
          set({ error: String(e) });
        }
      },

      setEnabled: async (extId, enabled) => {
        const profile = currentProfile();
        set({error:null});
        try {
          await invoke("set_extension_enabled", { extId, enabled, profile });
          if (profile !== currentProfile()) return;
          set((s) => ({
            items: s.items.map((i) => (i.id === extId ? { ...i, enabled } : i)),
          }));
        } catch (e) {
          if (profile !== currentProfile()) return;
          set({ error: String(e) });
        }
      },

      togglePin: (extId) =>
        set((s) => ({
          pinned: s.pinned.includes(extId)
            ? s.pinned.filter((p) => p !== extId)
            : [...s.pinned, extId],
        })),

      isInstalled: (extId) => get().items.some((i) => i.id === extId),
    }),
    {
      name: "zro-extensions",
      storage: tauriStorage<ExtStore>("zro-extensions", (s) => ({ pinned: s.pinned })),
    }
  )
);

// A named profile may not have a live webview until its first tab wakes.
let pendingProfile: string | undefined;
useBrowserStore.subscribe((state, prev) => {
  const profile = state.settings.activeProfileId;
  if (profile !== prev.settings.activeProfileId) {
    ++refreshGeneration;
    useExtStore.setState({items:[], icons:{}, reloading:{}, loading:true, error:null});
    pendingProfile = profile;
  }
  if (pendingProfile && (profile === "default" || state.tabs.some(t => t.profileId === pendingProfile && !t.hibernated && !t.isLoading))) {
    pendingProfile = undefined;
    void useExtStore.getState().refresh();
  }
});
window.addEventListener("zro:profile-ready", e => {
  if (pendingProfile && pendingProfile === (e as CustomEvent).detail && pendingProfile === currentProfile()) {
    pendingProfile = undefined;
    void useExtStore.getState().refresh();
  }
});
setTimeout(() => void useExtStore.getState().refresh(), 1500);
void listen("extensions-changed", () => useExtStore.getState().refresh());
