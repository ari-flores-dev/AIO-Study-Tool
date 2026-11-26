<script lang="ts">
  import { api, errorText, type AppInfo } from "./lib/api";
  import DeckList from "./lib/DeckList.svelte";
  import DeckView from "./lib/DeckView.svelte";
  import Settings from "./lib/Settings.svelte";
  import Study from "./lib/Study.svelte";

  type View =
    | { name: "decks" }
    | { name: "deck"; id: string }
    | { name: "study"; deckId: string | null; from: View }
    | { name: "settings" };

  let view: View = $state({ name: "decks" });
  let info: AppInfo | null = $state(null);
  let error = $state("");

  async function loadInfo() {
    try {
      info = await api.appInfo();
    } catch (e) {
      error = errorText(e);
    }
  }
  loadInfo();

  async function answerCrashQuestion(enabled: boolean) {
    await api.setCrashReports(enabled);
    await loadInfo();
  }
</script>

<header class="bar">
  <button class="link brand" onclick={() => (view = { name: "decks" })}>AIO Study Tool</button>
  <span class="spacer"></span>
  <button class="link" onclick={() => (view = { name: "settings" })}>Settings</button>
</header>

<main>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if view.name === "decks"}
    <DeckList
      onopen={(id) => (view = { name: "deck", id })}
      onstudy={(deckId) => (view = { name: "study", deckId, from: { name: "decks" } })} />
  {:else if view.name === "deck"}
    {#key view.id}
      <DeckView
        deckId={view.id}
        onback={() => (view = { name: "decks" })}
        onstudy={(deckId) => (view = { name: "study", deckId, from: view })} />
    {/key}
  {:else if view.name === "study"}
    {@const from = view.from}
    <Study deckId={view.deckId} onexit={() => (view = from)} />
  {:else if view.name === "settings" && info}
    <Settings {info} onback={() => (view = { name: "decks" })} onchange={loadInfo} />
  {/if}
</main>

{#if info && info.crash_reports === null}
  <div class="backdrop">
    <div class="card dialog" role="dialog" aria-modal="true" aria-labelledby="consent-title">
      <h2 id="consent-title">Help fix crashes?</h2>
      <p>
        If the app crashes, it can save a short report: the app version, your operating system and where the error
        happened. Never your cards, files or study history. You can change this any time in Settings.
      </p>
      <div class="row">
        <span class="spacer"></span>
        <button onclick={() => answerCrashQuestion(false)}>No thanks</button>
        <button class="primary" onclick={() => answerCrashQuestion(true)}>Yes, save crash reports</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    padding: 0.5rem 1rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    position: sticky;
    top: 0;
    z-index: 1;
  }
  .brand { font-weight: 700; font-size: 1.05rem; color: var(--text); }
  main { padding: 1rem; max-width: 64rem; margin: 0 auto; }
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 0.45);
    display: grid;
    place-items: center;
    padding: 1rem;
    z-index: 10;
  }
  .dialog { max-width: 30rem; }
</style>
