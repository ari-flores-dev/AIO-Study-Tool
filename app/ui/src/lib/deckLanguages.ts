import { api, type Language } from "./api";

// Each deck's language, for tagging card text (see textLang in format.ts). Loaded once per
// study session; a deck missing from the list just gets no hint.
let cache: Promise<Map<string, Language | null>> | null = null;

export function deckLanguages(refresh = false): Promise<Map<string, Language | null>> {
  if (!cache || refresh) {
    cache = api
      .listDecks()
      .then((decks) => new Map(decks.map((d) => [d.deck.id, d.deck.settings.language] as const)))
      .catch(() => new Map());
  }
  return cache;
}
