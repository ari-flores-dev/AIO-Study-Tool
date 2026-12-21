// Typed wrappers around the Rust commands in app/src-tauri/src/lib.rs.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";

export type Crop = { x: number; y: number; w: number; h: number };
export type Block =
  | { kind: "text"; text: string }
  | { kind: "image"; media: string; alt?: string; crop?: Crop }
  | { kind: "audio"; media: string; label?: string };
export type Side = Block[];
export type Fields = Record<string, Side>;

export type Language = "en" | "es" | "fr" | "de" | "it" | "ru" | "ar" | "hi" | "ja" | "zh" | "yue" | "ko";
export const LANGUAGES: { code: Language; name: string }[] = [
  { code: "en", name: "English" },
  { code: "es", name: "Spanish" },
  { code: "fr", name: "French" },
  { code: "de", name: "German" },
  { code: "it", name: "Italian" },
  { code: "ru", name: "Russian" },
  { code: "ar", name: "Arabic" },
  { code: "hi", name: "Hindi" },
  { code: "ja", name: "Japanese" },
  { code: "zh", name: "Mandarin" },
  { code: "yue", name: "Cantonese" },
  { code: "ko", name: "Korean" },
];
export type DeckSettings = {
  desired_retention: number;
  new_per_day: number;
  language: Language | null;
  strict_answers: boolean;
};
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
export type NoteType = {
  id: string;
  name: string;
  kind: "standard" | "cloze";
  fields: string[];
  templates: CardTemplate[];
};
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

// ---- milestone 2: stats, tuning, backups ----
export type DayStat = { reviews: number; correct: number; minutes: number };
export type Stats = {
  today: DayStat;
  new_cards: number;
  learning_cards: number;
  young_cards: number;
  mature_cards: number;
  history: DayStat[];
  forecast: number[];
  retention: number | null;
  streak: number;
  total_reviews: number;
  mode_answers: number;
  tuned: boolean;
  tunable_reviews: number;
  reviews_needed_to_tune: number;
};
export type TuneReport = { applied: boolean; reviews: number; needed: number; cards_updated: number };
export type BackupInfo = { name: string; path: string; kind: string; size: number; modified: number };

// ---- milestone 3: study modes ----
export type Mode = "flashcards" | "learn" | "write" | "match" | "test";
export type SessionOptions = {
  shuffle: boolean;
  reverse: boolean;
  test_questions: number;
  test_multiple_choice: boolean;
  test_true_false: boolean;
  test_written: boolean;
  match_pairs: number;
};
export type MatchTile = { id: number; side: Side };
export type Question =
  | { kind: "multiple_choice"; prompt: Side; options: Side[] }
  | { kind: "true_false"; prompt: Side; statement: Side }
  | { kind: "written"; prompt: Side };
export type Prompt =
  | { kind: "flashcard"; front: Side; back: Side; round: number }
  | { kind: "multiple_choice"; prompt: Side; options: Side[] }
  | { kind: "written"; prompt: Side }
  | { kind: "match"; tiles: MatchTile[] }
  | { kind: "test"; questions: Question[] };
export type TestAnswer =
  | { kind: "choice"; value: number }
  | { kind: "true_false"; value: boolean }
  | { kind: "text"; value: string };
export type Answer =
  | { kind: "known"; value: boolean }
  | { kind: "choice"; value: number }
  | { kind: "text"; value: string }
  | { kind: "override" }
  | { kind: "pair"; value: [number, number] }
  | { kind: "test"; value: (TestAnswer | null)[] };
export type Verdict = "correct" | "almost_correct" | "wrong";
export type QuestionResult = {
  correct: boolean;
  verdict: Verdict;
  expected: Side;
  expected_choice: number | null;
  expected_bool: boolean | null;
};
export type Feedback = {
  correct: boolean;
  verdict: Verdict;
  expected: Side;
  expected_choice: number | null;
  results: QuestionResult[];
  score: number | null;
};
export type Progress = { done: number; total: number; correct: number; wrong: number };
export type SessionView = { id: string; mode: Mode; prompt: Prompt | null; progress: Progress; finished: boolean };
export type AnswerView = { feedback: Feedback; progress: Progress; finished: boolean };

