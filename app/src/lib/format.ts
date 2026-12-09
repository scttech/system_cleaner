import type { Outcome, RawPath } from "./types";

export function humanBytes(n: number): string {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return i === 0 ? `${v} B` : `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
}

/** A path for display. Non-Unicode paths show a placeholder; the backend still has the exact bytes. */
export function pathText(p: RawPath): string {
  if (typeof p === "string") return p;
  try {
    return String.fromCharCode(...p.raw.filter((u) => u < 0x10000));
  } catch {
    return "(path with unusual characters)";
  }
}

export function dateText(unix: number | null | undefined): string {
  if (unix == null) return "unknown date";
  return new Date(unix * 1000).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
}

export function ageText(secs: number | null | undefined): string {
  if (secs == null) return "default";
  if (secs === 0) return "none";
  const day = 86400;
  if (secs % (7 * day) === 0) return `${secs / (7 * day)} week${secs === 7 * day ? "" : "s"}`;
  if (secs % day === 0) return `${secs / day} day${secs === day ? "" : "s"}`;
  if (secs % 3600 === 0) return `${secs / 3600} hour${secs === 3600 ? "" : "s"}`;
  return `${secs} s`;
}

export function outcomeKind(o: Outcome): string {
  return typeof o === "string" ? o : Object.keys(o)[0];
}

export function outcomeReason(o: Outcome): string | null {
  if (typeof o === "string") return null;
  const v = Object.values(o)[0] as { reason?: string; message?: string };
  return v.reason ?? v.message ?? null;
}

export function shortenPath(p: string, max = 70): string {
  return p.length <= max ? p : "…" + p.slice(p.length - (max - 1));
}

export const RISK_LABEL = { safe: "Safe", review: "Review", advanced: "Advanced" } as const;
export const REBUILD_LABEL = {
  none: "Nothing to rebuild",
  low: "Quick to rebuild",
  moderate: "Takes a while to rebuild",
  high: "Slow or hard to rebuild",
} as const;
