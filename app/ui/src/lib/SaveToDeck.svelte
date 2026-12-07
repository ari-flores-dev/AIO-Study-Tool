<script lang="ts">
  import { api, errorText, type DeckSummary, type ImportTarget } from "./api";

  // Pick a deck (or name a new one) for cards made in a lesson or from a picture.
  let {
    label,
    suggestedName,
    onsave,
    oncancel,
  }: {
    label: string;
    suggestedName: string;
    onsave: (target: ImportTarget, noteTypeId: string) => Promise<void>;
    oncancel: () => void;
  } = $props();

  let decks: DeckSummary[] = $state([]);
  let kind = $state<"new" | "existing">("new");
  let deckId = $state("");
  let newName = $state("");
  let reverse = $state(false);
  let busy = $state(false);
  let error = $state("");

  $effect(() => {
    newName = suggestedName;
  });
  api.listDecks().then(
    (d) => {
      decks = d;
      if (d.length) {
        deckId = d[0]!.deck.id;
        kind = "existing";
      }
    },
    (e) => (error = errorText(e)),
  );

  async function save(e: Event) {
    e.preventDefault();
    busy = true;
    error = "";
    try {
      const target: ImportTarget =
        kind === "new" ? { kind: "new", value: newName.trim() || "Lesson cards" } : { kind: "existing", value: deckId };
      await onsave(target, reverse ? "basic-reverse" : "basic");
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }
</script>

<form class="save card" onsubmit={save}>
  <fieldset>
    <legend>{label}</legend>
    <label class="check">
      <input type="radio" bind:group={kind} value="existing" disabled={decks.length === 0} /> Existing deck
    </label>
    {#if kind === "existing"}
      <label>
        <span class="sr-only">Deck</span>
        <select bind:value={deckId}>
          {#each decks as d (d.deck.id)}<option value={d.deck.id}>{d.deck.name}</option>{/each}
        </select>
      </label>
    {/if}
    <label class="check"><input type="radio" bind:group={kind} value="new" /> New deck</label>
    {#if kind === "new"}
      <label><span class="sr-only">New deck name</span><input type="text" bind:value={newName} maxlength="200" /></label>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={reverse} /> Also ask back to front</label>
  </fieldset>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <span class="spacer"></span>
    <button type="button" onclick={oncancel}>Cancel</button>
    <button type="submit" class="primary" disabled={busy || (kind === "existing" && !deckId)}>
      {busy ? "Saving…" : "Save"}
    </button>
  </div>
</form>

<style>
  .save { display: flex; flex-direction: column; gap: 0.5rem; }
  fieldset { border: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.35rem; }
  legend { font-weight: 600; margin-bottom: 0.25rem; }
  .check { display: flex; align-items: center; gap: 0.4rem; }
  p { margin: 0; }
</style>
