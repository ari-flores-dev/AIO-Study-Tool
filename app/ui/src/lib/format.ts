import type { Block, Language } from "./api";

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

/**
 * The `lang` attribute for a piece of card text, so the right font and glyph shapes are
 * used: Chinese, Japanese and Korean share many characters that are drawn differently in
 * each, and only `lang` tells the browser which. Kana means Japanese and Hangul Korean
 * whatever the deck says; text in Chinese characters only follows the deck's language.
 * Undefined leaves the app's default (English) in place.
 */
export function textLang(text: string, deckLanguage?: Language | null): string | undefined {
  if (/[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text)) return "ja";
  if (/\p{Script=Hangul}/u.test(text)) return "ko";
  if (/\p{Script=Han}/u.test(text)) {
    if (deckLanguage === "ja") return "ja";
    if (deckLanguage === "yue") return "zh-HK";
    if (deckLanguage === "ko") return "ko";
    return "zh-Hans";
  }
  if (/\p{Script=Arabic}/u.test(text)) return "ar";
  if (/\p{Script=Devanagari}/u.test(text)) return "hi";
  if (/\p{Script=Cyrillic}/u.test(text)) return "ru";
  return deckLanguage ?? undefined;
}