// ---- milestone 4: import ----
export type Separator =
  | { kind: "tab" }
  | { kind: "comma" }
  | { kind: "semicolon" }
  | { kind: "new_line" }
  | { kind: "custom"; value: string };
export type DelimitedOptions = { field: Separator; row: Separator; quoted: boolean; has_header: boolean };
export type ColumnMap = { front: number; back: number; tags: number | null };
export type TextPreview = { header: string[] | null; rows: string[][]; total: number; columns: number };
export type AnkiReport = {
  decks: string[];
  notes: number;
  cards: number;
  scheduled: number;
  reviews: number;
  media: number;
  duplicates: number;
  missing_media: string[];
};
export type Draft = {
  id: string;
  front: Side;
  back: Side;
  tags: string[];
  source: string | null;
  page: number | null;
  include: boolean;
};
/** A picture found on an imported page, as part of the page and the text near it. */
export type FoundFigure = { crop: Crop; caption: string };
export type ImportPage = {
  number: number;
  image: string | null;
  text: string;
  ocr: boolean;
  figures?: FoundFigure[];
};
export type ImportJob = {
  id: string;
  kind: string;
  name: string;
  status: string;
  data: { source_file: string | null; page_count: number; pages: ImportPage[]; drafts: Draft[] };
  created_at: number;
  updated_at: number;
};
export type JobSummary = {
  id: string;
  kind: string;
  name: string;
  status: string;
  drafts: number;
  pages: number;
  updated_at: number;
};
export type TextItem = { text: string; x: number; y: number; w: number; h: number };
export type PageResult = { number: number; drafts: number; chars: number };
export type ImportTarget = { kind: "existing"; value: string } | { kind: "new"; value: string };

// ---- AI (milestone 5): everything goes through the backend Ari hosts ----
export type Tier = "basic" | "plus" | "pro";
export type BillingInterval = "month" | "year";
export type Subject = "general" | "language" | "science" | "medicine";
export type Limits = { chat: number; cards: number; lessons: number };
export type Plan = {
  tier: Tier;
  source: "trial" | "stripe" | "apple" | "google" | "dev";
  status: string;
  ends_at: number | null;
  cancel_at_period_end: boolean;
};
export type Me = {
  plan: Plan | null;
  trial_available: boolean;
  usage: Limits;
  limits: Limits;
  resets_at: number | null;
};
export type AiStatus = { server: string; consented: boolean; signed_in: boolean; me: Me | null; error: string | null };
export type ChatMessage = { role: "user" | "assistant"; text: string };
export type AiText = { text: string; usage: Limits };
export type CardHelp = { front: string; back: string; subject: Subject; language: string | null };
/** A picture described to the AI: a short id it can point at, its caption and page. */
export type FigureRef = { id: string; caption: string; label: string };

// ---- AI tutor and lessons from the learner's own material ----
export type MaterialPage = { number: number; label: string; text: string; image: string | null };
export type Material = {
  id: string;
  name: string;
  kind: string;
  subject: Subject;
  language: Language | null;
  data: { pages: MaterialPage[]; source_file: string | null };
  created_at: number;
  updated_at: number;
};
export type MaterialSummary = {
  id: string;
  name: string;
  kind: string;
  subject: Subject;
  pages: number;
  figures: number;
  units: number;
  updated_at: number;
};
/** A picture cut from a material page. The tutor calls it `f<number>`. */
export type Figure = {
  id: string;
  material_id: string;
  number: number;
  page: number | null;
  media: string;
  caption: string;
  created_at: number;
};
export type PendingFigure = { page: number; crop: Crop; caption: string };
export type Step =
  | { kind: "teach"; title: string; body: Side }
  | { kind: "card"; front: Side; back: Side }
  | { kind: "quiz"; prompt: Side; options: string[]; answer: number; explanation: string };
