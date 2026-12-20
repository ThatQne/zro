import type { Folder, Tab } from "./tabs";

export function inProfile(x: { profileId?: string }, profileId: string): boolean {
  return (x.profileId ?? "default") === profileId;
}

/** The sidebar renders folders first, then loose tabs, in their saved order.
 * A tab with no matching folder still belongs in the sidebar as a loose tab. */
export function getSidebarTabs(tabs: Tab[], folders: Folder[], profileId: string, incognito: boolean) {
  const groups = incognito ? [] : folders.filter((folder) => inProfile(folder, profileId))
    .map((folder) => ({ folder, tabs: [] as Tab[] }));
  const byFolder = new Map(groups.map((group) => [group.folder.id, group.tabs]));
  const looseTabs: Tab[] = [];
  for (const tab of tabs) {
    if (!!tab.incognito !== incognito || !inProfile(tab, profileId)) continue;
    const group = tab.folderId ? byFolder.get(tab.folderId) : undefined;
    (group ?? looseTabs).push(tab);
  }
  return { groups, looseTabs };
}

export function sidebarTabOrder(tabs: Tab[], folders: Folder[], profileId: string, incognito: boolean): Tab[] {
  const { groups, looseTabs } = getSidebarTabs(tabs, folders, profileId, incognito);
  // Renderer status and folder expansion do not change keyboard order.
  return groups.flatMap((group) => group.tabs).concat(looseTabs);
}
