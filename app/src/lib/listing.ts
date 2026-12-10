// Searching and sorting what is on screen. These return *positions* in the original lists,
// never copies, because positions are how a selection is sent to the backend.
import { pathText } from "./format";
import type { DupeGroup, OldFile, ScanItem } from "./types";

export const ITEM_SORTS = {
  largest: "Largest first",
  smallest: "Smallest first",
  newest: "Newest first",
  oldest: "Oldest first",
  path: "Path A to Z",
} as const;
export type ItemSort = keyof typeof ITEM_SORTS;

export const GROUP_SORTS = {
  space: "Most space to free",
  size: "Largest file",
  copies: "Most copies",
  path: "Path A to Z",
} as const;
export type GroupSort = keyof typeof GROUP_SORTS;

/** True if the text contains every word of the search, ignoring case. */
export function matches(text: string, query: string): boolean {
  const t = text.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => t.includes(word));
}

export function listItems(items: ScanItem[], query: string, sort: ItemSort): number[] {
  const found = items.map((_, i) => i).filter((i) => !query.trim() || matches(pathText(items[i].path), query.trim()));
  const date = (i: number) => items[i].modified_unix ?? 0;
  const compare: Record<ItemSort, (a: number, b: number) => number> = {
    largest: (a, b) => items[b].bytes - items[a].bytes,
    smallest: (a, b) => items[a].bytes - items[b].bytes,
    newest: (a, b) => date(b) - date(a),
    oldest: (a, b) => date(a) - date(b),
    path: (a, b) => pathText(items[a].path).localeCompare(pathText(items[b].path)),
  };
  return found.sort(compare[sort]);
}

export const OLD_SORTS = {
  largest: "Largest first",
  oldest: "Oldest first",
  path: "Path A to Z",
} as const;
export type OldSort = keyof typeof OLD_SORTS;

export function listOld(files: OldFile[], query: string, sort: OldSort): number[] {
  const q = query.trim();
  const found = files.map((_, i) => i).filter((i) => !q || matches(pathText(files[i].path), q));
  const compare: Record<OldSort, (a: number, b: number) => number> = {
    largest: (a, b) => files[b].bytes - files[a].bytes,
    oldest: (a, b) => files[a].changed_unix - files[b].changed_unix,
    path: (a, b) => pathText(files[a].path).localeCompare(pathText(files[b].path)),
  };
  return found.sort(compare[sort]);
}

/** Groups where any copy matches; the whole group is shown so every copy stays in view. */
export function listGroups(groups: DupeGroup[], query: string, sort: GroupSort): number[] {
  const q = query.trim();
  const found = groups.map((_, i) => i).filter((i) => !q || groups[i].files.some((f) => matches(pathText(f.path), q)));
  const space = (i: number) => groups[i].bytes_each * (groups[i].files.length - 1);
  const first = (i: number) => pathText(groups[i].files[0].path);
  const compare: Record<GroupSort, (a: number, b: number) => number> = {
    space: (a, b) => space(b) - space(a),
    size: (a, b) => groups[b].bytes_each - groups[a].bytes_each,
    copies: (a, b) => groups[b].files.length - groups[a].files.length || space(b) - space(a),
    path: (a, b) => first(a).localeCompare(first(b)),
  };
  return found.sort(compare[sort]);
}
