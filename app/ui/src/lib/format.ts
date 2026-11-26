import type { Block } from "./api";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** Short label for a button interval: "1m", "14h", "5d", "3mo", "1.4y". */
export function formatInterval(ms: number): string {
  if (ms < HOUR) return `${Math.max(1, Math.round(ms / MIN))}m`;
  if (ms < DAY) return `${Math.round(ms / HOUR)}h`;
  const days = Math.round(ms / DAY);
  if (days < 31) return `${days}d`;
  if (days < 365) return `${Math.round(days / 30.4)}mo`;
  const years = days / 365;
  return `${years < 10 ? years.toFixed(1) : Math.round(years)}y`;
}

/** Spoken form for screen readers: "in 5 days". */
export function describeInterval(ms: number): string {
  const label = formatInterval(ms);
  const n = parseFloat(label);
  const unit = label.replace(/[\d.]/g, "");
  const words: Record<string, string> = { m: "minute", h: "hour", d: "day", mo: "month", y: "year" };
  const word = words[unit] ?? unit;
  return `in ${n} ${word}${n === 1 ? "" : "s"}`;
}

/** One-line preview of a side for lists. */
export function sidePreview(side: Block[] | undefined): string {
  if (!side || side.length === 0) return "";
  return side
    .map((b) =>
      b.kind === "text" ? b.text : b.kind === "image" ? `🖼 ${b.alt ?? "image"}` : `🔊 ${b.label ?? "audio"}`,
    )
    .join(" ")
    .trim();
}