export type Lesson = {
  id: string;
  title: string;
  objectives: string[];
  steps: Step[];
  completed_at: number | null;
  best_score: number | null;
};
export type Unit = {
  id: string;
  title: string;
  summary: string;
  material_id: string | null;
  pages: string[];
  subject: Subject;
  language: Language | null;
  lessons: Lesson[];
  deck_id?: string | null;
  created_at: number;
  updated_at: number;
};
export type TutorReply = { text: string; figures: string[]; usage: Limits };
export type Course = {
  id: string;
  title: string;
  description: string;
  origin: "starter" | "user";
  subject: Subject;
  language: Language | null;
  starter: { key: string; version: number } | null;
  units: string[];
  deck_id: string | null;
  created_at: number;
  updated_at: number;
};
export type LessonState = "done" | "next" | "locked";
export type CourseView = { course: Course; units: Unit[]; states: LessonState[][]; medical_ok: boolean };
export type CourseProgress = { xp_today: number; xp_total: number; streak: number; can_repair: boolean };
export type CourseSummary = {
  course: Course;
  lessons: number;
  done: number;
  next: { unit_id: string; lesson_id: string; title: string } | null;
};
export type StarterSummary = {
  key: string;
  title: string;
  description: string;
  subject: Subject;
  language: Language | null;
  lessons: number;
};
export type CoursesHome = {
  courses: CourseSummary[];
  starters: StarterSummary[];
  progress: CourseProgress;
  medical_ok: boolean;
};
export type LessonDone = { unit: Unit; xp: number; progress: CourseProgress; cards_added: number };
/** Premed and medicine courses show the medical disclaimer. */
export const isMedical = (subject: Subject) => subject === "science" || subject === "medicine";
export const SUBJECTS: { value: Subject; label: string }[] = [
  { value: "general", label: "General" },
  { value: "language", label: "Language learning" },
  { value: "science", label: "Premed science and math" },
  { value: "medicine", label: "Medical school" },
];

/** Plans as shown in the app, from the pricing decision of Dec 3, 2026. */
export const PLANS: { tier: Tier; name: string; month: number; year: number; limits: Limits; blurb: string }[] = [
  { tier: "basic", name: "Basic", month: 4.99, year: 39.99, limits: { chat: 300, cards: 2000, lessons: 5 }, blurb: "For casual learners" },
  { tier: "plus", name: "Plus", month: 9.99, year: 79.99, limits: { chat: 600, cards: 5000, lessons: 20 }, blurb: "For serious learners and premed" },
  { tier: "pro", name: "Pro", month: 19.99, year: 159.99, limits: { chat: 1000, cards: 10000, lessons: 50 }, blurb: "For med school, MCAT and boards" },
];

/** Wording set by Ari (Nov 26). */
export const MEDICAL_DISCLAIMER =
  "This app is solely a study tool. It does not provide medical advice and must not be used as a substitute for professional medical advice, diagnosis, treatment, or clinical decisions. Its content is generated or assisted by AI and may contain errors. Always verify information against authoritative sources and consult a qualified healthcare professional for any medical question.";
export const MEDICAL_SHORT = "Study tool only, not medical advice. AI content may contain errors.";

