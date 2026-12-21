<script lang="ts">
  import type { Language } from "./api";
  import { canDraw, keyRows, typeKey } from "./scriptKeys";

  // Help for answering in another script, under an answer box: an on-screen keyboard for
  // the language, and a pad to write the answer by hand with a mouse, finger or stylus.
  // The pad isn't read by the app: after checking, the learner compares their writing with
  // the answer and can mark it right. Pasting and system keyboards work in the box as usual.
  let {
    language,
    input,
    value = $bindable(),
    disabled = false,
    draw = true,
  }: { language: Language | null; input: HTMLInputElement | undefined; value: string; disabled?: boolean; draw?: boolean } = $props();

  let open: "" | "keys" | "draw" = $state("");
  let katakana = $state(false);
  let rows = $derived(keyRows(language, katakana));
  let drawable = $derived(draw && canDraw(language));

  function press(k: string) {
    if (!input || disabled) return;
    value = typeKey(input, language, k);
  }
  function backspace() {
    if (!input || disabled) return;
    const s = input.selectionStart ?? value.length;
    const e = input.selectionEnd ?? value.length;
    if (e === 0) return;
    // One whole character back (some are two UTF-16 units).
    const from = s === e ? s - ([...value.slice(0, s)].at(-1)?.length ?? 1) : s;
    value = value.slice(0, from) + value.slice(e);
    queueMicrotask(() => (input!.focus(), input!.setSelectionRange(from, from)));
  }

  // ---- Drawing ----
  let canvas: HTMLCanvasElement | undefined = $state();
  let strokes: { x: number; y: number; p: number }[][] = [];
  let drawing = false;
  let empty = $state(true);

  function point(e: PointerEvent) {
    const r = canvas!.getBoundingClientRect();
    // Mice report no pressure (0.5 while pressed); pens and some touch screens do.
    return { x: e.clientX - r.left, y: e.clientY - r.top, p: e.pointerType === "pen" ? e.pressure || 0.5 : 0.5 };
  }
  function down(e: PointerEvent) {
    if (!canvas) return;
    canvas.setPointerCapture(e.pointerId);
    drawing = true;
    strokes.push([point(e)]);
    empty = false;
    redraw();
  }
  function move(e: PointerEvent) {
    if (!drawing) return;
    for (const ev of e.getCoalescedEvents?.() ?? [e]) strokes.at(-1)!.push(point(ev));
    redraw();
  }
  function up() {
    drawing = false;
  }
  function undo() {
    strokes.pop();
    empty = strokes.length === 0;
    redraw();
  }
  function clear() {
    strokes = [];
    empty = true;
    redraw();
  }
  function redraw() {
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }
    const ctx = canvas.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    // Guide lines: a cross through the middle, as on character practice paper.
    ctx.strokeStyle = getComputedStyle(canvas).getPropertyValue("--border") || "#ccc";
    ctx.setLineDash([4, 6]);
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, h / 2);
    ctx.lineTo(w, h / 2);
    ctx.moveTo(w / 2, 0);
    ctx.lineTo(w / 2, h);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.strokeStyle = getComputedStyle(canvas).color;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const s of strokes) {
      for (let i = 1; i < s.length; i++) {
        ctx.lineWidth = 2 + s[i]!.p * 6;
        ctx.beginPath();
        ctx.moveTo(s[i - 1]!.x, s[i - 1]!.y);
        ctx.lineTo(s[i]!.x, s[i]!.y);
        ctx.stroke();
      }
      if (s.length === 1) {
        ctx.beginPath();
        ctx.arc(s[0]!.x, s[0]!.y, 2 + s[0]!.p * 3, 0, Math.PI * 2);
        ctx.fillStyle = ctx.strokeStyle;
        ctx.fill();
      }
    }
  }
  $effect(() => {
    if (open === "draw" && canvas) redraw();
  });
</script>

{#if rows || drawable}
  <div class="tools">
    <div class="row">
      {#if rows}
        <button type="button" class="link" aria-expanded={open === "keys"} onclick={() => (open = open === "keys" ? "" : "keys")}>⌨ On-screen keyboard</button>
      {/if}
      {#if drawable}
        <button type="button" class="link" aria-expanded={open === "draw"} onclick={() => (open = open === "draw" ? "" : "draw")}>✎ Write by hand</button>
      {/if}
      <span class="muted small">You can also paste, or use your device's {language === "zh" ? "pinyin " : language === "ja" ? "Japanese " : ""}keyboard.</span>
    </div>

    {#if open === "keys" && rows}
      <div class="keys" role="group" aria-label="On-screen keyboard" dir={language === "ar" ? "rtl" : "ltr"} lang={language ?? undefined}>
        {#each rows as row, ri (ri)}
          <div class="krow">
            {#each row as k (k)}
              <button type="button" class="key" {disabled} onmousedown={(e) => e.preventDefault()} onclick={() => press(k)}>{k}</button>
            {/each}
          </div>
        {/each}
        <div class="krow">
          {#if language === "ja"}
            <button type="button" class="key wide" onclick={() => (katakana = !katakana)} aria-pressed={katakana}>{katakana ? "ひらがな" : "カタカナ"}</button>
          {/if}
          <button type="button" class="key wide" {disabled} onmousedown={(e) => e.preventDefault()} onclick={() => press(" ")}>Space</button>
          <button type="button" class="key wide" {disabled} onmousedown={(e) => e.preventDefault()} onclick={backspace} aria-label="Delete">⌫</button>
        </div>
      </div>
    {/if}

    {#if open === "draw"}
      <div class="pad">
        <canvas
          bind:this={canvas}
          aria-label="Writing pad: draw your answer with a mouse, finger or stylus"
          onpointerdown={down}
          onpointermove={move}
          onpointerup={up}
          onpointercancel={up}></canvas>
        <div class="row">
          <button type="button" onclick={undo} disabled={empty}>Undo stroke</button>
          <button type="button" onclick={clear} disabled={empty}>Clear</button>
          <span class="muted small">Write the answer here, then press Check and compare. If yours matches, choose “I was right”.</span>
        </div>
      </div>
    {/if}
  </div>
{/if}

<style>
  .tools { display: flex; flex-direction: column; gap: 0.5rem; }
  .small { font-size: 0.85rem; }
  .keys { display: flex; flex-direction: column; gap: 0.3rem; align-items: center; }
  .krow { display: flex; flex-wrap: wrap; gap: 0.3rem; justify-content: center; }
  .key { min-width: 2.4rem; min-height: 2.4rem; padding: 0.2rem 0.4rem; font-size: 1.15rem; }
  .key.wide { min-width: 6rem; font-size: 0.95rem; }
  .pad { display: flex; flex-direction: column; gap: 0.5rem; }
  canvas {
    width: 100%;
    height: min(18rem, 50vh);
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    color: var(--text);
    touch-action: none;
    cursor: crosshair;
  }
</style>
