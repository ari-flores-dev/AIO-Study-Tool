<script lang="ts">
  import { untrack } from "svelte";
  import { api, errorText, isMedical, MEDICAL_DISCLAIMER, MEDICAL_SHORT, mediaUrl, type ImportTarget, type Unit } from "./api";
  import { textLang } from "./format";
  import SaveToDeck from "./SaveToDeck.svelte";
  import SideView from "./SideView.svelte";

  // One lesson, a screen at a time: slides to read, flashcards to flip, and questions to
  // answer. At the end the score is saved with XP, and the lesson's cards go to a deck: the
  // course's deck on its own when the lesson is part of a course, or one the learner picks.
  let {
    unit: start,
    lessonId,
    courseId = null,
    onexit,
  }: { unit: Unit; lessonId: string; courseId?: string | null; onexit: (unit: Unit) => void } = $props();

  let unit = $state(untrack(() => structuredClone($state.snapshot(start)) as Unit));
  let lesson = $derived(unit.lessons.find((l) => l.id === lessonId) ?? null);
  let index = $state(-1); // -1: the lesson's intro
  let step = $derived(lesson && index >= 0 ? (lesson.steps[index] ?? null) : null);
  let flipped = $state(false);
  let picked = $state<number | null>(null);
  let right = $state(0);
  let asked = $state(0);
  let finished = $state(false);
  let saving = $state(false);
  let saved = $state("");
  let error = $state("");
  let earned = $state("");

  let cardCount = $derived(lesson ? lesson.steps.filter((s) => s.kind === "card").length : 0);
  let medical = $derived(isMedical(unit.subject));
  // Starter lessons and lessons made from a deck aren't AI-made.
  let aiNote = $derived(
    unit.material_id
      ? "AI-made from your material, so check anything that looks off."
      : unit.id.startsWith("starter-") || unit.deck_id
        ? ""
        : "AI-made, so check anything that looks off.",
  );

  function next() {
    if (!lesson) return;
    flipped = false;
    picked = null;
    if (index + 1 >= lesson.steps.length) finish();
    else index += 1;
  }
  function choose(i: number) {
    if (picked !== null || step?.kind !== "quiz") return;
    picked = i;
    asked += 1;
    if (i === step.answer) right += 1;
  }
  async function finish() {
    finished = true;
    earned = "";
    try {
      const r = await api.completeLesson(unit.id, lessonId, asked ? right / asked : null, courseId);
      unit = r.unit;
      const streak = r.progress.streak;
      earned = `+${r.xp} XP · ${streak} day${streak === 1 ? "" : "s"} in a row`;
      if (r.cards_added)
        saved = `${r.cards_added} card${r.cards_added === 1 ? "" : "s"} added to your course deck for spaced repetition.`;
    } catch (e) {
      error = errorText(e);
    }
  }
  async function saveCards(target: ImportTarget, noteTypeId: string) {
    const r = await api.saveLessonCards(unit.id, lessonId, target, noteTypeId);
    saved = `${r.notes} card${r.notes === 1 ? "" : "s"} added to your deck. They'll come up in spaced repetition.`;
    saving = false;
  }

  function onkeydown(e: KeyboardEvent) {
    if (finished || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === "Enter" || e.key === "ArrowRight") {
      if (step?.kind === "card" && !flipped) flipped = true;
      else if (step?.kind === "quiz" && picked === null) return;
      else next();
      e.preventDefault();
    } else if (e.key === " " && step?.kind === "card") {
      flipped = !flipped;
      e.preventDefault();
    } else if (step?.kind === "quiz" && /^[1-6]$/.test(e.key)) {
      choose(Number(e.key) - 1);
    }
  }

  /** Lines of a slide; "- " lines become bullets. */
  function lines(text: string) {
    return text.split("\n").map((l) => l.trim()).filter(Boolean);
  }
</script>

<svelte:window {onkeydown} />