/** Plain text of a card side for AI: text blocks as they are, pictures and sounds as a marker. */
export function sideText(side: Side): string {
  return side
    .map((b) => (b.kind === "text" ? b.text : b.kind === "image" ? `[picture${b.alt ? `: ${b.alt}` : ""}]` : "[sound]"))
    .join("\n")
    .trim();
}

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

  undoReview: () => invoke<string | null>("undo_review"),

  /** The file name of a picked file; phones give opaque URLs, so this can be null. */
  pickedName: (path: string) => invoke<string | null>("picked_name", { path }),
  importPrototypeDeck: (path: string) => invoke<ImportReport>("import_prototype_deck", { path }),

  stats: (deckId: string | null) => invoke<Stats>("stats", { deckId }),
  tuneFsrs: () => invoke<TuneReport>("tune_fsrs"),
  resetFsrs: () => invoke<void>("reset_fsrs"),
  listBackups: () => invoke<BackupInfo[]>("list_backups"),
  backupNow: () => invoke<BackupInfo>("backup_now"),
  restoreBackup: (path: string) => invoke<BackupInfo>("restore_backup", { path }),
  exportCollection: (path: string) => invoke<number>("export_collection", { path }),

  startSession: (deckId: string, mode: Mode, options: SessionOptions) =>
    invoke<SessionView>("start_session", { deckId, mode, options }),
  sessionNext: (id: string) => invoke<SessionView>("session_next", { id }),
  sessionAnswer: (id: string, answer: Answer) => invoke<AnswerView>("session_answer", { id, answer }),
  endSession: (id: string) => invoke<void>("end_session", { id }),

  readTextFile: (path: string) => invoke<string>("read_text_file", { path }),
  readFileBytes: async (path: string) => new Uint8Array(await invoke<ArrayBuffer>("read_file_bytes", { path })),
  sniffText: (text: string) => invoke<DelimitedOptions>("sniff_text", { text }),
  previewText: (text: string, options: DelimitedOptions) =>
    invoke<TextPreview>("preview_text", { text, options }),
  importText: (kind: "csv" | "quizlet", name: string, text: string, options: DelimitedOptions, map: ColumnMap) =>
    invoke<ImportJob>("import_text", { kind, name, text, options, map }),
  importAnki: (path: string) => invoke<AnkiReport>("import_anki", { path }),
  createImportJob: (kind: string, name: string) => invoke<ImportJob>("create_import_job", { kind, name }),
  saveJobSource: (jobId: string, bytes: Uint8Array, pageCount: number) =>
    invoke<void>("save_job_source", bytes, { headers: { "x-job-id": jobId, "x-page-count": String(pageCount) } }),
  jobFile: async (jobId: string, name: string) => new Uint8Array(await invoke<ArrayBuffer>("job_file", { jobId, name })),
  /** `images` are the boxes of pictures on the page, in the units of `items`. */
  addPdfPage: (
    jobId: string,
    number: number,
    items: TextItem[],
    images: TextItem[] = [],
    size: { width: number; height: number } | null = null,
  ) =>
    invoke<number>("add_pdf_page", {
      jobId,
      number,
      items,
      images,
      width: size?.width ?? null,
      height: size?.height ?? null,
    }),
  /** A photo (no page number) or a scanned PDF page, as raw image bytes. */
  /** `language` picks the text recognition model; null means Latin script. */
  addImagePage: (jobId: string, bytes: Uint8Array, page?: number, language: Language | null = null) => {
    const headers: Record<string, string> = { "x-job-id": jobId };
    if (page !== undefined) headers["x-page"] = String(page);
    if (language) headers["x-language"] = language;
    return invoke<PageResult>("add_image_page", bytes, { headers });
  },
  finishImportJob: (jobId: string) => invoke<ImportJob>("finish_import_job", { jobId }),
  /** Whether text recognition is installed for `language` (null: Latin script). */
  ocrAvailable: (language: Language | null = null) => invoke<boolean>("ocr_available", { language }),
  listImportJobs: () => invoke<JobSummary[]>("list_import_jobs"),
  getImportJob: (jobId: string) => invoke<ImportJob>("get_import_job", { jobId }),
  saveJobDrafts: (jobId: string, drafts: Draft[]) => invoke<void>("save_job_drafts", { jobId, drafts }),
  deleteImportJob: (jobId: string) => invoke<void>("delete_import_job", { jobId }),
  commitImport: (jobId: string, target: ImportTarget, noteTypeId: string, drafts: Draft[]) =>
    invoke<{ deck_id: string; notes: number }>("commit_import", { jobId, target, noteTypeId, drafts }),
  useJobImage: (jobId: string, name: string) => invoke<MediaInfo>("use_job_image", { jobId, name }),
  /** Add image bytes made in the page (e.g. a rendered PDF page) to the media store. */
  addMediaBytes: (bytes: Uint8Array, name: string) =>
    invoke<MediaInfo>("add_media", bytes, { headers: { "x-file-name": encodeURIComponent(name) } }),

  aiStatus: () => invoke<AiStatus>("ai_status"),
  aiSetConsent: (consented: boolean) => invoke<void>("ai_set_consent", { consented }),
  aiSetServer: (url: string) => invoke<void>("ai_set_server", { url }),
  aiSignInStart: (email: string) => invoke<void>("ai_sign_in_start", { email }),
  aiSignInVerify: (email: string, code: string) => invoke<void>("ai_sign_in_verify", { email, code }),
  aiSignOut: () => invoke<void>("ai_sign_out"),
  aiDeleteAccount: () => invoke<void>("ai_delete_account"),
  aiStartTrial: () => invoke<Me>("ai_start_trial"),
  aiCancel: () => invoke<Me>("ai_cancel"),
  aiResume: () => invoke<Me>("ai_resume"),
  aiCheckout: (tier: Tier, interval: BillingInterval) => invoke<void>("ai_checkout", { tier, interval }),
  aiManageBilling: () => invoke<void>("ai_manage_billing"),
  aiCards: (args: {
    text: string;
    subject: Subject;
    language: string | null;
    maxCards: number;
    focus: string | null;
    page: number | null;
    source: string | null;
    figures?: FigureRef[];
  }) => invoke<{ drafts: Draft[]; figures: (string | null)[]; usage: Limits }>("ai_cards", args),
  aiExplain: (card: CardHelp, answer: string | null) => invoke<AiText>("ai_explain", { req: { ...card, answer } }),
  aiTutor: (card: CardHelp, messages: ChatMessage[]) => invoke<AiText>("ai_tutor", { req: { ...card, messages } }),

  materialFromJob: (jobId: string, subject: Subject, language: Language | null) =>
    invoke<{ material: Material; pending: PendingFigure[] }>("material_from_job", { jobId, subject, language }),
  listMaterials: () => invoke<MaterialSummary[]>("list_materials"),
  getMaterial: (id: string) => invoke<{ material: Material; figures: Figure[] }>("get_material", { id }),
  updateMaterial: (id: string, name: string, subject: Subject, language: Language | null) =>
    invoke<Material>("update_material", { id, name, subject, language }),
  deleteMaterial: (id: string) => invoke<void>("delete_material", { id }),
  materialFile: async (id: string, name: string) => new Uint8Array(await invoke<ArrayBuffer>("material_file", { id, name })),
  /** Add a picture as image bytes (e.g. cut from a drawn PDF page). */
  addFigure: (materialId: string, bytes: Uint8Array, page: number | null, caption: string) => {
    const headers: Record<string, string> = { "x-material-id": materialId, "x-caption": encodeURIComponent(caption) };
    if (page !== null) headers["x-page"] = String(page);
    return invoke<Figure>("add_figure", bytes, { headers });
  },
  /** Cut a picture from a page that has an image (photos and scanned pages). */
  cutFigure: (materialId: string, page: number, crop: Crop, caption: string) =>
    invoke<Figure>("cut_figure", { materialId, page, crop, caption }),
  setFigureCaption: (id: string, caption: string) => invoke<void>("set_figure_caption", { id, caption }),
  deleteFigure: (id: string) => invoke<void>("delete_figure", { id }),
  tutorChat: (materialId: string, messages: ChatMessage[], pinned: number[]) =>
    invoke<TutorReply>("tutor_chat", { materialId, messages, pinned }),
  materialParts: (id: string) => invoke<number[][]>("material_parts", { id }),
  makeLessons: (materialId: string, pages: number[], lessons: number, focus: string | null) =>
    invoke<Unit>("make_lessons", { materialId, pages, lessons, focus }),
  listUnits: (materialId: string | null) => invoke<Unit[]>("list_units", { materialId }),
  getUnit: (id: string) => invoke<Unit>("get_unit", { id }),
  deleteUnit: (id: string) => invoke<void>("delete_unit", { id }),
  completeLesson: (unitId: string, lessonId: string, score: number | null, courseId: string | null) =>
    invoke<LessonDone>("complete_lesson", { unitId, lessonId, score, courseId }),
  listCourses: () => invoke<CoursesHome>("list_courses"),
  startStarter: (key: string) => invoke<Course>("start_starter", { key }),
  createCourse: (title: string, subject: Subject, language: Language | null) =>
    invoke<Course>("create_course", { title, subject, language }),
  getCourse: (id: string) => invoke<CourseView>("get_course", { id }),
  renameCourse: (id: string, title: string) => invoke<CourseView>("rename_course", { id, title }),
  deleteCourse: (id: string) => invoke<void>("delete_course", { id }),
  courseAddUnit: (courseId: string, unitId: string) => invoke<CourseView>("course_add_unit", { courseId, unitId }),
  courseRemoveUnit: (courseId: string, unitId: string) =>
    invoke<CourseView>("course_remove_unit", { courseId, unitId }),
  placeInCourse: (courseId: string, unitIds: string[]) =>
    invoke<CourseView>("place_in_course", { courseId, unitIds }),
  courseMoveUnit: (courseId: string, unitId: string, up: boolean) =>
    invoke<CourseView>("course_move_unit", { courseId, unitId, up }),
  courseUnitFromDeck: (courseId: string, deckId: string) =>
    invoke<CourseView>("course_unit_from_deck", { courseId, deckId }),
  courseUnitFromTopic: (courseId: string, topic: string, lessons: number) =>
    invoke<CourseView>("course_unit_from_topic", { courseId, topic, lessons }),
  acceptMedicalDisclaimer: () => invoke<void>("accept_medical_disclaimer"),
  repairStreak: () => invoke<CourseProgress>("repair_streak"),
  saveLessonCards: (unitId: string, lessonId: string | null, target: ImportTarget, noteTypeId: string) =>
    invoke<{ deck_id: string; notes: number }>("save_lesson_cards", { unitId, lessonId, target, noteTypeId }),
};

