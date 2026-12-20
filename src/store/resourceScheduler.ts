import { MemoryPressure, retentionScore } from "./resourceAlgorithms";
/** Deterministic policy, separate from WebView/React so races and costs can be tested. */
export interface ResourceTab {
  id: string;
  lastActiveAt?: number;
  isLoading: boolean;
  pendingLoad?: boolean;
  speculative?: boolean;
  reader?: unknown;
  hibernated?: boolean;
  suspended?: boolean;
  audible?: boolean;
  mediaPlaying?: boolean;
  hadMedia?: boolean;
  keepAwake?: boolean;
  sleepProtected?: boolean;
  reuseScore?: number;
  reuseUpdatedAt?: number;
  loadCostMs?: number;
}

export interface ResourceState {
  tabs: ResourceTab[];
  activeTabId: string | null;
  memoryPressure?: MemoryPressure;
  settings: { compactTabs?: boolean; liveTabLimit: number; hibernateAfterMin: number; backgroundLoadLimit: number };
}

export type ResourceAction = { id: string; kind: "load" | "freeze" | "hibernate" };
export interface ResourcePlan { action?: ResourceAction; nextAt: number }

const MINUTE = 60_000;

export function planResources(
  state: ResourceState, now: number, retryAt?: ReadonlyMap<string, number>, onlyId?: string,
): ResourcePlan {
  const { tabs, activeTabId, settings } = state;
  const pressure = state.memoryPressure ?? "normal";
  const compact = settings.compactTabs && settings.liveTabLimit > 0;
  const cap = compact || pressure === "critical" ? 1 : pressure === "elevated"
    ? Math.max(1, Math.floor((settings.liveTabLimit || 3) / 2)) : settings.liveTabLimit;
  const loadLimit = pressure === "critical" ? 0 : pressure === "elevated"
    ? Math.min(1, settings.backgroundLoadLimit) : settings.backgroundLoadLimit;
  let nextAt = Infinity;
  let loadAction: ResourceAction | undefined;
  // Rechecking one queued operation must still count every live tab for the
  // load limit and priority rank, but never allocate a retry map of all IDs.
  const retry = (id: string) => onlyId !== undefined && id !== onlyId ? Infinity : retryAt?.get(id) ?? 0;
  let foregroundBusy = false, loading = 0, speculative = 0;
  // A queue of links must not turn into hundreds of unvisited WebViews.
  // Suspended renderers still consume RAM, so count them until unloaded.
  const previewLimit = cap > 0 ? cap : Infinity;
  let ordinaryLive = 0;
  const candidates: {tab: ResourceTab; score:number}[] = [];
  for (const tab of tabs) {
    if (tab.id === activeTabId) { foregroundBusy = tab.isLoading; continue; }
    if (tab.reader) continue;
    if (tab.pendingLoad) {
      if (!loadAction && loadLimit > 0) {
        const deadline = retry(tab.id);
        if (deadline <= now) loadAction = {id:tab.id,kind:"load"};
        else nextAt = Math.min(nextAt, deadline);
      }
      continue;
    }
    if (tab.hibernated) continue;
    if (tab.speculative) speculative++;
    ordinaryLive++;
    if (tab.isLoading) { loading++; continue; }
    if (!tab.audible && !tab.mediaPlaying && !tab.keepAwake && tab.lastActiveAt !== undefined)
      candidates.push({tab,score:retentionScore(tab,now)});
  }
  if (foregroundBusy || loading >= loadLimit || speculative >= previewLimit || (compact && ordinaryLive >= cap)) loadAction = undefined;
  candidates.sort((a,b) => b.score - a.score);
  // Work from coldest to hottest. A recent tab gets a 20-second grace even
  // over the cap; repeated quick switching must not become freeze/thaw churn.
  for (let i = candidates.length - 1; i >= 0; i--) {
    const {tab} = candidates[i];
    const overflow = cap > 0 && i >= cap;
    const freezeGrace = compact && overflow ? 4_000 : pressure === "critical" ? 5_000 : pressure === "elevated" ? 15_000 : overflow ? 20_000 : MINUTE;
    const freezeAt = tab.lastActiveAt! + freezeGrace;
    // Capturing state resumes a renderer and executes script: defer that work
    // while the foreground is loading. Cheap suspension is still permitted.
    const canDiscard = !foregroundBusy && settings.hibernateAfterMin > 0 && !tab.hadMedia && !tab.sleepProtected;
    const pressureDeadline = pressure === "critical" ? 1 : pressure === "elevated" ? 2 : Infinity;
    const delay = compact && overflow ? 15_000 :
      Math.min(settings.hibernateAfterMin, overflow ? 5 : Infinity, pressureDeadline) * MINUTE;
    const discardAt = canDiscard ? tab.lastActiveAt! + delay : Infinity;
    const dueAt = Math.max(retry(tab.id), Math.min(tab.suspended ? Infinity : freezeAt, discardAt));
    if (dueAt <= now) {
      return { action: { id: tab.id, kind: discardAt <= now ? "hibernate" : "freeze" }, nextAt: now };
    }
    nextAt = Math.min(nextAt, dueAt);
  }
  // Reclaim overdue tabs before admitting more work. Otherwise a stream of
  // quickly-loaded pages could starve sleep indefinitely and accumulate RAM.
  return loadAction ? { action: loadAction, nextAt: now } : { nextAt };
}

