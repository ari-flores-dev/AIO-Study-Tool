<script lang="ts">
  import { api, errorText, LANGUAGES, type DeckSummary, type Language, type Mode, type Note, type NoteType } from "./api";
  import { sidePreview } from "./format";
  import NoteEditor from "./NoteEditor.svelte";

  let {
    deckId,
    onback,
    onstudy,
    onmode,
    onstats,
  }: {
    deckId: string;
    onback: () => void;
    onstudy: (id: string) => void;
    onmode: (mode: Mode, deckName: string) => void;
    onstats: (deckName: string) => void;
  } = $props();

  const modes: { mode: Mode; label: string }[] = [
    { mode: "flashcards", label: "Flashcards" },
    { mode: "learn", label: "Learn" },
    { mode: "write", label: "Write" },
    { mode: "match", label: "Match" },
    { mode: "test", label: "Test" },
  ];

  let summary = $state<DeckSummary | null>(null);
  let notes: Note[] = $state([]);
  let noteTypes: NoteType[] = $state([]);
  let filter = $state("");
  let editing = $state<Note | "new" | null>(null);
  let showSettings = $state(false);
  let confirmDelete = $state<string | null>(null);
  let error = $state("");

  // Settings form
  let name = $state("");
  let description = $state("");
  let retention = $state(90);
  let newPerDay = $state(20);
  let language = $state<Language | null>(null);
  let strict = $state(false);

  async function load() {
    try {
      const [decks, n, t] = await Promise.all([api.listDecks(), api.listNotes(deckId), api.noteTypes()]);
      summary = decks.find((d) => d.deck.id === deckId) ?? null;
      notes = n;
      noteTypes = t;
      if (summary) {
        name = summary.deck.name;
        description = summary.deck.description;
        retention = Math.round(summary.deck.settings.desired_retention * 100);
        newPerDay = summary.deck.settings.new_per_day;
        language = summary.deck.settings.language;
        strict = summary.deck.settings.strict_answers;
      }
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  let shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return notes;
    return notes.filter((n) =>
      [...Object.values(n.fields).map(sidePreview), ...n.tags].some((s) => s.toLowerCase().includes(q)),
    );
  });

  async function saveSettings(e: Event) {
    e.preventDefault();
    error = "";
    try {
      await api.updateDeck(deckId, name, description, {
        desired_retention: retention / 100,
        new_per_day: newPerDay,
        language,
        strict_answers: strict,
      });
      showSettings = false;
      await load();
    } catch (err) {
      error = errorText(err);
    }
  }

  async function removeNote(id: string) {
    try {
      await api.deleteNote(id);
      confirmDelete = null;
      await load();
    } catch (e) {
      error = errorText(e);
    }
  }

  async function removeDeck() {
    try {
      await api.deleteDeck(deckId);
      onback();
    } catch (e) {
      error = errorText(e);
    }
  }

  function front(n: Note) {
    const t = noteTypes.find((t) => t.id === n.note_type_id);
    return sidePreview(n.fields[t?.fields[0] ?? "Front"]);
  }
  function back(n: Note) {
    const t = noteTypes.find((t) => t.id === n.note_type_id);
    return sidePreview(n.fields[t?.fields[1] ?? "Back"]);
  }
</script>

