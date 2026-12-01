<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { isMobile } from "./platform";
  import { api, errorText, type DeckSummary } from "./api";

  let {
    onopen,
    onstudy,
    onimport,
  }: { onopen: (id: string) => void; onstudy: (id: string | null) => void; onimport: () => void } = $props();

  let decks: DeckSummary[] = $state([]);
  let loaded = $state(false);
  let name = $state("");
  let error = $state("");
  let notice = $state("");

  async function load() {
    try {
      decks = await api.listDecks();
    } catch (e) {
      error = errorText(e);
    }
    loaded = true;
  }
  load();

  async function create(e: Event) {
    e.preventDefault();
    error = "";
    try {
      const d = await api.createDeck(name);
      name = "";
      onopen(d.id);
    } catch (err) {
      error = errorText(err);
    }
  }

  async function importPrototype() {
    error = "";
    notice = "";
    const path = await open({ multiple: false, filters: [{ name: "Prototype deck", extensions: ["json"] }] });
    if (typeof path !== "string") return;
    try {
      const r = await api.importPrototypeDeck(path);
      notice = `Imported ${r.notes} notes into "${r.deck_name}".`;
      if (r.missing_images.length) notice += ` Missing images: ${r.missing_images.join(", ")}.`;
      await load();
    } catch (err) {
      error = errorText(err);
    }
  }

  let dueTotal = $derived(decks.reduce((n, d) => n + d.new_today + d.learning + d.review, 0));
</script>

<section aria-labelledby="decks-title">
  <div class="row head">
    <h1 id="decks-title">Decks</h1>
    <span class="spacer"></span>
    {#if !isMobile}<button onclick={importPrototype}>Import prototype deck…</button>{/if}
    <button onclick={onimport}>Import…</button>
    <button class="primary" onclick={() => onstudy(null)} disabled={dueTotal === 0}>Study all ({dueTotal})</button>
  </div>

  <form class="row create" onsubmit={create}>
    <label class="sr-only" for="new-deck">New deck name</label>
    <input id="new-deck" type="text" placeholder="New deck name, e.g. Spanish A1 or Gen Chem" bind:value={name} />
    <button type="submit" disabled={!name.trim()}>Create deck</button>
  </form>

  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}

  {#if loaded && decks.length === 0}
    <div class="card empty">
      <h2>No decks yet</h2>
      <p class="muted">
        Create a deck above, then add cards with text, images or audio on either side. Or bring cards in from a PDF,
        photos, Anki, Quizlet or a spreadsheet with <button class="link inline" onclick={onimport}>Import</button>.
      </p>
    </div>
  {:else}
    <table class="card">
      <thead>
        <tr>
          <th scope="col">Deck</th>
          <th scope="col" class="num">New</th>
          <th scope="col" class="num">Learning</th>
          <th scope="col" class="num">Review</th>
          <th scope="col"><span class="sr-only">Actions</span></th>
        </tr>
      </thead>
      <tbody>
        {#each decks as d (d.deck.id)}
          <tr>
            <td>
              <button class="link name" onclick={() => onopen(d.deck.id)}>{d.deck.name}</button>
              <span class="muted small">{d.total_cards} cards</span>
            </td>
            <td class="num new">{d.new_today}</td>
            <td class="num learn">{d.learning}</td>
            <td class="num rev">{d.review}</td>
            <td class="num">
              <button
                onclick={() => onstudy(d.deck.id)}
                disabled={d.new_today + d.learning + d.review === 0}
                aria-label="Study {d.deck.name}">Study</button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

<style>
  section { display: flex; flex-direction: column; gap: 1rem; }
  .head h1 { margin: 0; }
  .create input { flex: 1; min-width: 12rem; }
  table { width: 100%; border-collapse: collapse; padding: 0.25rem 0.5rem; }
  th { text-align: left; font-weight: 600; color: var(--muted); font-size: 0.9rem; padding: 0.5rem; }
  td { padding: 0.5rem; border-top: 1px solid var(--border); }
  .num { text-align: right; width: 1%; white-space: nowrap; }
  .name { font-weight: 600; font-size: 1.05rem; padding-left: 0; }
  .small { font-size: 0.85rem; margin-left: 0.4rem; }
  .new { color: var(--easy); }
  .learn { color: var(--again); }
  .rev { color: var(--good); }
  .empty { text-align: center; padding: 2rem; }
  .inline { padding: 0; font-size: inherit; }

  /* Phones: each deck becomes a two-line row, name on top and counts with Study below. */
  @media (max-width: 40rem) {
    thead { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0, 0, 0, 0); }
    table { padding: 0; }
    tbody tr {
      display: grid;
      grid-template-columns: auto auto auto 1fr;
      align-items: center;
      column-gap: 1rem;
      padding: 0.6rem 0.9rem;
    }
    tbody tr + tr { border-top: 1px solid var(--border); }
    td { border-top: none; padding: 0.1rem 0; }
    td:first-child { grid-column: 1 / -1; }
    td.num { width: auto; text-align: left; }
    td.num:last-child { justify-self: end; }
    .new::before { content: "New "; }
    .learn::before { content: "Learning "; }
    .rev::before { content: "Review "; }
    .num::before { color: var(--muted); font-size: 0.85rem; }
  }
</style>
