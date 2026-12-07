<script lang="ts">
  import {
    api,
    errorText,
    jobImageUrl,
    SUBJECTS,
    type Crop,
    type DeckSummary,
    type Draft,
    type FigureRef,
    type ImportJob,
    type ImportPage,
    type NoteType,
    type Side,
    type Subject,
  } from "./api";
  import { textLang } from "./format";
  import type { PdfDocument } from "./pdf";
  // pdf.js is large, so it loads only when a PDF page is shown.
  const pdfLib = () => import("./pdf");
  import SideView from "./SideView.svelte";

  // The review screen for an import: every proposed card is a draft to fix, untick or
  // delete, next to the page it came from. Pictures can be cropped from the page onto a card.
  let {
    jobId,
    ondone,
    onstudy,
    onback,
  }: { jobId: string; ondone: (deckId: string) => void; onstudy: (materialId: string) => void; onback: () => void } =
    $props();

  let job = $state<ImportJob | null>(null);
  let drafts: Draft[] = $state([]);
  let decks: DeckSummary[] = $state([]);
  let noteTypes: NoteType[] = $state([]);
  let error = $state("");
  let saving = $state(false);
  let saved = $state(true);

  let targetKind = $state<"existing" | "new">("new");
  let targetDeck = $state("");
  let newDeckName = $state("");
  let noteTypeId = $state("basic");

  let selected = $state<string | null>(null);
  // For fonts and text direction in the draft boxes.
  let language = $derived(
    targetKind === "existing" ? (decks.find((d) => d.deck.id === targetDeck)?.deck.settings.language ?? null) : null,
  );
  let pageNumber = $state<number | null>(null);
  let limit = $state(100);

  async function load() {
    try {
      const [j, d, t] = await Promise.all([api.getImportJob(jobId), api.listDecks(), api.noteTypes()]);
      job = j;
      drafts = j.data.drafts;
      decks = d;
      noteTypes = t.filter((n) => n.kind === "standard" && n.fields.length >= 2);
      newDeckName = j.name.replace(/\.[a-z0-9]+$/i, "");
      if (d.length) targetDeck = d[0]!.deck.id;
      pageNumber = j.data.pages[0]?.number ?? null;
      selected = drafts[0]?.id ?? null;
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  // ---- saving drafts as they're edited ----
  let first = true;
  $effect(() => {
    const snapshot = $state.snapshot(drafts);
    if (first) {
      first = false;
      return;
    }
    saved = false;
    const handle = setTimeout(async () => {
      try {
        await api.saveJobDrafts(jobId, snapshot);
        saved = true;
      } catch (e) {
        error = errorText(e);
      }
    }, 600);
    return () => clearTimeout(handle);
  });

  // ---- side text helpers: text blocks are edited as one text, pictures stay ----
  const textOf = (side: Side) =>
    side
      .filter((b) => b.kind === "text")
      .map((b) => (b.kind === "text" ? b.text : ""))
      .join("\n");
  function withText(side: Side, text: string): Side {
    const rest = side.filter((b) => b.kind !== "text");
    return text.trim() ? [{ kind: "text", text }, ...rest] : rest;
  }
  const pictures = (side: Side) => side.filter((b) => b.kind === "image");

  function newId() {
    return Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, "0")).join("");
  }
  function addCard(front: Side = [], back: Side = []) {
    const d: Draft = {
      id: newId(),
      front,
      back,
      tags: [],
      source: job ? `${job.kind}:${job.name}${pageNumber ? `#page=${pageNumber}` : ""}` : null,
      page: pageNumber,
      include: true,
    };
    const at = drafts.findIndex((x) => x.id === selected);
    drafts.splice(at < 0 ? drafts.length : at + 1, 0, d);
    selected = d.id;
    return d;
  }
  function remove(id: string) {
    const i = drafts.findIndex((d) => d.id === id);
    if (i < 0) return;
    drafts.splice(i, 1);
    if (selected === id) selected = drafts[Math.min(i, drafts.length - 1)]?.id ?? null;
  }
  function swap(d: Draft) {
    [d.front, d.back] = [d.back, d.front];
  }
  function removePicture(d: Draft, side: "front" | "back", index: number) {
    let seen = -1;
    d[side] = d[side].filter((b) => (b.kind === "image" ? ++seen !== index : true));
  }
  function setAll(include: boolean) {
    for (const d of drafts) d.include = include;
  }
  function select(d: Draft) {
    selected = d.id;
    if (d.page !== null && job?.data.pages.some((p) => p.number === d.page)) pageNumber = d.page;
  }

  // ---- AI cards: page text goes to the AI service, cards come back as drafts ----
  let aiSubject = $state<Subject>("general");
  let aiFocus = $state("");
  let aiBusy = $state(false);
  let aiStop = false;
  let aiNote = $state("");
  const subjects = SUBJECTS;

  async function aiPages(pages: ImportPage[]) {
    if (!job || aiBusy) return;
    const withText = pages.filter((p) => p.text.trim().length > 20);
    if (!withText.length) {
      aiNote = "There's no text on this page to make cards from.";
      return;
    }
    aiBusy = true;
    aiStop = false;
    error = "";
    let made = 0;
    try {
      for (const [i, p] of withText.entries()) {
        if (aiStop) break;
        aiNote = withText.length > 1 ? `Making cards from page ${p.number} (${i + 1} of ${withText.length})…` : "Making cards…";
        // Pictures found on the page are described by caption, so a card can be about one.
        const found = p.figures ?? [];
        const figures: FigureRef[] = found.map((f, k) => ({ id: `f${k + 1}`, caption: f.caption, label: `Page ${p.number}` }));
        const r = await api.aiCards({
          text: p.text,
          subject: aiSubject,
          language,
          maxCards: 10,
          focus: aiFocus.trim() || null,
          page: p.number,
          source: `${job.kind}:${job.name}#page=${p.number}`,
          figures,
        });
        for (const [k, d] of r.drafts.entries()) {
          const ref = r.figures[k];
          const f = ref ? found[Number(ref.slice(1)) - 1] : undefined;
          if (f) {
            try {
              d.front = [{ kind: "image", media: await pageMedia(p), alt: f.caption || undefined, crop: { ...f.crop } }, ...d.front];
            } catch {
              // The card still works as text.
            }
          }
        }
        drafts.push(...r.drafts);
        made += r.drafts.length;
      }
      aiNote = `${made} AI card${made === 1 ? "" : "s"} added, tagged "ai-generated". Check them before saving.`;
    } catch (e) {
      aiNote = made ? `${made} AI cards added before stopping.` : "";
      error = errorText(e);
    } finally {
      aiBusy = false;
    }
  }

  let included = $derived(drafts.filter((d) => d.include && (textOf(d.front).trim() !== "" || pictures(d.front).length > 0)));
  let skippedEmpty = $derived(drafts.filter((d) => d.include).length - included.length);

  // ---- page viewer ----
  let page: ImportPage | null = $derived(job?.data.pages.find((p) => p.number === pageNumber) ?? null);
  let pdf: PdfDocument | null = null;
  let rendered: Record<number, string> = $state({});
  let mediaOf: Record<number, string> = {};
  let pageSrc = $derived(
    page ? (page.image ? jobImageUrl(jobId, page.image) : (rendered[page.number] ?? null)) : null,
  );

  async function pdfDoc() {
    if (!pdf && job?.data.source_file)
      pdf = await (await pdfLib()).openPdf(await api.jobFile(jobId, job.data.source_file));
    return pdf;
  }
  async function renderPdfPage(n: number): Promise<HTMLCanvasElement | null> {
    const doc = await pdfDoc();
    if (!doc) return null;
    const p = await doc.getPage(n);
    const canvas = await (await pdfLib()).renderPage(p, 1600);
    p.cleanup();
    return canvas;
  }
  $effect(() => {
    const p = page;
    if (!p || p.image || rendered[p.number]) return;
    renderPdfPage(p.number)
      .then(async (c) => {
        if (!c) return;
        const blob = await new Promise<Blob | null>((r) => c.toBlob(r, "image/jpeg", 0.88));
        if (blob) rendered[p.number] = URL.createObjectURL(blob);
      })
      .catch((e) => (error = errorText(e)));
  });
  $effect(() => () => {
    for (const url of Object.values(rendered)) URL.revokeObjectURL(url);
    pdf?.loadingTask.destroy();
  });

  /** The page image in the media store (added once per page). */
  async function pageMedia(p: ImportPage): Promise<string> {
    const known = mediaOf[p.number];
    if (known) return known;
    let sha: string;
    if (p.image) {
      sha = (await api.useJobImage(jobId, p.image)).sha256;
    } else {
      const canvas = await renderPdfPage(p.number);
      if (!canvas) throw new Error("The PDF for this import is missing.");
      const jpeg = await (await pdfLib()).canvasJpeg(canvas);
      sha = (await api.addMediaBytes(jpeg, `page-${p.number}.jpg`)).sha256;
    }
    mediaOf[p.number] = sha;
    return sha;
  }

  // Drag to choose part of the page; fractions of the image size.
  let crop = $state<Crop | null>(null);
  let dragFrom: { x: number; y: number } | null = null;
  let frame: HTMLDivElement | undefined = $state();
  function point(e: PointerEvent) {
    const r = frame!.getBoundingClientRect();
    return {
      x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)),
      y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)),
    };
  }
  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      // Not every input device can be captured; dragging still works inside the page.
    }
    dragFrom = point(e);
    crop = null;
  }
  function move(e: PointerEvent) {
    if (!dragFrom) return;
    const p = point(e);
    crop = {
      x: Math.min(dragFrom.x, p.x),
      y: Math.min(dragFrom.y, p.y),
      w: Math.abs(p.x - dragFrom.x),
      h: Math.abs(p.y - dragFrom.y),
    };
  }
  function up() {
    dragFrom = null;
    if (crop && (crop.w < 0.02 || crop.h < 0.02)) crop = null;
  }
  $effect(() => {
    void pageNumber;
    crop = null;
  });

  let adding = $state(false);
  async function addPicture(where: "front" | "back" | "new") {
    if (!page) return;
    adding = true;
    error = "";
    try {
      const sha = await pageMedia(page);
      const block = crop
        ? { kind: "image" as const, media: sha, alt: `Part of page ${page.number}`, crop: { ...crop } }
        : { kind: "image" as const, media: sha, alt: `Page ${page.number}` };
      const target = where === "new" ? null : drafts.find((d) => d.id === selected);
      if (target && where !== "new") target[where].push(block);
      else addCard([block]);
      crop = null;
    } catch (e) {
      error = errorText(e);
    } finally {
      adding = false;
    }
  }

  // ---- keeping the import as study material for the AI tutor ----
  let studying = $state(false);
  let studyNote = $state("");
  async function study() {
    if (!job || studying) return;
    studying = true;
    error = "";
    try {
      studyNote = "Saving the pages…";
      const r = await api.materialFromJob(jobId, aiSubject, language);
      // Pictures found on PDF pages are drawn here and cut out.
      for (const [i, f] of r.pending.entries()) {
        studyNote = `Cutting out pictures (${i + 1} of ${r.pending.length})…`;
        try {
          const canvas = await renderPdfPage(f.page);
          if (!canvas) break;
          const bytes = await (await pdfLib()).cropCanvas(canvas, f.crop);
          await api.addFigure(r.material.id, bytes, f.page, f.caption);
        } catch {
          // A picture that can't be cut can still be cut by hand later.
        }
      }
      onstudy(r.material.id);
    } catch (e) {
      error = errorText(e);
      studyNote = "";
    } finally {
      studying = false;
    }
  }

  // ---- saving to a deck ----
  async function commit() {
    error = "";
    saving = true;
    try {
      const target =
        targetKind === "new"
          ? ({ kind: "new", value: newDeckName.trim() || "Imported cards" } as const)
          : ({ kind: "existing", value: targetDeck } as const);
      const r = await api.commitImport(jobId, target, noteTypeId, $state.snapshot(included));
      ondone(r.deck_id);
    } catch (e) {
      error = errorText(e);
    } finally {
      saving = false;
    }
  }

  async function discard() {
    try {
      await api.deleteImportJob(jobId);
      onback();
    } catch (e) {
      error = errorText(e);
    }
  }
  let confirmDiscard = $state(false);
