<script lang="ts">
  import { api, errorText, type Fields, type Note, type NoteType, type Side } from "./api";
  import SideEditor from "./SideEditor.svelte";

  let {
    deckId,
    noteTypes,
    note = null,
    onsaved,
    oncancel,
  }: {
    deckId: string;
    noteTypes: NoteType[];
    note?: Note | null;
    onsaved: (note: Note) => void;
    oncancel: () => void;
  } = $props();

  const blank = (): Side => [{ kind: "text", text: "" }];
  // Editing starts from a copy of the note; later prop changes don't reset the form.
  // svelte-ignore state_referenced_locally
  const initial = note;

  let noteTypeId = $state(initial?.note_type_id ?? "basic");
  let fields: Fields = $state(initial ? structuredClone($state.snapshot(initial.fields)) : {});
  let tags = $state(initial?.tags.join(" ") ?? "");
  let error = $state("");
  let saving = $state(false);

  let noteType = $derived(noteTypes.find((t) => t.id === noteTypeId) ?? noteTypes[0]);

  $effect(() => {
    for (const f of noteType?.fields ?? []) {
      if (!fields[f]) fields[f] = blank();
    }
  });

  async function save(e?: Event) {
    e?.preventDefault();
    if (!noteType) return;
    saving = true;
    error = "";
    // Drop empty text boxes and fields this note type doesn't use.
    const clean: Fields = {};
    for (const f of noteType.fields) {
      clean[f] = (fields[f] ?? []).filter((b) => b.kind !== "text" || b.text.trim() !== "");
    }
    const tagList = tags.split(/\s+/).filter(Boolean);
    try {
      const saved = initial
        ? await api.updateNote(initial.id, clean, tagList)
        : await api.addNote(deckId, noteType.id, clean, tagList);
      onsaved(saved);
      if (!initial) {
        fields = {};
        for (const f of noteType.fields) fields[f] = blank();
      }
    } catch (err) {
      error = errorText(err);
    } finally {
      saving = false;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") save(e);
    if (e.key === "Escape") oncancel();
  }
</script>

<!-- Keyboard shortcuts bubble up from the fields inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="card editor" onsubmit={save} {onkeydown} aria-label={initial ? "Edit note" : "New note"}>
  <div class="row">
    <h2>{initial ? "Edit note" : "New note"}</h2>
    <span class="spacer"></span>
    {#if !initial}
      <label class="row">
        <span>Type</span>
        <select bind:value={noteTypeId}>
          {#each noteTypes as t (t.id)}<option value={t.id}>{t.name}</option>{/each}
        </select>
      </label>
    {/if}
  </div>
  {#if noteType?.kind === "cloze"}
    <p class="muted hint">
      Wrap words to hide in <code>{"{{c1::...}}"}</code>. Each number makes one card, e.g.
      <code>{"{{c1::ATP}} is made in the {{c2::mitochondria}}"}</code>. Add a hint after two colons:
      <code>{"{{c1::ATP::molecule}}"}</code>.
    </p>
  {/if}
  <div class="sides">
    {#each noteType?.fields ?? [] as f (f)}
      {#if fields[f]}
        <SideEditor bind:side={fields[f]} label={f} />
      {/if}
    {/each}
  </div>
  <label>
    <span>Tags <span class="muted">(separate with spaces)</span></span>
    <input type="text" bind:value={tags} />
  </label>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <span class="muted hint">Ctrl+Enter to save</span>
    <span class="spacer"></span>
    <button type="button" onclick={oncancel}>{initial ? "Cancel" : "Close"}</button>
    <button type="submit" class="primary" disabled={saving}>{initial ? "Save" : "Add"}</button>
  </div>
</form>

<style>
  .editor { display: flex; flex-direction: column; gap: 0.75rem; }
  .sides { display: grid; grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr)); gap: 0.75rem; }
  label { display: flex; flex-direction: column; gap: 0.25rem; }
  label.row { flex-direction: row; }
  select { width: auto; }
  .hint { font-size: 0.85rem; }
</style>
