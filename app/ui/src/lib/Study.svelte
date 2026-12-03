<script lang="ts">
  import { api, errorText, type Language, type Rating, type StudyCard } from "./api";
  import { describeInterval, formatInterval } from "./format";
  import SideView from "./SideView.svelte";
  import { deckLanguages } from "./deckLanguages";
  import AiHelp from "./AiHelp.svelte";

  let { deckId, onexit }: { deckId: string | null; onexit: () => void } = $props();

  let current = $state<StudyCard | null>(null);
  let languages = $state(new Map<string, Language | null>());
  deckLanguages(true).then((m) => (languages = m));
  let language = $derived(current ? (languages.get(current.card.deck_id) ?? null) : null);
  let revealed = $state(false);
  let done = $state(false);
  let reviewed = $state(0);
  let error = $state("");
  let busy = $state(false);
  let notice = $state("");
  let shownAt = 0;
  let revealButton: HTMLButtonElement | undefined = $state();
  let goodButton: HTMLButtonElement | undefined = $state();

  const labels: Record<Rating, string> = { again: "Again", hard: "Hard", good: "Good", easy: "Easy" };

  async function next() {
    error = "";
    try {
      current = await api.nextCard(deckId);
      done = current === null;
      revealed = false;
      shownAt = performance.now();
      queueMicrotask(() => revealButton?.focus());
    } catch (e) {
      error = errorText(e);
    }
  }
  next();

  function reveal() {
    revealed = true;
    queueMicrotask(() => goodButton?.focus());
  }

  async function answer(rating: Rating) {
    if (!current || busy) return;
    busy = true;
    try {
      await api.answerCard(current.card.id, rating, Math.round(performance.now() - shownAt));
      reviewed += 1;
      notice = "";
      await next();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  // Only answers from this sitting can be undone, so an old review isn't changed by surprise.
  async function undo() {
    if (busy || reviewed === 0) return;
    busy = true;
    error = "";
    try {
      if (await api.undoReview()) {
        reviewed -= 1;
        notice = "Last answer undone. That card is back in the queue.";
        await next();
      }
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === "Escape") return onexit();
    if ((e.key === "z" && (e.ctrlKey || e.metaKey)) || (e.key === "u" && !e.ctrlKey && !e.metaKey && !e.altKey)) {
      e.preventDefault();
      undo();
      return;
    }
    if (!current) return;
    if (!revealed && (e.key === " " || e.key === "Enter")) {
      e.preventDefault();
      reveal();
    } else if (revealed && ["1", "2", "3", "4"].includes(e.key)) {
      e.preventDefault();
      answer((["again", "hard", "good", "easy"] as const)[Number(e.key) - 1]!);
    }
  }
</script>

<svelte:window {onkeydown} />

<section class="study" aria-labelledby="study-title">
  <div class="row">
    <button class="link" onclick={onexit}>← Back</button>
    <span class="spacer"></span>
    <button class="link" onclick={undo} disabled={busy || reviewed === 0} aria-keyshortcuts="U Control+Z">Undo <kbd>U</kbd></button>
    <span class="muted" aria-live="polite">{reviewed} reviewed</span>
  </div>
  {#if notice}<p class="muted notice" role="status">{notice}</p>{/if}
  <h1 id="study-title" class="sr-only">Study</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if done}
    <div class="card finished" role="status">
      <h2>All done for now</h2>
      <p class="muted">
        {reviewed > 0 ? `You reviewed ${reviewed} card${reviewed === 1 ? "" : "s"}.` : "Nothing is due."} Come back later
        for cards still in learning, or tomorrow for new ones.
      </p>
      <button class="primary" onclick={onexit}>Back to decks</button>
    </div>
  {:else if current}
    <p class="muted deck">{current.deck_name}</p>
    <!-- Tapping the card also shows the answer (the button below stays the accessible way). -->
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="card face" onclick={() => !revealed && reveal()}>
      <SideView side={current.front} label="Question" {language} />
      {#if revealed}
        <hr />
        <SideView side={current.back} label="Answer" {language} />
      {/if}
    </div>

    {#if revealed}
      {#key current.card.id}
        <AiHelp front={current.front} back={current.back} {language} />
      {/key}
    {/if}

    <div class="answer-bar">
      {#if !revealed}
        <button bind:this={revealButton} class="primary reveal" onclick={reveal}>
          Show answer <kbd>Space</kbd>
        </button>
      {:else}
        <div class="grades" role="group" aria-label="How well did you remember?">
          {#each current.buttons as b, i (b.rating)}
            {#if b.rating === "good"}
              <button
                bind:this={goodButton}
                class="grade {b.rating}"
                onclick={() => answer(b.rating)}
                disabled={busy}
                aria-label="{labels[b.rating]}, next review {describeInterval(b.interval_ms)}">
                <span class="when">{formatInterval(b.interval_ms)}</span>
                <span>{labels[b.rating]}</span>
                <kbd>{i + 1}</kbd>
              </button>
            {:else}
              <button
                class="grade {b.rating}"
                onclick={() => answer(b.rating)}
                disabled={busy}
                aria-label="{labels[b.rating]}, next review {describeInterval(b.interval_ms)}">
                <span class="when">{formatInterval(b.interval_ms)}</span>
                <span>{labels[b.rating]}</span>
                <kbd>{i + 1}</kbd>
              </button>
            {/if}
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .study { display: flex; flex-direction: column; gap: 0.75rem; max-width: 46rem; margin: 0 auto; width: 100%; }
  .deck { margin: 0; text-align: center; }
  .face { min-height: 16rem; display: flex; flex-direction: column; justify-content: center; gap: 1rem; padding: 2rem 1rem; }
  hr { border: none; border-top: 1px solid var(--border); width: 100%; margin: 0; }
  .answer-bar { display: flex; justify-content: center; }
  .reveal { min-width: 14rem; min-height: 3rem; }
  .grades { display: grid; grid-template-columns: repeat(4, 1fr); gap: 0.5rem; width: 100%; }
  .grade { display: flex; flex-direction: column; align-items: center; gap: 0.1rem; min-height: 4rem; font-weight: 600; }
  .when { font-size: 0.85rem; font-weight: 400; color: var(--muted); }
  .again { border-color: var(--again); color: var(--again); }
  .hard { border-color: var(--hard); color: var(--hard); }
  .good { border-color: var(--good); color: var(--good); }
  .easy { border-color: var(--easy); color: var(--easy); }
  kbd { font-size: 0.7rem; color: var(--muted); font-family: inherit; }
  .finished { text-align: center; padding: 2rem; }
  .notice { margin: 0; text-align: center; }

  /* Phones: answer buttons stay at the bottom of the screen, under the thumb. */
  @media (max-width: 40rem) {
    .study { min-height: calc(100dvh - 5.5rem - env(safe-area-inset-top)); }
    .face { min-height: 45vh; }
    .answer-bar {
      margin-top: auto;
      position: sticky;
      bottom: 0;
      background: var(--bg);
      padding: 0.5rem 0 max(0.5rem, env(safe-area-inset-bottom));
    }
    .reveal { width: 100%; }
    .grades { gap: 0.35rem; }
    .grade { padding: 0.4rem 0.2rem; }
  }
</style>