interface SchedulerHost {
  state(): ResourceState;
  visible(): boolean;
  now(): number;
  run(action: ResourceAction): Promise<void>;
  setTimer(fn: () => void, ms: number): unknown;
  clearTimer(timer: unknown): void;
  sampleResources?(): Promise<void>;
}

/** One deadline timer and at most one operation in flight; no polling while
 * idle/hidden, no overlapping sweeps, bounded retry on native refusal. */
export function createResourceScheduler(host: SchedulerHost) {
  let timer: unknown;
  let busy = false;
  let disposed = false;
  let notBefore = 0;
  const retries = new Map<string, number>();
  let nextSampleAt = 0;
  function cancelTimer() {
    if (timer !== undefined) host.clearTimer(timer);
    timer = undefined;
  }
  function notify() {
    cancelTimer();
    if (disposed || busy || !host.visible()) return;
    const state = host.state();
    if (retries.size) {
      const ids = new Set(state.tabs.map(t => t.id));
      for (const id of retries.keys()) if (!ids.has(id)) retries.delete(id);
    }
    const plan = planResources(state, host.now(), retries);
    const sampleAt = host.sampleResources && state.tabs.some(t => !t.hibernated || t.pendingLoad) ? nextSampleAt : Infinity;
    const nextAt = Math.min(plan.nextAt, sampleAt);
    if (!Number.isFinite(nextAt)) return;
    timer = host.setTimer(() => { timer = undefined; void tick(); },
      Math.max(0, notBefore - host.now(), nextAt - host.now()));
  }
  async function tick() {
    if (disposed || busy || !host.visible()) return;
    if (host.sampleResources && host.now() >= nextSampleAt) {
      busy = true;
      try { await host.sampleResources(); } catch { /* keep last known pressure */ }
      finally {
        nextSampleAt = host.now() + ((host.state().memoryPressure ?? "normal") === "normal" ? 30_000 : 10_000);
        busy = false;
      }
      if (disposed || !host.visible()) return;
    }
    const action = planResources(host.state(), host.now(), retries).action;
    if (!action) { notify(); return; }
    busy = true;
    try {
      await host.run(action);
      retries.delete(action.id);
    } catch {
      retries.set(action.id, host.now() + MINUTE);
    } finally {
      busy = false;
      // Spread native work across time rather than dumping a large batch
      // onto the Windows UI thread when many tabs become eligible together.
      // Loads are already bounded by foreground activity, pressure and the
      // concurrency limit. Allow the next vacant slot after one short yield.
      notBefore = host.now() + (action.kind === "load" ? 60 : host.state().settings.compactTabs ? 180 : 750);
      notify();
    }
  }
  return { notify, dispose() { disposed = true; cancelTimer(); retries.clear(); } };
}
