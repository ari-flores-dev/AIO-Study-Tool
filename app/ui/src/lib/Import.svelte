<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    api,
    errorText,
    type AnkiReport,
    type ColumnMap,
    type DelimitedOptions,
    type JobSummary,
    type Language,
    type Separator,
    type TextPreview,
  } from "./api";

  let { onreview, ondecks }: { onreview: (jobId: string) => void; ondecks: () => void } = $props();

  let jobs: JobSummary[] = $state([]);
  let error = $state("");
  let ocrReady = $state(true);

  // The language of scanned pages and photos picks the text recognition model. "" is
  // Latin script (English, Spanish, French, German, Italian). Remembered on this device.
  const OCR_LANGUAGES: { code: Language | ""; name: string }[] = [
    { code: "", name: "English, Spanish, French, German or Italian" },
    { code: "ja", name: "Japanese" },
    { code: "zh", name: "Chinese (Mandarin, simplified or traditional)" },
    { code: "yue", name: "Chinese (Cantonese)" },
    { code: "ko", name: "Korean" },
    { code: "ar", name: "Arabic" },
    { code: "hi", name: "Hindi" },
    { code: "ru", name: "Russian" },
  ];
  let ocrLanguage = $state<Language | "">(remembered());
  function remembered(): Language | "" {
    try {
      const v = localStorage.getItem("ocr-language") ?? "";
      return OCR_LANGUAGES.some((l) => l.code === v) ? (v as Language | "") : "";
    } catch {
      return "";
    }
  }
  $effect(() => {
    const lang = ocrLanguage;
    try {
      localStorage.setItem("ocr-language", lang);
    } catch {
      // Private mode or storage off: the choice just isn't remembered.
    }
    api.ocrAvailable(lang || null).then(
      (ok) => (ocrReady = ok),
      () => (ocrReady = false),
    );
  });

  type Panel =
    | { kind: "none" }
    | { kind: "text"; source: "csv" | "quizlet"; name: string }
    | { kind: "anki"; name: string; report: AnkiReport | null }
    | { kind: "reading"; name: string; done: number; total: number; drafts: number; note: string };
  let panel: Panel = $state({ kind: "none" });
  let cancelled = $state(false);

  async function load() {
    try {
      jobs = await api.listImportJobs();
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  /** A picked file's name for titles. Phones may only give an opaque URL, hence the fallback. */
  async function fileName(path: string, fallback: string) {
    try {
      return (await api.pickedName(path)) ?? fallback;
    } catch {
      return fallback;
    }
  }

  // ---- CSV and Quizlet ----
  let text = $state("");
  let opts: DelimitedOptions = $state({ field: { kind: "tab" }, row: { kind: "new_line" }, quoted: false, has_header: false });
  let map: ColumnMap = $state({ front: 0, back: 1, tags: null });
  let preview = $state<TextPreview | null>(null);
  let customField = $state(" - ");
  let customRow = $state(";;");

  async function pickCsv() {
    error = "";
    const path = await open({ multiple: false, filters: [{ name: "CSV or text", extensions: ["csv", "tsv", "txt"] }] });
    if (typeof path !== "string") return;
    try {
      text = await api.readTextFile(path);
      opts = await api.sniffText(text);
      map = { front: 0, back: 1, tags: null };
      panel = { kind: "text", source: "csv", name: await fileName(path, "Spreadsheet") };
    } catch (e) {
      error = errorText(e);
    }
  }

  function startQuizlet() {
    text = "";
    opts = { field: { kind: "tab" }, row: { kind: "new_line" }, quoted: false, has_header: false };
    map = { front: 0, back: 1, tags: null };
    panel = { kind: "text", source: "quizlet", name: "Quizlet set" };
  }

  const sepValue = (s: Separator) => (s.kind === "custom" ? "custom" : s.kind);
  function setField(v: string) {
    opts.field = v === "custom" ? { kind: "custom", value: customField } : ({ kind: v } as Separator);
  }
  function setRow(v: string) {
    opts.row = v === "custom" ? { kind: "custom", value: customRow } : ({ kind: v } as Separator);
  }

  // Live preview as the text or separators change.
  $effect(() => {
    if (panel.kind !== "text") return;
    const t = text;
    const o = $state.snapshot(opts);
    if (o.field.kind === "custom") o.field.value = customField;
    if (o.row.kind === "custom") o.row.value = customRow;
    const handle = setTimeout(async () => {
      try {
        preview = t.trim() ? await api.previewText(t, o) : null;
      } catch (e) {
        error = errorText(e);
      }
    }, 150);
    return () => clearTimeout(handle);
  });

  let columns = $derived(
    Array.from({ length: Math.max(2, preview?.columns ?? 2) }, (_, i) => preview?.header?.[i] || `Column ${i + 1}`),
  );

  async function makeTextJob() {
    if (panel.kind !== "text") return;
    error = "";
    const o = $state.snapshot(opts);
    if (o.field.kind === "custom") o.field.value = customField;
    if (o.row.kind === "custom") o.row.value = customRow;
    try {
      const job = await api.importText(panel.source, panel.name, text, o, $state.snapshot(map));
      onreview(job.id);
    } catch (e) {
      error = errorText(e);
    }
  }

  // ---- Anki ----
  async function pickAnki() {
    error = "";
    const path = await open({ multiple: false, filters: [{ name: "Anki deck", extensions: ["apkg", "colpkg"] }] });
    if (typeof path !== "string") return;
    const name = await fileName(path, "Anki deck");
    panel = { kind: "anki", name, report: null };
    try {
      const report = await api.importAnki(path);
      panel = { kind: "anki", name, report };
    } catch (e) {
      error = errorText(e);
      panel = { kind: "none" };
    }
  }

  // ---- PDF ----
  async function pickPdf() {
    error = "";
    const path = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof path !== "string") return;
    const name = await fileName(path, "PDF");
    cancelled = false;
    panel = { kind: "reading", name, done: 0, total: 0, drafts: 0, note: "Opening…" };
    try {
      const { canvasJpeg, openPdf, pageImageBoxes, pageItems, pageSize, renderPage } = await import("./pdf");
      const bytes = await api.readFileBytes(path);
      const pdf = await openPdf(bytes);
      const job = await api.createImportJob("pdf", name);
      await api.saveJobSource(job.id, bytes, pdf.numPages);
      panel = { kind: "reading", name, done: 0, total: pdf.numPages, drafts: 0, note: "" };
      let scanned = 0;
      for (let n = 1; n <= pdf.numPages && !cancelled; n++) {
        const page = await pdf.getPage(n);
        const items = await pageItems(page);
        const chars = items.reduce((s, i) => s + i.text.trim().length, 0);
        let added = 0;
        if (chars < 20 && ocrReady) {
          // No text layer: a scanned page. Read it with OCR.
          scanned++;
          panel.note = `Page ${n} is scanned; reading it with text recognition…`;
          const canvas = await renderPage(page, 1800);
          const r = await api.addImagePage(job.id, await canvasJpeg(canvas), n, ocrLanguage || null);
          added = r.drafts;
        } else {
          // Pictures on the page, offered for cards and lessons. A page whose pictures
          // can't be listed still imports its text.
          const images = await pageImageBoxes(page).catch(() => []);
          added = await api.addPdfPage(job.id, n, items, images, pageSize(page));
        }
        page.cleanup();
        panel.done = n;
        panel.drafts += added;
        panel.note = "";
      }
      await pdf.loadingTask.destroy();
      await api.finishImportJob(job.id);
      if (scanned && !ocrReady) error = "Some pages are scanned images, and text recognition isn't installed in this build.";
      onreview(job.id);
    } catch (e) {
      error = errorText(e);
      panel = { kind: "none" };
      await load();
    }
  }

  // ---- Photos ----
  async function pickPhotos() {
    error = "";
    const paths = await open({
      multiple: true,
      filters: [{ name: "Photos", extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp"] }],
    });
    const list = typeof paths === "string" ? [paths] : (paths ?? []);
    if (list.length === 0) return;
    cancelled = false;
    const names = await Promise.all(list.map((p, i) => fileName(p, `Photo ${i + 1}`)));
    const name = list.length === 1 ? names[0]! : `${list.length} photos`;
    panel = { kind: "reading", name, done: 0, total: list.length, drafts: 0, note: "" };
    try {
      const job = await api.createImportJob("photos", name);
      const failed: string[] = [];
      for (const [i, p] of list.entries()) {
        if (cancelled) break;
        panel.note = `Reading ${names[i]}…`;
        try {
          const r = await api.addImagePage(job.id, await api.readFileBytes(p), undefined, ocrLanguage || null);
          panel.drafts += r.drafts;
        } catch (e) {
          failed.push(`${names[i]}: ${errorText(e)}`);
        }
        panel.done += 1;
      }
      await api.finishImportJob(job.id);
      if (failed.length) error = `Some photos couldn't be read. ${failed.join(" ")}`;
      onreview(job.id);
    } catch (e) {
      error = errorText(e);
      panel = { kind: "none" };
      await load();
    }
  }

  async function discard(id: string) {
    try {
      await api.deleteImportJob(id);
      await load();
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<section class="import" aria-labelledby="import-title">
  <button class="link back" onclick={ondecks}>← Decks</button>
  <h1 id="import-title">Import</h1>
  <p class="muted">Imported cards land on a review screen first; nothing is added until you save it.</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if jobs.length && panel.kind === "none"}
    <div class="card">
      <h2>Waiting for review</h2>
      <ul class="jobs">
        {#each jobs as j (j.id)}
          <li>
            <span class="name">{j.name}</span>
            <span class="muted">{j.drafts} draft card{j.drafts === 1 ? "" : "s"}{j.status === "reading" ? " · stopped early" : ""}</span>
            <span class="spacer"></span>
            <button onclick={() => discard(j.id)}>Discard</button>
            <button class="primary" onclick={() => onreview(j.id)}>Review</button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if panel.kind === "none"}
    <div class="sources">
      <button class="card source" onclick={pickPdf}>
        <strong>PDF</strong>
        <span class="muted">Lecture slides, notes, textbook chapters. Scanned pages are read with offline text recognition.</span>
      </button>
      <button class="card source" onclick={pickPhotos}>
        <strong>Photos</strong>
        <span class="muted">Pictures of notes or book pages. Location and camera details are removed.</span>
      </button>
      <button class="card source" onclick={pickAnki}>
        <strong>Anki deck</strong>
        <span class="muted">.apkg or .colpkg, with images, sounds and your review history.</span>
      </button>
      <button class="card source" onclick={startQuizlet}>
        <strong>Quizlet set</strong>
        <span class="muted">Paste the text from Quizlet's Export.</span>
      </button>
      <button class="card source" onclick={pickCsv}>
        <strong>CSV or text file</strong>
        <span class="muted">Spreadsheet exports; pick which columns go where.</span>
      </button>
    </div>
    <label class="ocr-language">
      Language of scanned pages and photos
      <select bind:value={ocrLanguage}>
        {#each OCR_LANGUAGES as l (l.code)}<option value={l.code}>{l.name}</option>{/each}
      </select>
    </label>
    {#if !ocrReady}
      <p class="muted small">Text recognition for this language isn't included in this build, so scanned pages and photos won't produce cards (you can still crop pictures from them).</p>
    {/if}
  {:else if panel.kind === "reading"}
    <div class="card" role="status" aria-live="polite">
      <h2>Reading {panel.name}</h2>
      <div class="meter" role="progressbar" aria-label="Pages read" aria-valuemin="0" aria-valuemax={panel.total} aria-valuenow={panel.done}>
        <div style:width="{panel.total ? (panel.done / panel.total) * 100 : 0}%"></div>
      </div>
      <p>{panel.done} of {panel.total || "?"} · {panel.drafts} draft cards so far</p>
      {#if panel.note}<p class="muted">{panel.note}</p>{/if}
      <button onclick={() => (cancelled = true)} disabled={cancelled}>{cancelled ? "Stopping…" : "Stop and review what's read"}</button>
    </div>
  {:else if panel.kind === "anki"}
    <div class="card" role="status" aria-live="polite">
      <h2>{panel.report ? "Imported" : "Importing"} {panel.name}</h2>
      {#if !panel.report}
        <p>Reading the deck, its media and review history…</p>
      {:else}
        {@const r = panel.report}
        <ul>
          <li>{r.notes} notes and {r.cards} cards into {r.decks.length ? r.decks.join(", ") : "no new decks"}</li>
          <li>{r.scheduled} cards kept their schedule, with {r.reviews} past reviews</li>
          <li>{r.media} images and sounds</li>
          {#if r.duplicates}<li>{r.duplicates} notes were already here and were skipped</li>{/if}
        </ul>
        {#if r.missing_media.length}
          <details>
            <summary>{r.missing_media.length} media files couldn't be imported</summary>
            <p class="muted small">Missing from the package or in a format the app can't show (such as video). The cards say which.</p>
            <ul class="small">{#each r.missing_media.slice(0, 50) as m (m)}<li>{m}</li>{/each}</ul>
          </details>
        {/if}
        <div class="row"><span class="spacer"></span><button class="primary" onclick={ondecks}>Go to decks</button></div>
      {/if}
    </div>
  {:else if panel.kind === "text"}
    <div class="card textimport">
      <h2>{panel.source === "quizlet" ? "Quizlet set" : panel.name}</h2>
      {#if panel.source === "quizlet"}
        <p class="muted">
          In Quizlet, open the set, choose <em>Export</em>, then <em>Copy text</em>, and paste it here. Images don't come
          along; you can add them to cards afterwards.
        </p>
        <label>Set name <input type="text" bind:value={panel.name} /></label>
        <label>Exported text <textarea rows="8" bind:value={text} placeholder={"perro\tdog\ngato\tcat"}></textarea></label>
      {/if}
      <div class="grid">
        <label>
          Between term and definition
          <select value={sepValue(opts.field)} onchange={(e) => setField(e.currentTarget.value)}>
            <option value="tab">Tab</option>
            <option value="comma">Comma</option>
            <option value="semicolon">Semicolon</option>
            <option value="custom">Custom</option>
          </select>
        </label>
        {#if opts.field.kind === "custom"}
          <label>Custom separator <input type="text" bind:value={customField} /></label>
        {/if}
        <label>
          Between cards
          <select value={sepValue(opts.row)} onchange={(e) => setRow(e.currentTarget.value)}>
            <option value="new_line">New line</option>
            <option value="semicolon">Semicolon</option>
            <option value="custom">Custom</option>
          </select>
        </label>
        {#if opts.row.kind === "custom"}
          <label>Custom separator <input type="text" bind:value={customRow} /></label>
        {/if}
      </div>
      <div class="row">
        <label class="check"><input type="checkbox" bind:checked={opts.quoted} /> Fields may be in "quotes"</label>
        <label class="check"><input type="checkbox" bind:checked={opts.has_header} /> First row is a header</label>
      </div>
      <div class="grid">
        <label>Front <select bind:value={map.front}>{#each columns as c, i (i)}<option value={i}>{c}</option>{/each}</select></label>
        <label>Back <select bind:value={map.back}>{#each columns as c, i (i)}<option value={i}>{c}</option>{/each}</select></label>
        <label>
          Tags
          <select value={map.tags ?? -1} onchange={(e) => { const v = Number(e.currentTarget.value); map.tags = v < 0 ? null : v; }}>
            <option value={-1}>None</option>
            {#each columns as c, i (i)}<option value={i}>{c}</option>{/each}
          </select>
        </label>
      </div>
      {#if preview}
        <p class="muted">{preview.total} cards found{preview.total > preview.rows.length ? `; showing the first ${preview.rows.length}` : ""}.</p>
        <div class="scroll">
          <table>
            <thead><tr><th scope="col">Front</th><th scope="col">Back</th>{#if map.tags !== null}<th scope="col">Tags</th>{/if}</tr></thead>
            <tbody>
              {#each preview.rows.slice(0, 20) as r, i (i)}
                <tr><td>{r[map.front] ?? ""}</td><td>{r[map.back] ?? ""}</td>{#if map.tags !== null}<td>{r[map.tags] ?? ""}</td>{/if}</tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">Nothing to import yet.</p>
      {/if}
      <div class="row">
        <button onclick={() => (panel = { kind: "none" })}>Cancel</button>
        <span class="spacer"></span>
        <button class="primary" onclick={makeTextJob} disabled={!preview?.total}>Review {preview?.total ?? 0} cards</button>
      </div>
    </div>
  {/if}
</section>

<style>
  .import { display: flex; flex-direction: column; gap: 1rem; max-width: 52rem; margin: 0 auto; }
  .back { align-self: flex-start; }
  .ocr-language { display: flex; flex-direction: column; gap: 0.25rem; max-width: 28rem; }
  h1 { margin: 0; }
  .sources { display: grid; grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr)); gap: 0.75rem; }
  .source { display: flex; flex-direction: column; align-items: flex-start; gap: 0.35rem; text-align: left; min-height: 7rem; }
  .source strong { font-size: 1.1rem; }
  .jobs { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .jobs li { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
  .name { font-weight: 600; overflow-wrap: anywhere; }
  .meter { height: 8px; background: var(--surface-2); border-radius: 4px; overflow: hidden; margin-bottom: 0.5rem; }
  .meter div { height: 100%; background: var(--accent); }
  .textimport { display: flex; flex-direction: column; gap: 0.75rem; }
  .textimport label { display: flex; flex-direction: column; gap: 0.25rem; }
  .textimport label.check { flex-direction: row; align-items: center; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr)); gap: 0.75rem; }
  .scroll { overflow: auto; max-height: 20rem; border: 1px solid var(--border); border-radius: 8px; }
  table { width: 100%; border-collapse: collapse; }
  th, td { text-align: left; padding: 0.35rem 0.5rem; border-bottom: 1px solid var(--border); vertical-align: top; white-space: pre-wrap; overflow-wrap: anywhere; }
  th { position: sticky; top: 0; background: var(--surface); }
  .small { font-size: 0.85rem; }
</style>
