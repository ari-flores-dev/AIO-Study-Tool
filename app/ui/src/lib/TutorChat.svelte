<script lang="ts">
  import {
    api,
    errorText,
    MEDICAL_DISCLAIMER,
    MEDICAL_SHORT,
    mediaUrl,
    replyParts,
    type ChatMessage,
    type Figure,
    type Material,
  } from "./api";
  import { textLang } from "./format";

  // Chat with the tutor about the material. The pages that fit each question (and the page
  // picked under "Focus on") go with it, with the captions of the pictures; the tutor can
  // show a picture in its answer. The conversation lives on this device only.
  let {
    material,
    figures,
    messages = $bindable(),
    onlessons,
  }: {
    material: Material;
    figures: Figure[];
    messages: ChatMessage[];
    onlessons: (goal: string) => void;
  } = $props();

  let draft = $state("");
  let busy = $state(false);
  let error = $state("");
  let focusPage = $state<number | "">("");
  let input: HTMLTextAreaElement | undefined = $state();
  let list: HTMLOListElement | undefined = $state();

  const starters = [
    "Teach me this material from the start, one idea at a time.",
    "Make me a study plan of short lessons for this material.",
    "Quiz me with one question at a time.",
    "Summarize the key points.",
  ];

  const figureFor = (ref: string) => figures.find((f) => `f${f.number}` === ref) ?? null;
  const medical = $derived(material.subject === "medicine" || material.subject === "science");

  async function send(text = draft) {
    text = text.trim();
    if (!text || busy) return;
    busy = true;
    error = "";
    const next: ChatMessage[] = [...messages, { role: "user", text }];
    messages = next;
    draft = "";
    queueMicrotask(() => list?.lastElementChild?.scrollIntoView({ block: "end" }));
    try {
      // The server keeps nothing, so the recent turns go with each message.
      const r = await api.tutorChat(material.id, next.slice(-19), focusPage === "" ? [] : [focusPage]);
      messages = [...next, { role: "assistant", text: r.text }];
      queueMicrotask(() => list?.lastElementChild?.scrollIntoView({ block: "start" }));
    } catch (e) {
      // Keep the question in the box so it can be sent again.
      messages = messages.slice(0, -1);
      draft = text;
      error = errorText(e);
    } finally {
      busy = false;
      queueMicrotask(() => input?.focus());
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }

  /** The learner's goal for lessons: their last question, if they asked for a plan. */
  function lessonsGoal() {
    const last = [...messages].reverse().find((m) => m.role === "user");
    return last && /plan|lesson|course|exam|test|week/i.test(last.text) ? last.text.slice(0, 300) : "";
  }
</script>

<section class="tutor" aria-label="Tutor">
  {#if messages.length === 0}
    <div class="intro">
      <p>
        Ask about anything in <strong>{material.name}</strong>. The tutor teaches from your pages, says where each
        point comes from, and shows pictures from the material when they help.
      </p>
      <div class="starters">
        {#each starters as s (s)}
          <button onclick={() => send(s)} disabled={busy}>{s}</button>
        {/each}
      </div>
    </div>
  {/if}

  <ol class="messages" bind:this={list} aria-live="polite">
    {#each messages as m, i (i)}
      <li class={m.role}>
        <span class="sr-only">{m.role === "user" ? "You" : "Tutor"}: </span>
        {#if m.role === "user"}
          <p dir="auto" lang={textLang(m.text, material.language)}>{m.text}</p>
        {:else}
          {#each replyParts(m.text) as part, k (k)}
            {#if part.kind === "text"}
              <p dir="auto" lang={textLang(part.text, material.language)}>{part.text}</p>
            {:else}
              {@const f = figureFor(part.ref)}
              {#if f}
                <figure>
                  <img src={mediaUrl(f.media)} alt={f.caption} />
                  <figcaption class="muted">{f.caption || `Picture ${part.ref}`}</figcaption>
                </figure>
              {/if}
            {/if}
          {/each}
        {/if}
      </li>
    {/each}
    {#if busy}<li class="assistant muted">Thinking…</li>{/if}
  </ol>

  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <form class="ask" onsubmit={(e) => (e.preventDefault(), send())}>
    <label class="sr-only" for="tutor-ask">Ask the tutor</label>
    <textarea
      id="tutor-ask"
      bind:this={input}
      bind:value={draft}
      rows="2"
      maxlength="2000"
      placeholder="Ask about your material…"
      {onkeydown}></textarea>
    <button type="submit" class="primary" disabled={busy || !draft.trim()}>Send</button>
  </form>
  <div class="row small">
    <label class="focus">
      Focus on
      <select bind:value={focusPage}>
        <option value="">Pages that fit the question</option>
        {#each material.data.pages as p (p.number)}<option value={p.number}>{p.label}</option>{/each}
      </select>
    </label>
    <span class="spacer"></span>
    {#if messages.length}
      <button class="link" onclick={() => onlessons(lessonsGoal())}>Turn this into lessons</button>
      <button class="link" onclick={() => ((messages = []), (error = ""))}>New conversation</button>
    {/if}
  </div>
  <p class="muted small">
    Sends the text of the pages that fit your question and the picture captions (not the files) to the AI service,
    which keeps nothing. Each message uses one of your plan's AI messages. AI can make mistakes. {MEDICAL_SHORT}
  </p>
  {#if medical}
    <details class="small muted"><summary>Medical disclaimer</summary><p>{MEDICAL_DISCLAIMER}</p></details>
  {/if}
</section>

<style>
  .tutor { display: flex; flex-direction: column; gap: 0.6rem; }
  .intro p { margin: 0 0 0.5rem; }
  .starters { display: flex; flex-wrap: wrap; gap: 0.4rem; }
  .starters button { text-align: start; }
  .messages { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .messages li { padding: 0.5rem 0.75rem; border-radius: 10px; overflow-wrap: anywhere; }
  .messages p { margin: 0 0 0.4rem; white-space: pre-wrap; unicode-bidi: plaintext; }
  .messages p:last-child { margin-bottom: 0; }
  .user { background: var(--surface-2); align-self: flex-end; max-width: 85%; }
  .assistant { border: 1px solid var(--border); background: var(--surface); max-width: 100%; }
  figure { margin: 0.4rem 0; display: flex; flex-direction: column; align-items: center; gap: 0.25rem; }
  figure img { max-width: 100%; max-height: 40vh; border-radius: 6px; object-fit: contain; }
  figcaption { font-size: 0.85rem; text-align: center; }
  .ask { display: flex; gap: 0.5rem; align-items: stretch; }
  .ask textarea { flex: 1; }
  .small { font-size: 0.85rem; margin: 0; }
  .focus { display: flex; align-items: center; gap: 0.4rem; }
  .focus select { width: auto; max-width: 14rem; }
</style>