<section class="player" aria-labelledby="lesson-title">
  <div class="row">
    <button class="link" onclick={() => onexit(unit)}>← {unit.title}</button>
    <span class="spacer"></span>
    {#if lesson && index >= 0 && !finished}
      <span class="muted small">{index + 1} / {lesson.steps.length}</span>
    {/if}
  </div>
  {#if lesson && !finished}
    <div class="bar" role="progressbar" aria-label="Lesson progress" aria-valuemin={0} aria-valuemax={lesson.steps.length} aria-valuenow={Math.max(0, index)}>
      <div style:width="{(Math.max(0, index) / lesson.steps.length) * 100}%"></div>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if !lesson}
    <p class="error">This lesson wasn't found.</p>
  {:else if finished}
    <div class="card screen done">
      <h1 id="lesson-title">Lesson done</h1>
      <p>{lesson.title}</p>
      {#if asked}
        <p class="score">{right} of {asked} questions right</p>
      {/if}
      {#if earned}<p class="xp" aria-live="polite">{earned}</p>{/if}
      {#if cardCount && !saved && !courseId}
        {#if saving}
          <SaveToDeck
            label="Keep this lesson's {cardCount} card{cardCount === 1 ? '' : 's'} in"
            suggestedName={unit.title}
            onsave={saveCards}
            oncancel={() => (saving = false)} />
        {:else}
          <button onclick={() => (saving = true)}>Save {cardCount} card{cardCount === 1 ? "" : "s"} to a deck</button>
        {/if}
      {/if}
      {#if saved}<p class="muted" aria-live="polite">{saved}</p>{/if}
      <div class="row">
        <button onclick={() => ((finished = false), (index = 0), (right = 0), (asked = 0), (saved = ""))}>Do it again</button>
        <span class="spacer"></span>
        <button class="primary" onclick={() => onexit(unit)}>{courseId ? "Back to the course" : "Back to lessons"}</button>
      </div>
    </div>
  {:else if index < 0}
    <div class="card screen">
      <h1 id="lesson-title">{lesson.title}</h1>
      {#if lesson.objectives.length}
        <p class="muted">You'll be able to:</p>
        <ul>{#each lesson.objectives as o (o)}<li>{o}</li>{/each}</ul>
      {/if}
      <p class="muted small">{lesson.steps.length} steps. {aiNote} {medical ? MEDICAL_SHORT : ""}</p>
      {#if medical}<details class="small muted"><summary>Medical disclaimer</summary><p>{MEDICAL_DISCLAIMER}</p></details>{/if}
      <div class="row"><span class="spacer"></span><button class="primary" onclick={() => (index = 0)}>Start</button></div>
    </div>
  {:else if step}
    {#key index}
      <div class="card screen">
        {#if step.kind === "teach"}
          <h1 id="lesson-title" dir="auto">{step.title || lesson.title}</h1>
          {#each step.body as b, i (i)}
            {#if b.kind === "text"}
              {@const ls = lines(b.text)}
              <div class="slide" dir="auto" lang={textLang(b.text, unit.language)}>
                {#each ls as l, k (k)}
                  {#if l.startsWith("- ") || l.startsWith("• ")}
                    <p class="bullet">{l.slice(2)}</p>
                  {:else}
                    <p>{l}</p>
                  {/if}
                {/each}
              </div>
            {:else if b.kind === "image"}
              <figure>
                <img src={mediaUrl(b.media)} alt={b.alt ?? ""} />
                {#if b.alt}<figcaption class="muted">{b.alt}</figcaption>{/if}
              </figure>
            {/if}
          {/each}
          <div class="row"><span class="spacer"></span><button class="primary" onclick={next}>Continue</button></div>
        {:else if step.kind === "card"}
          <h1 id="lesson-title" class="sr-only">Flashcard</h1>
          <p class="muted small">Flashcard</p>
          <button class="flip" onclick={() => (flipped = !flipped)} aria-label={flipped ? "Show the front" : "Show the answer"}>
            <SideView side={step.front} label="Front" language={unit.language} />
            {#if flipped}
              <hr />
              <SideView side={step.back} label="Back" language={unit.language} />
            {:else}
              <span class="muted small">Tap or press Space to see the answer</span>
            {/if}
          </button>
          <div class="row"><span class="spacer"></span><button class="primary" onclick={next} disabled={!flipped}>Continue</button></div>
        {:else}
          <h1 id="lesson-title" class="sr-only">Question</h1>
          <SideView side={step.prompt} label="Question" language={unit.language} />
          <div class="options" role="group" aria-label="Options">
            {#each step.options as o, i (i)}
              <button
                class="option"
                class:right={picked !== null && i === step.answer}
                class:wrong={picked === i && i !== step.answer}
                disabled={picked !== null}
                onclick={() => choose(i)}
                dir="auto"
                lang={textLang(o, unit.language)}><kbd>{i + 1}</kbd> {o}</button>
            {/each}
          </div>
          {#if picked !== null}
            <p class="feedback" class:good={picked === step.answer} role="status">
              <strong>{picked === step.answer ? "Right!" : `Not quite. The answer is “${step.options[step.answer]}”.`}</strong>
              {#if step.explanation}<br />{step.explanation}{/if}
            </p>
            <div class="row"><span class="spacer"></span><button class="primary" onclick={next}>Continue</button></div>
          {/if}
        {/if}
      </div>
    {/key}
  {/if}
</section>

<style>
  .player { display: flex; flex-direction: column; gap: 0.75rem; max-width: 44rem; margin: 0 auto; }
  .small { font-size: 0.85rem; margin: 0; }
  .bar { height: 0.5rem; border-radius: 999px; background: var(--surface-2); overflow: hidden; }
  .bar div { height: 100%; background: var(--good); transition: width 0.2s; }
  .screen { display: flex; flex-direction: column; gap: 0.75rem; }
  .slide p { margin: 0 0 0.4rem; font-size: 1.1rem; white-space: pre-wrap; unicode-bidi: plaintext; }
  .slide .bullet { padding-inline-start: 1.1rem; position: relative; }
  .slide .bullet::before { content: "•"; position: absolute; inset-inline-start: 0.2rem; }
  figure { margin: 0; display: flex; flex-direction: column; align-items: center; gap: 0.3rem; }
  figure img { max-width: 100%; max-height: 50vh; border-radius: 8px; object-fit: contain; }
  figcaption { font-size: 0.9rem; text-align: center; }
  .flip { display: flex; flex-direction: column; gap: 0.75rem; align-items: center; padding: 1.25rem; min-height: 12rem; justify-content: center; background: var(--surface); }
  .flip hr { width: 100%; border: none; border-top: 1px solid var(--border); margin: 0; }
  .options { display: flex; flex-direction: column; gap: 0.5rem; }
  .option { text-align: start; padding: 0.7rem 0.9rem; }
  .option:disabled { opacity: 1; }
  .option.right { border-color: var(--good); outline: 2px solid var(--good); }
  .option.wrong { border-color: var(--again); outline: 2px solid var(--again); }
  kbd { font-size: 0.75rem; color: var(--muted); border: 1px solid var(--border); border-radius: 4px; padding: 0 0.3rem; margin-inline-end: 0.3rem; }
  .feedback { margin: 0; padding: 0.6rem 0.8rem; border-radius: 8px; background: var(--surface-2); border-inline-start: 4px solid var(--again); }
  .feedback.good { border-inline-start-color: var(--good); }
  .done { align-items: stretch; text-align: center; }
  .score { font-size: 1.3rem; font-weight: 600; }
  .xp { font-weight: 600; color: var(--good); }
</style>