</script>

<section class="review" aria-labelledby="review-title">
  <div class="row">
    <button class="link" onclick={onback}>← Import</button>
    <span class="spacer"></span>
    <span class="muted small" aria-live="polite">{saved ? "Drafts saved" : "Saving…"}</span>
  </div>
  <h1 id="review-title">Review: {job?.name ?? ""}</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if job}
    <div class="layout" class:single={job.data.pages.length === 0}>
      <div class="drafts">
        <div class="row">
          <strong>{included.length} of {drafts.length} cards will be added</strong>
          <span class="spacer"></span>
          <button class="link" onclick={() => setAll(true)}>Tick all</button>
          <button class="link" onclick={() => setAll(false)}>Untick all</button>
          <button onclick={() => addCard()}>Add card</button>
        </div>
        {#if job.data.pages.some((p) => p.text.trim())}
          <div class="study card">
            <div class="row">
              <div class="grow">
                <strong>Study with the AI tutor</strong>
                <p class="muted small">
                  Keep these pages, with the pictures found on them, to ask the tutor questions and get lessons with
                  slides, flashcards and quizzes. Your cards here aren't affected.
                </p>
              </div>
              <button class="primary" onclick={study} disabled={studying}>{studying ? "Saving…" : "Study with the AI tutor"}</button>
            </div>
            {#if studyNote}<p class="muted small" aria-live="polite">{studyNote}</p>{/if}
          </div>
          <details class="ai-gen">
            <summary>Make cards with AI</summary>
            <div class="row">
              <label>Subject
                <select bind:value={aiSubject}>
                  {#each subjects as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                </select>
              </label>
              <label class="grow">Focus (optional)
                <input bind:value={aiFocus} maxlength="300" placeholder="e.g. exam on chapter 3" />
              </label>
            </div>
            <div class="row">
              <button onclick={() => page && aiPages([page])} disabled={aiBusy || !page}>This page</button>
              <button onclick={() => job && aiPages(job.data.pages)} disabled={aiBusy}>All pages</button>
              {#if aiBusy}<button class="link" onclick={() => (aiStop = true)}>Stop</button>{/if}
            </div>
            {#if aiNote}<p class="muted small" aria-live="polite">{aiNote}</p>{/if}
            <p class="muted small">
              Sends the page text (not the file) to the AI service, which keeps nothing. Uses your plan's AI cards. AI can
              make mistakes, so check each card against the page. Don't send patient information.
            </p>
          </details>
        {/if}
        {#if drafts.length === 0}
          <p class="muted">
            No cards were found automatically.{job.data.pages.length ? " Add cards yourself, or crop pictures from the pages." : ""}
          </p>
        {/if}
        <ol class="list">
          {#each drafts.slice(0, limit) as d, i (d.id)}
            <li class="card draft" class:off={!d.include} class:current={selected === d.id}>
              <div class="row top">
                <label class="check">
                  <input type="checkbox" bind:checked={d.include} />
                  <span>Card {i + 1}</span>
                </label>
                {#if d.page !== null}
                  <button class="link small" onclick={() => select(d)}>page {d.page}</button>
                {/if}
                <span class="spacer"></span>
                <button class="link small" onclick={() => swap(d)} aria-label="Swap front and back of card {i + 1}">Swap</button>
                <button class="link small danger" onclick={() => remove(d.id)} aria-label="Delete card {i + 1}">Delete</button>
              </div>
              <div class="sides">
                {#each ["front", "back"] as const as side (side)}
                  <div class="side">
                    <label>
                      <span class="muted small">{side === "front" ? "Front" : "Back"}</span>
                      <textarea
                        rows="2"
                        dir="auto"
                        lang={textLang(textOf(d[side]), language)}
                        value={textOf(d[side])}
                        onfocus={() => select(d)}
                        oninput={(e) => (d[side] = withText(d[side], e.currentTarget.value))}></textarea>
                    </label>
                    {#each pictures(d[side]) as pic, k (k)}
                      <div class="pic">
                        <SideView side={[pic]} label="Picture {k + 1} on the {side}" compact />
                        <button class="link small danger" onclick={() => removePicture(d, side, k)}>Remove picture</button>
                      </div>
                    {/each}
                  </div>
                {/each}
              </div>
            </li>
          {/each}
        </ol>
        {#if drafts.length > limit}
          <button onclick={() => (limit += 100)}>Show more ({drafts.length - limit} left)</button>
        {/if}
      </div>

      {#if job.data.pages.length}
        <aside class="viewer card" aria-label="Source pages">
          <div class="row">
            <button
              onclick={() => {
                const i = job!.data.pages.findIndex((p) => p.number === pageNumber);
                if (i > 0) pageNumber = job!.data.pages[i - 1]!.number;
              }}
              disabled={job.data.pages[0]?.number === pageNumber}
              aria-label="Previous page">‹</button>
            <label class="pagepick">
              <span class="sr-only">Page</span>
              <select bind:value={pageNumber}>
                {#each job.data.pages as p (p.number)}
                  <option value={p.number}>{job.kind === "photos" ? `Photo ${p.number}` : `Page ${p.number}`}{p.ocr ? " (scanned)" : ""}</option>
                {/each}
              </select>
            </label>
            <button
              onclick={() => {
                const i = job!.data.pages.findIndex((p) => p.number === pageNumber);
                if (i >= 0 && i < job!.data.pages.length - 1) pageNumber = job!.data.pages[i + 1]!.number;
              }}
              disabled={job.data.pages[job.data.pages.length - 1]?.number === pageNumber}
              aria-label="Next page">›</button>
          </div>
          {#if pageSrc}
            <p class="muted small">Drag over the page to pick part of it, or use the whole page.</p>
            <div
              class="frame"
              bind:this={frame}
              role="presentation"
              onpointerdown={down}
              onpointermove={move}
              onpointerup={up}
              onpointercancel={up}>
              <img src={pageSrc} alt="Page {page?.number}" draggable="false" />
              {#if crop}
                <div
                  class="box"
                  style:left="{crop.x * 100}%"
                  style:top="{crop.y * 100}%"
                  style:width="{crop.w * 100}%"
                  style:height="{crop.h * 100}%"></div>
              {/if}
            </div>
            {#if page?.figures?.length}
              <div class="row found">
                <span class="small">Pictures found:</span>
                {#each page.figures as f, k (k)}
                  <button class="link small" onclick={() => (crop = { ...f.crop })} title={f.caption}>
                    {f.caption ? f.caption.slice(0, 40) : `Picture ${k + 1}`}
                  </button>
                {/each}
              </div>
            {/if}
            <div class="row actions">
              <span class="small">{crop ? "Selection:" : "Whole page:"}</span>
              <button onclick={() => addPicture("front")} disabled={adding || !selected}>Add to front</button>
              <button onclick={() => addPicture("back")} disabled={adding || !selected}>Add to back</button>
              <button onclick={() => addPicture("new")} disabled={adding}>New card</button>
              {#if crop}<button class="link" onclick={() => (crop = null)}>Clear</button>{/if}
            </div>
          {:else}
            <p class="muted">Loading the page…</p>
          {/if}
          {#if page?.text}
            <details>
              <summary>Text found on this page</summary>
              <pre dir="auto" lang={textLang(page.text, language)}>{page.text}</pre>
            </details>
          {/if}
        </aside>
      {/if}
    </div>

    <div class="card save">
      <h2>Save to a deck</h2>
      <div class="grid">
        <fieldset>
          <legend class="sr-only">Deck</legend>
          <label class="check"><input type="radio" bind:group={targetKind} value="new" /> New deck</label>
          {#if targetKind === "new"}
            <label><span class="sr-only">New deck name</span><input type="text" bind:value={newDeckName} /></label>
          {/if}
          <label class="check">
            <input type="radio" bind:group={targetKind} value="existing" disabled={decks.length === 0} /> Existing deck
          </label>
          {#if targetKind === "existing"}
            <label>
              <span class="sr-only">Existing deck</span>
              <select bind:value={targetDeck}>
                {#each decks as d (d.deck.id)}<option value={d.deck.id}>{d.deck.name}</option>{/each}
              </select>
            </label>
          {/if}
        </fieldset>
        <label>
          Card type
          <select bind:value={noteTypeId}>
            {#each noteTypes as t (t.id)}<option value={t.id}>{t.name}</option>{/each}
          </select>
          <span class="muted small">“Basic (and reversed card)” also asks you back to front.</span>
        </label>
      </div>
      {#if skippedEmpty > 0}
        <p class="muted small">{skippedEmpty} ticked card{skippedEmpty === 1 ? " has" : "s have"} an empty front and won't be added.</p>
      {/if}
      <div class="row">
        {#if confirmDiscard}
          <span>Discard this import?</span>
          <button class="danger" onclick={discard}>Yes, discard</button>
          <button onclick={() => (confirmDiscard = false)}>Keep it</button>
        {:else}
          <button class="danger" onclick={() => (confirmDiscard = true)}>Discard import…</button>
        {/if}
        <span class="spacer"></span>
        <button
          class="primary"
          onclick={commit}
          disabled={saving || included.length === 0 || (targetKind === "existing" && !targetDeck)}>
          {saving ? "Adding…" : `Add ${included.length} card${included.length === 1 ? "" : "s"}`}
        </button>
      </div>
    </div>
  {/if}
</section>

<style>
  .study { padding: 0.6rem 0.8rem; }
  .study p { margin: 0.2rem 0 0; }
  .study .grow { flex: 1; min-width: 12rem; }
  .found { gap: 0.25rem; }
  .ai-gen { border: 1px solid var(--border); border-radius: 8px; padding: 0.5rem 0.75rem; display: flex; flex-direction: column; gap: 0.5rem; }
  .ai-gen label { display: flex; flex-direction: column; gap: 0.2rem; font-size: 0.9rem; }
  .ai-gen .grow { flex: 1; min-width: 12rem; }
  .ai-gen p { margin: 0.3rem 0 0; }
  .review { display: flex; flex-direction: column; gap: 0.75rem; }
  h1 { margin: 0; overflow-wrap: anywhere; }
  .small { font-size: 0.85rem; }
  .layout { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 1rem; align-items: start; }
  .layout.single { grid-template-columns: minmax(0, 1fr); }
  @media (max-width: 52rem) { .layout { grid-template-columns: minmax(0, 1fr); } }
  .drafts { display: flex; flex-direction: column; gap: 0.5rem; min-width: 0; }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .draft { padding: 0.6rem 0.8rem; display: flex; flex-direction: column; gap: 0.4rem; }
  .draft.off { opacity: 0.6; }
  .draft.current { border-color: var(--accent); }
  .top { gap: 0.25rem; }
  .check { display: flex; align-items: center; gap: 0.4rem; }
  .sides { display: grid; grid-template-columns: 1fr 1fr; gap: 0.5rem; }
  .side label { display: flex; flex-direction: column; gap: 0.15rem; }
  .pic { display: flex; flex-direction: column; gap: 0.2rem; margin-top: 0.3rem; }
  .pic button { align-self: flex-start; }
  .viewer { position: sticky; top: 4rem; display: flex; flex-direction: column; gap: 0.5rem; max-height: calc(100dvh - 5rem); overflow: auto; }
  .pagepick { flex: 1; }
  .frame { position: relative; user-select: none; touch-action: none; cursor: crosshair; line-height: 0; }
  .frame img { width: 100%; height: auto; border: 1px solid var(--border); border-radius: 4px; }
  .box { position: absolute; border: 2px solid var(--accent); background: rgb(79 70 229 / 0.15); pointer-events: none; }
  .actions { gap: 0.4rem; }
  pre { white-space: pre-wrap; overflow-wrap: anywhere; font-size: 0.85rem; margin: 0.5rem 0 0; }
  .save { display: flex; flex-direction: column; gap: 0.75rem; }
  .save label { display: flex; flex-direction: column; gap: 0.25rem; }
  .save label.check { flex-direction: row; }
  fieldset { border: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.35rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr)); gap: 0.75rem; }

  /* Phones: the page viewer sits above the drafts instead of beside them. */
  @media (max-width: 40rem) {
    .viewer { position: static; max-height: none; }
    .sides { grid-template-columns: minmax(0, 1fr); }
  }
</style>
