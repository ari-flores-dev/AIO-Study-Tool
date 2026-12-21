import type { Language } from "./api";

// On-screen keys for languages with their own script, for learners without that keyboard
// installed. Pasting and the system's own keyboards (IMEs) work in every answer box too.

/** Rows of keys for a language, or null when typing it needs a system keyboard. */
export function keyRows(lang: Language | null, katakana = false): string[][] | null {
  const rows = (s: string) => s.split("\n").map((r) => r.split(" ").filter(Boolean));
  switch (lang) {
    case "ru":
      return rows("й ц у к е н г ш щ з х ъ\nф ы в а п р о л д ж э\nя ч с м и т ь б ю ё");
    case "ar":
      return rows("ض ص ث ق ف غ ع ه خ ح ج د\nش س ي ب ل ا ت ن م ك ط\nذ ئ ء ؤ ر ى ة و ز ظ\nأ إ آ ؟ ، ـَ ـِ ـُ ـْ ـّ".replaceAll("ـ", ""));
    case "hi":
      return rows(
        "अ आ इ ई उ ऊ ऋ ए ऐ ओ औ\nा ि ी ु ू ृ े ै ो ौ ं ँ ः ् ़\nक ख ग घ ङ च छ ज झ ञ\nट ठ ड ढ ण त थ द ध न\nप फ ब भ म य र ल व\nश ष स ह क्ष त्र ज्ञ ।",
      );
    case "ko":
      return rows("ㅂ ㅈ ㄷ ㄱ ㅅ ㅛ ㅕ ㅑ ㅐ ㅔ\nㅁ ㄴ ㅇ ㄹ ㅎ ㅗ ㅓ ㅏ ㅣ\nㅋ ㅌ ㅊ ㅍ ㅠ ㅜ ㅡ\nㅃ ㅉ ㄸ ㄲ ㅆ ㅒ ㅖ ㅘ ㅙ ㅚ ㅝ ㅞ ㅟ ㅢ");
    case "ja": {
      const kana = rows(
        "あ い う え お か き く け こ\nさ し す せ そ た ち つ て と\nな に ぬ ね の は ひ ふ へ ほ\nま み む め も や ゆ よ わ を\nら り る れ ろ ん ゃ ゅ ょ っ\nが ぎ ぐ げ ご ざ じ ず ぜ ぞ\nだ ぢ づ で ど ば び ぶ べ ぼ\nぱ ぴ ぷ ぺ ぽ ー 、 。",
      );
      return katakana ? kana.map((r) => r.map(toKatakana)) : kana;
    }
    case "zh":
      // Pinyin with tone marks; numbers work too (ni3 hao3). Characters need a pinyin
      // keyboard or drawing.
      return rows("ā á ǎ à ē é ě è\nī í ǐ ì ō ó ǒ ò\nū ú ǔ ù ǖ ǘ ǚ ǜ ü");
    default:
      return null;
  }
}

/** Languages written in their own script, where drawing an answer makes sense. */
export function canDraw(lang: Language | null): boolean {
  return lang !== null && ["ru", "ar", "hi", "ko", "ja", "zh", "yue"].includes(lang);
}

function toKatakana(s: string): string {
  return [...s].map((c) => {
    const n = c.codePointAt(0)!;
    return n >= 0x3041 && n <= 0x3096 ? String.fromCodePoint(n + 0x60) : c;
  }).join("");
}

const L = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const V = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ";
const T = " ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";
const syllable = (l: number, v: number, t: number) => String.fromCharCode(0xac00 + (l * 21 + v) * 28 + t);

/**
 * Korean: what to put in place of `prev` (the character before the cursor, or "") when
 * jamo `key` is pressed, so jamo join into syllable blocks as on a Korean keyboard:
 * ㄱ + ㅏ = 가, 가 + ㄴ = 간, 간 + ㅏ = 가나.
 */
export function composeKorean(prev: string, key: string): string {
  const code = prev ? prev.charCodeAt(0) - 0xac00 : -1;
  const isSyl = code >= 0 && code < 11172;
  const [l, v, t] = isSyl ? [Math.floor(code / 588), Math.floor((code % 588) / 28), code % 28] : [-1, -1, -1];
  if (V.includes(key)) {
    if (L.includes(prev) && prev) return syllable(L.indexOf(prev), V.indexOf(key), 0);
    // A simple final consonant moves to start the next syllable.
    if (isSyl && t > 0 && L.includes(T[t]!)) return syllable(l, v, 0) + syllable(L.indexOf(T[t]!), V.indexOf(key), 0);
  } else if (isSyl && t === 0 && T.indexOf(key) > 0) {
    return syllable(l, v, T.indexOf(key));
  }
  return prev + key;
}

/** Type `key` at the cursor of `input`, returning the new value. */
export function typeKey(input: HTMLInputElement, lang: Language | null, key: string): string {
  const value = input.value;
  const start = input.selectionStart ?? value.length;
  const end = input.selectionEnd ?? value.length;
  let before = value.slice(0, start);
  let insert = key;
  if (lang === "ko" && start === end && before) {
    insert = composeKorean(before.slice(-1), key);
    before = before.slice(0, -1);
  }
  const next = before + insert + value.slice(end);
  const caret = before.length + insert.length;
  queueMicrotask(() => {
    input.focus();
    input.setSelectionRange(caret, caret);
  });
  return next;
}
