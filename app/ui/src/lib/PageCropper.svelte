<script lang="ts">
  import { api, errorText, mediaUrl, type Crop, type Figure, type Material } from "./api";
  import type { PdfDocument } from "./pdf";
  const pdfLib = () => import("./pdf");

  // Cut a picture out of a page of the material by dragging over it. Photo and scanned
  // pages are cut on the Rust side from the stored image; PDF pages are drawn here with
  // pdf.js and cut from the drawing.
  let { material, onadded }: { material: Material; onadded: (f: Figure) => void } = $props();

  let pages = $derived(material.data.pages);
  let pageNumber = $state<number>(0);
  $effect(() => {
    if (!pages.some((p) => p.number === pageNumber)) pageNumber = pages[0]?.number ?? 0;
  });
  let page = $derived(pages.find((p) => p.number === pageNumber) ?? null);

  let pdf: PdfDocument | null = null;
  let canvases: Record<number, HTMLCanvasElement> = {};
  let rendered: Record<number, string> = $state({});
  let error = $state("");
  let caption = $state("");
  let busy = $state(false);

  async function draw(n: number): Promise<HTMLCanvasElement | null> {
    if (canvases[n]) return canvases[n]!;
    if (!material.data.source_file) return null;
    const lib = await pdfLib();
    pdf ??= await lib.openPdf(await api.materialFile(material.id, material.data.source_file));
    const p = await pdf.getPage(n);
    const canvas = await lib.renderPage(p, 1600);
    p.cleanup();
    canvases[n] = canvas;
    return canvas;
  }

  let src = $derived(page ? (page.image ? mediaUrl(page.image) : (rendered[page.number] ?? null)) : null);
  $effect(() => {
    const p = page;
    if (!p || p.image || rendered[p.number]) return;
    draw(p.number)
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

  // Drag to choose part of the page; fractions of the image size.
  let crop = $state<Crop | null>(null);
  let from: { x: number; y: number } | null = null;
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
      // Some input devices can't be captured; dragging still works inside the page.
    }
    from = point(e);
    crop = null;
  }
  function move(e: PointerEvent) {
    if (!from) return;
    const p = point(e);
    crop = { x: Math.min(from.x, p.x), y: Math.min(from.y, p.y), w: Math.abs(p.x - from.x), h: Math.abs(p.y - from.y) };
  }
  function up() {
    from = null;
    if (crop && (crop.w < 0.02 || crop.h < 0.02)) crop = null;
  }
  $effect(() => {
    void pageNumber;
    crop = null;
  });

  async function save() {
    if (!page || !crop) return;
    busy = true;
    error = "";
    try {
      let f: Figure;
      if (page.image) {
        f = await api.cutFigure(material.id, page.number, crop, caption);
      } else {
        const canvas = await draw(page.number);
        if (!canvas) throw new Error("The PDF for this material is missing.");
        const bytes = await (await pdfLib()).cropCanvas(canvas, crop);
        f = await api.addFigure(material.id, bytes, page.number, caption);
      }
      crop = null;
      caption = "";
      onadded(f);
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="cropper">
  {#if pages.length === 0}
    <p class="muted">This material has no pages.</p>
  {:else}
    <div class="row">
      <label class="grow">
        <span class="sr-only">Page</span>
        <select bind:value={pageNumber}>
          {#each pages as p (p.number)}<option value={p.number}>{p.label}</option>{/each}
        </select>
      </label>
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if src}
      <p class="muted small">Drag over the page to pick the picture.</p>
      <div
        class="frame"
        bind:this={frame}
        role="presentation"
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={up}>
        <img {src} alt={page?.label ?? ""} draggable="false" />
        {#if crop}
          <div
            class="box"
            style:left="{crop.x * 100}%"
            style:top="{crop.y * 100}%"
            style:width="{crop.w * 100}%"
            style:height="{crop.h * 100}%"></div>
        {/if}
      </div>
      {#if crop}
        <form class="row" onsubmit={(e) => (e.preventDefault(), save())}>
          <label class="grow">
            <span class="sr-only">Caption</span>
            <input type="text" bind:value={caption} maxlength="300" placeholder="Caption, e.g. Figure 2. The cell cycle" />
          </label>
          <button type="submit" class="primary" disabled={busy}>{busy ? "Saving…" : "Save picture"}</button>
          <button type="button" class="link" onclick={() => (crop = null)}>Clear</button>
        </form>
      {/if}
    {:else}
      <p class="muted">Loading the page…</p>
    {/if}
  {/if}
</div>

<style>
  .cropper { display: flex; flex-direction: column; gap: 0.5rem; }
  .grow { flex: 1; min-width: 10rem; }
  .small { font-size: 0.85rem; margin: 0; }
  .frame { position: relative; user-select: none; touch-action: none; cursor: crosshair; line-height: 0; }
  .frame img { width: 100%; height: auto; border: 1px solid var(--border); border-radius: 4px; }
  .box { position: absolute; border: 2px solid var(--accent); background: rgb(79 70 229 / 0.15); pointer-events: none; }
</style>
