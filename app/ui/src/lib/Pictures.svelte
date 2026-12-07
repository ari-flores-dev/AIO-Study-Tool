<script lang="ts">
  import { api, errorText, mediaUrl, type Figure, type ImportTarget, type Material, type Side } from "./api";
  import PageCropper from "./PageCropper.svelte";
  import SaveToDeck from "./SaveToDeck.svelte";

  // The pictures of a material: found automatically on import or cut out by hand. Each one
  // can go on a flashcard, and the tutor and lessons show them by their number (f1, f2…).
  let {
    material,
    figures = $bindable(),
  }: { material: Material; figures: Figure[] } = $props();

  let error = $state("");
  let notice = $state("");
  let cutting = $state(false);
  let carding = $state<Figure | null>(null);
  let cardPrompt = $state("");
  let cardBack = $state("");

  const label = (f: Figure) =>
    f.page !== null ? (material.data.pages.find((p) => p.number === f.page)?.label ?? `Page ${f.page}`) : "Added";

  async function caption(f: Figure, text: string) {
    try {
      await api.setFigureCaption(f.id, text);
      f.caption = text.trim();
    } catch (e) {
      error = errorText(e);
    }
  }
  async function remove(f: Figure) {
    try {
      await api.deleteFigure(f.id);
      figures = figures.filter((x) => x.id !== f.id);
    } catch (e) {
      error = errorText(e);
    }
  }
  function startCard(f: Figure) {
    carding = f;
    cardPrompt = "What is shown here?";
    cardBack = f.caption;
    notice = "";
  }
  async function saveCard(target: ImportTarget, noteTypeId: string) {
    const f = carding!;
    const front: Side = [{ kind: "image", media: f.media, alt: f.caption || undefined }];
    if (cardPrompt.trim()) front.push({ kind: "text", text: cardPrompt.trim() });
    const back: Side = cardBack.trim() ? [{ kind: "text", text: cardBack.trim() }] : [];
    const deckId = target.kind === "new" ? (await api.createDeck(target.value)).id : target.value;
    await api.addNote(deckId, noteTypeId, { Front: front, Back: back }, ["from-material"]);
    carding = null;
    notice = "Card added.";
  }
</script>

<section class="pictures" aria-label="Pictures">
  <div class="row">
    <p class="muted grow">
      Pictures from your material go on cards, lesson slides and tutor answers. The tutor sees only the captions, never
      the pictures, so a clear caption helps it use them.
    </p>
    <button onclick={() => (cutting = !cutting)} aria-expanded={cutting}>{cutting ? "Done cutting" : "Cut a picture from a page"}</button>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if notice}<p class="muted" aria-live="polite">{notice}</p>{/if}

  {#if cutting}
    <div class="card">
      <PageCropper {material} onadded={(f) => ((figures = [...figures, f]), (notice = `Picture f${f.number} saved.`))} />
    </div>
  {/if}

  {#if figures.length === 0}
    <p class="muted">No pictures yet. Cut one from a page, and it can go on cards and in lessons.</p>
  {:else}
    <ul class="grid">
      {#each figures as f (f.id)}
        <li class="card fig">
          <img src={mediaUrl(f.media)} alt={f.caption} loading="lazy" />
          <div class="row small">
            <strong>f{f.number}</strong>
            <span class="muted">{label(f)}</span>
            <span class="spacer"></span>
            <button class="link" onclick={() => startCard(f)}>Make a card</button>
            <button class="link danger" onclick={() => remove(f)} aria-label="Delete picture f{f.number}">Delete</button>
          </div>
          <label>
            <span class="sr-only">Caption of picture f{f.number}</span>
            <input
              type="text"
              value={f.caption}
              maxlength="300"
              placeholder="Add a caption"
              onchange={(e) => caption(f, e.currentTarget.value)} />
          </label>
          {#if carding?.id === f.id}
            <div class="make">
              <label>Question under the picture <input type="text" bind:value={cardPrompt} maxlength="500" /></label>
              <label>Answer <textarea bind:value={cardBack} rows="2" maxlength="2000"></textarea></label>
              <SaveToDeck
                label="Save the card to"
                suggestedName={material.name.replace(/\.[a-z0-9]+$/i, "")}
                onsave={saveCard}
                oncancel={() => (carding = null)} />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .pictures { display: flex; flex-direction: column; gap: 0.75rem; }
  .grow { flex: 1; min-width: 14rem; margin: 0; }
  .grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr)); gap: 0.75rem; }
  .fig { display: flex; flex-direction: column; gap: 0.4rem; padding: 0.6rem; }
  .fig img { width: 100%; max-height: 12rem; object-fit: contain; background: var(--surface-2); border-radius: 6px; }
  .small { font-size: 0.85rem; gap: 0.25rem; }
  .make { display: flex; flex-direction: column; gap: 0.4rem; }
  .make label { display: flex; flex-direction: column; gap: 0.15rem; font-size: 0.9rem; }
</style>