<section aria-labelledby="deck-title">
  <div class="row">
    <button class="link" onclick={onback}>← Decks</button>
  </div>
  <div class="row head">
    <h1 id="deck-title">{summary?.deck.name ?? "Deck"}</h1>
    <span class="spacer"></span>
    <button onclick={() => (showSettings = !showSettings)} aria-expanded={showSettings}>Deck settings</button>
    <button onclick={() => (editing = "new")}>Add note</button>
    <button
      class="primary"
      onclick={() => onstudy(deckId)}
      disabled={!summary || summary.new_today + summary.learning + summary.review === 0}>
      Study{summary ? ` (${summary.new_today + summary.learning + summary.review})` : ""}
    </button>
  </div>
  {#if summary}
    <p class="muted">
      {summary.total_cards} cards · {summary.new_today} new today · {summary.learning} learning · {summary.review} to review
    </p>
  {/if}
  {#if summary && summary.total_cards > 0}
    <div class="row modes" role="group" aria-label="Study modes (practice; doesn't change review dates)">
      {#each modes as m (m.mode)}
        <button onclick={() => onmode(m.mode, summary!.deck.name)}>{m.label}</button>
      {/each}
      <span class="spacer"></span>
      <button class="link" onclick={() => onstats(summary!.deck.name)}>Stats</button>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if showSettings}
    <form class="card settings" onsubmit={saveSettings}>
      <label>Name <input type="text" bind:value={name} /></label>
      <label>Description <textarea rows="2" bind:value={description}></textarea></label>
      <div class="grid">
        <label>
          Target recall: {retention}%
          <input type="range" min="70" max="99" bind:value={retention} />
          <span class="muted small">Higher means more reviews and fewer forgotten cards. 90% suits most people.</span>
        </label>
        <label>New cards per day <input type="number" min="0" max="9999" bind:value={newPerDay} /></label>
        <label>
          Answer language
          <select bind:value={language}>
            <option value={null}>Not set</option>
            {#each LANGUAGES as l (l.code)}<option value={l.code}>{l.name}</option>{/each}
          </select>
          <span class="muted small">Used when checking typed answers, e.g. accents, tones or kana.</span>
        </label>
      </div>
      <label class="check">
        <span><input type="checkbox" bind:checked={strict} /> Strict typed answers</span>
        <span class="muted small">Accents, tones and small typos must be exact.</span>
      </label>
      <div class="row">
        {#if confirmDelete === "deck"}
          <span>Delete this deck and all its cards?</span>
          <button type="button" class="danger" onclick={removeDeck}>Yes, delete</button>
          <button type="button" onclick={() => (confirmDelete = null)}>Keep it</button>
        {:else}
          <button type="button" class="danger" onclick={() => (confirmDelete = "deck")}>Delete deck…</button>
        {/if}
        <span class="spacer"></span>
        <button type="submit" class="primary">Save settings</button>
      </div>
    </form>
  {/if}

  {#if editing}
    {#key editing}
      <NoteEditor
        {deckId}
        {noteTypes}
        note={editing === "new" ? null : editing}
        onsaved={async () => {
          if (editing !== "new") editing = null;
          await load();
        }}
        oncancel={() => (editing = null)} />
    {/key}
  {/if}

  <div class="row">
    <label class="sr-only" for="note-filter">Filter notes</label>
    <input id="note-filter" type="search" placeholder="Filter notes" bind:value={filter} />
  </div>

  {#if notes.length === 0}
    <p class="muted">No notes yet. Use “Add note” to make your first card.</p>
  {:else}
    <ul class="notes" aria-label="Notes">
      {#each shown as n (n.id)}
        <li class="card note">
          <div class="text">
            <div class="front">{front(n) || "—"}</div>
            <div class="muted back">{back(n)}</div>
            {#if n.tags.length}<div class="tags muted">{n.tags.map((t) => `#${t}`).join(" ")}</div>{/if}
          </div>
          <div class="row actions">
            {#if confirmDelete === n.id}
              <button class="danger" onclick={() => removeNote(n.id)}>Delete</button>
              <button onclick={() => (confirmDelete = null)}>Cancel</button>
            {:else}
              <button class="link" onclick={() => (editing = n)}>Edit</button>
              <button class="link danger" onclick={() => (confirmDelete = n.id)} aria-label="Delete note">Delete</button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  section { display: flex; flex-direction: column; gap: 0.75rem; }
  .head h1 { margin: 0; overflow-wrap: anywhere; }
  .settings { display: flex; flex-direction: column; gap: 0.75rem; }
  .settings label { display: flex; flex-direction: column; gap: 0.25rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr)); gap: 0.75rem; }
  .small { font-size: 0.85rem; }
  .modes { gap: 0.4rem; }
  .notes { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .note { display: flex; gap: 0.5rem; align-items: center; padding: 0.6rem 0.8rem; }
  .text { flex: 1; min-width: 0; }
  .front { font-weight: 600; overflow-wrap: anywhere; }
  .back, .tags { font-size: 0.9rem; overflow-wrap: anywhere; }
  .actions { flex-wrap: nowrap; }
</style>