/** Split a tutor reply into text and the pictures it shows (`[[fig:f3]]` lines). Bold and
 * heading marks that models add out of habit are dropped, since replies show as plain text. */
export function replyParts(text: string): ({ kind: "text"; text: string } | { kind: "figure"; ref: string })[] {
  text = text.replace(/\*\*(.+?)\*\*/g, "$1").replace(/__(.+?)__/g, "$1").replace(/^#{1,6}\s+/gm, "");
  const out: ({ kind: "text"; text: string } | { kind: "figure"; ref: string })[] = [];
  const re = /\[\[fig:([A-Za-z0-9_-]{1,24})\]\]/g;
  let last = 0;
  for (const m of text.matchAll(re)) {
    const before = text.slice(last, m.index).trim();
    if (before) out.push({ kind: "text", text: before });
    out.push({ kind: "figure", ref: m[1]! });
    last = (m.index ?? 0) + m[0].length;
  }
  const rest = text.slice(last).trim();
  if (rest) out.push({ kind: "text", text: rest });
  return out;
}

export const jobImageUrl = (jobId: string, name: string) => convertFileSrc(`job/${jobId}/${name}`, "media");

export const DEFAULT_SESSION_OPTIONS: SessionOptions = {
  shuffle: true,
  reverse: false,
  test_questions: 20,
  test_multiple_choice: true,
  test_true_false: true,
  test_written: true,
  match_pairs: 6,
};

export const mediaUrl = (sha: string) => convertFileSrc(sha, "media");

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
