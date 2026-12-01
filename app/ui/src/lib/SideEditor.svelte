<script lang="ts">
  import { api, errorText, mediaUrl, type Block, type Side } from "./api";
  import { textLang } from "./format";

  let { side = $bindable(), label }: { side: Side; label: string } = $props();

  let error = $state("");
  let busy = $state(false);
  let imageInput: HTMLInputElement | undefined = $state();
  let audioInput: HTMLInputElement | undefined = $state();
  const id = `side-${Math.random().toString(36).slice(2, 8)}`;

  function update(i: number, block: Block) {
    side = side.map((b, j) => (j === i ? block : b));
  }
  function remove(i: number) {
    side = side.filter((_, j) => j !== i);
  }
  function move(i: number, by: number) {
    const j = i + by;
    if (j < 0 || j >= side.length) return;
    const next = [...side];
    [next[i], next[j]] = [next[j]!, next[i]!];
    side = next;
  }
  async function addFile(e: Event, kind: "image" | "audio") {
    const input = e.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = "";
    if (files.length === 0) return;
    busy = true;
    error = "";
    try {
      const added: Block[] = [];
      for (const f of files) {
        const info = await api.addMedia(f);
        added.push(kind === "image" ? { kind, media: info.sha256 } : { kind, media: info.sha256, label: f.name });
      }
      side = [...side, ...added];
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }
</script>

<fieldset class="side-editor">
  <legend>{label}</legend>
  {#each side as block, i (i)}
    <div class="block">
      {#if block.kind === "text"}
        <label class="sr-only" for="{id}-{i}">{label} text</label>
        <textarea
          id="{id}-{i}"
          rows="2"
          dir="auto"
          lang={textLang(block.text)}
          value={block.text}
          oninput={(e) => update(i, { kind: "text", text: e.currentTarget.value })}
        ></textarea>
      {:else if block.kind === "image"}
        <img src={mediaUrl(block.media)} alt={block.alt ?? ""} />
        <label class="grow">
          <span class="muted small">Description (read aloud by screen readers)</span>
          <input
            type="text"
            value={block.alt ?? ""}
            oninput={(e) => update(i, { ...block, alt: e.currentTarget.value || undefined })}
          />
        </label>
      {:else}
        <audio controls src={mediaUrl(block.media)}></audio>
        <label class="grow">
          <span class="muted small">Label</span>
          <input
            type="text"
            value={block.label ?? ""}
            oninput={(e) => update(i, { ...block, label: e.currentTarget.value || undefined })}
          />
        </label>
      {/if}
      <div class="tools">
        <button type="button" class="link" onclick={() => move(i, -1)} disabled={i === 0} aria-label="Move up">↑</button>
        <button type="button" class="link" onclick={() => move(i, 1)} disabled={i === side.length - 1} aria-label="Move down">↓</button>
        <button type="button" class="link danger" onclick={() => remove(i)} aria-label="Remove this part">✕</button>
      </div>
    </div>
  {/each}
  <div class="row">
    <button type="button" onclick={() => (side = [...side, { kind: "text", text: "" }])}>+ Text</button>
    <button type="button" onclick={() => imageInput?.click()} disabled={busy}>+ Image</button>
    <button type="button" onclick={() => audioInput?.click()} disabled={busy}>+ Audio</button>
    {#if busy}<span class="muted" role="status">Adding…</span>{/if}
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <input bind:this={imageInput} type="file" accept="image/*" multiple hidden onchange={(e) => addFile(e, "image")} />
  <input bind:this={audioInput} type="file" accept="audio/*" hidden onchange={(e) => addFile(e, "audio")} />
</fieldset>

<style>
  .side-editor {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 0.75rem;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    min-width: 0;
  }
  legend { font-weight: 600; padding: 0 0.3rem; }
  .block { display: flex; gap: 0.5rem; align-items: flex-start; }
  .block > textarea { flex: 1; }
  .grow { flex: 1; display: flex; flex-direction: column; gap: 0.2rem; }
  .small { font-size: 0.85rem; }
  .tools { display: flex; flex-direction: column; }
  img { width: 6rem; height: 6rem; object-fit: cover; border-radius: 8px; border: 1px solid var(--border); }
  audio { width: 12rem; }
</style>
