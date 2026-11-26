// Typed wrappers around the Rust commands in app/src-tauri/src/lib.rs.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";

export type Crop = { x: number; y: number; w: number; h: number };
export type Block =
  | { kind: "text"; text: string }
  | { kind: "image"; media: string; alt?: string; crop?: Crop }
  | { kind: "audio"; media: string; label?: string };
export type Side = Block[];
export type Fields = Record<string, Side>;

export type DeckSettings = { desired_retention: number; new_per_day: number };
export type Deck = {
  id: string;
  name: string;
  parent_id: string | null;
  description: string;
  settings: DeckSettings;
  created_at: number;
  updated_at: number;
};
export type DeckSummary = {
  deck: Deck;
  total_cards: number;
  new_today: number;
  learning: number;
  review: number;
};
export type CardTemplate = { name: string; front: string[]; back: string[] };
export type NoteType = { id: string; name: string; fields: string[]; templates: CardTemplate[] };
export type Note = {
  id: string;
  deck_id: string;
  note_type_id: string;
  fields: Fields;
  tags: string[];
  source_ref: string | null;
  created_at: number;
  updated_at: number;
};
export type CardState = "new" | "learning" | "review" | "relearning";
export type Schedule = {
  state: CardState;
  due: number;
  memory: { stability: number; difficulty: number; stability_fast: number } | null;
  reps: number;
  lapses: number;
  last_review: number | null;
};
export type Card = { id: string; note_id: string; deck_id: string; template_ord: number; schedule: Schedule };
export type Rating = "again" | "hard" | "good" | "easy";
export type StudyCard = {
  card: Card;
  deck_name: string;
  front: Side;
  back: Side;
  buttons: { rating: Rating; interval_ms: number }[];
};
export type MediaInfo = { sha256: string; mime: string };
export type ImportReport = { deck_id: string; deck_name: string; notes: number; missing_images: string[] };
export type AppInfo = { version: string; collection_dir: string; crash_reports: boolean | null };

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  setCrashReports: (enabled: boolean) => invoke<void>("set_crash_reports", { enabled }),

  listDecks: () => invoke<DeckSummary[]>("list_decks"),
  createDeck: (name: string) => invoke<Deck>("create_deck", { name }),
  updateDeck: (id: string, name: string, description: string, settings: DeckSettings) =>
    invoke<Deck>("update_deck", { id, name, description, settings }),
  deleteDeck: (id: string) => invoke<void>("delete_deck", { id }),

  noteTypes: () => invoke<NoteType[]>("note_types"),
  listNotes: (deckId: string) => invoke<Note[]>("list_notes", { deckId }),
  searchNotes: (query: string) => invoke<Note[]>("search_notes", { query }),
  addNote: (deckId: string, noteTypeId: string, fields: Fields, tags: string[]) =>
    invoke<Note>("add_note", { deckId, noteTypeId, fields, tags }),
  updateNote: (id: string, fields: Fields, tags: string[]) =>
    invoke<Note>("update_note", { id, fields, tags }),
  deleteNote: (id: string) => invoke<void>("delete_note", { id }),
  noteCards: (noteId: string) => invoke<Card[]>("note_cards", { noteId }),

  /** Sends the file as raw bytes, not JSON. */
  addMedia: async (file: File) =>
    invoke<MediaInfo>("add_media", new Uint8Array(await file.arrayBuffer()), {
      headers: { "x-file-name": encodeURIComponent(file.name) },
    }),

  nextCard: (deckId: string | null) => invoke<StudyCard | null>("next_card", { deckId }),
  answerCard: (cardId: string, rating: Rating, elapsedMs: number) =>
    invoke<Schedule>("answer_card", { cardId, rating, elapsedMs }),

  importPrototypeDeck: (path: string) => invoke<ImportReport>("import_prototype_deck", { path }),
};

export const mediaUrl = (sha: string) => convertFileSrc(sha, "media");

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
