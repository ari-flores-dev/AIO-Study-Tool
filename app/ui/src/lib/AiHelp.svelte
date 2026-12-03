<script lang="ts">
  import { api, errorText, MEDICAL_SHORT, sideText, type CardHelp, type ChatMessage, type Language, type Side } from "./api";

  // AI help on a card after the answer is shown: an explanation, or a short tutor chat.
  // Only this card's text and the chat are sent; nothing is kept on the server.
  let {
    front,
    back,
    language,
    answer = null,
  }: { front: Side; back: Side; language: Language | null; answer?: string | null } = $props();

  let open = $state(false);
  let messages: ChatMessage[] = $state([]);
  let draft = $state("");
  let busy = $state(false);
  let error = $state("");
  let input: HTMLTextAreaElement | undefined = $state();

  const card = (): CardHelp => ({
    front: sideText(front),
    back: sideText(back),
    subject: language ? "language" : "general",
    language,
  });

  async function explain() {
    open = true;
    busy = true;
    error = "";
    try {
      const r = await api.aiExplain(card(), answer);
      messages = [...messages, { role: "user", text: "Explain this card." }, { role: "assistant", text: r.text }];
      queueMicrotask(() => input?.focus());
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function send() {
    const text = draft.trim();
    if (!text || busy) return;
    busy = true;
    error = "";
    const next: ChatMessage[] = [...messages, { role: "user", text }];
    try {
      // The server keeps nothing, so the last turns go with each message.
      const r = await api.aiTutor(card(), next.slice(-19));
      messages = [...next, { role: "assistant", text: r.text }];
      draft = "";
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }
</script>

<div class="ai-help">
  {#if !open}
    <div class="row">
      <button class="link" onclick={explain} disabled={busy}>Explain with AI</button>
      <button class="link" onclick={() => ((open = true), queueMicrotask(() => input?.focus()))}>Ask the tutor</button>
    </div>
  {:else}
    <div class="chat card" aria-label="AI tutor">
      <ol class="messages" aria-live="polite">
        {#each messages as m, i (i)}
          <li class={m.role}><span class="sr-only">{m.role === "user" ? "You" : "Tutor"}: </span>{m.text}</li>
        {/each}
        {#if busy}<li class="assistant muted">Thinking…</li>{/if}
      </ol>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <form class="row" onsubmit={(e) => (e.preventDefault(), send())}>
        <label class="sr-only" for="tutor-input">Ask about this card</label>
        <textarea id="tutor-input" bind:this={input} bind:value={draft} rows="2" placeholder="Ask about this card…" {onkeydown}></textarea>
        <button type="submit" disabled={busy || !draft.trim()}>Send</button>
      </form>
      <p class="muted small">AI can make mistakes. {MEDICAL_SHORT}</p>
      <button class="link small" onclick={() => ((open = false), (messages = []), (error = ""))}>Close</button>
    </div>
  {/if}
</div>

<style>
  .ai-help { display: flex; flex-direction: column; gap: 0.5rem; }
  .chat { display: flex; flex-direction: column; gap: 0.5rem; padding: 0.75rem; }
  .messages { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.4rem; max-height: 22rem; overflow-y: auto; }
  .messages li { padding: 0.4rem 0.6rem; border-radius: 8px; white-space: pre-wrap; }
  .user { background: var(--surface-2); align-self: flex-end; max-width: 85%; }
  .assistant { border: 1px solid var(--border); max-width: 95%; }
  textarea { flex: 1; resize: vertical; font: inherit; }
  .small { font-size: 0.85rem; margin: 0; }
</style>
