<script lang="ts">
  import { untrack } from "svelte";
  import type { LessonState, Side, Unit } from "./api";
  import { textLang } from "./format";
  import SideView from "./SideView.svelte";

  // Questions drawn from a course's lessons, two ways:
  // - "place": a placement test. Unit by unit along the path, a few questions each; the
  //   test stops at the first unit the learner doesn't know, and every unit before it
  //   is passed for them (onplace).
  // - "review": endless practice on the lessons already done (in one unit, or all).
  //   Questions keep coming, missed ones come back soon, until the learner stops.
  let {
    mode,
    units,
    states,
    unitId = null,
    onplace,
    onexit,
  }: {
    mode: "place" | "review";
    units: Unit[];
    states: LessonState[][];
    unitId?: string | null;
    onplace?: (unitIds: string[]) => void;
    onexit: () => void;
  } = $props();

  /** Questions asked per unit in the placement test, and how many must be right. */
  const PER_UNIT = 4;
  const TO_PASS = 3;

  type Q = { prompt: Side; options: string[]; answer: number; explanation: string; unit: Unit };

  function shuffle<T>(xs: T[]): T[] {
    const a = [...xs];
    for (let i = a.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [a[i], a[j]] = [a[j]!, a[i]!];
    }
    return a;
  }
  /** The unit's questions (only from done lessons when `doneOnly`), options shuffled. */
  function questions(u: Unit, ui: number, doneOnly: boolean): Q[] {
    return u.lessons.flatMap((l, li) =>
      doneOnly && states[ui]?.[li] !== "done"
        ? []
        : l.steps.flatMap((s) => {
            if (s.kind !== "quiz") return [];
            const order = shuffle(s.options.map((_, i) => i));
            return [{
              prompt: s.prompt,
              options: order.map((i) => s.options[i]!),
              answer: order.indexOf(s.answer),
              explanation: s.explanation,
              unit: u,
            }];
          }),
    );
  }

  // Placement: units from the first one not fully passed.
  const placeUnits = untrack(() => {
    const first = states.findIndex((st) => st.some((s) => s !== "done"));
    return first < 0 ? [] : units.map((u, i) => ({ u, i })).slice(first).filter(({ u, i }) => questions(u, i, false).length);
  });
  let unitAt = $state(0);
  let unitRight = $state(0);
  let unitAsked = $state(0);
  let passed: string[] = $state([]);

  // Review: everything done in scope.
  const reviewPool = untrack(() =>
    units.flatMap((u, i) => (unitId && u.id !== unitId ? [] : questions(u, i, true))),
  );

  function firstQueue(): Q[] {
    if (mode === "review") return shuffle(reviewPool);
    const p = placeUnits[0];
    return p ? shuffle(questions(p.u, p.i, false)).slice(0, PER_UNIT) : [];
  }
  let queue: Q[] = $state(untrack(firstQueue));
  let q = $derived(queue[0] ?? null);
  let picked = $state<number | null>(null);
  let right = $state(0);
  let asked = $state(0);
  let ended = $state(untrack(() => queue.length === 0));

  function choose(i: number) {
    if (picked !== null || !q) return;
    picked = i;
    asked += 1;
    unitAsked += 1;
    if (i === q.answer) {
      right += 1;
      unitRight += 1;
    }
  }

  function next() {
    if (!q || picked === null) return;
    const wasRight = picked === q.answer;
    const rest = queue.slice(1);
    picked = null;
    if (mode === "review") {
      // A missed question comes back a few questions later; an empty queue starts over.
      if (!wasRight) rest.splice(Math.min(3, rest.length), 0, q);
      queue = rest.length ? rest : shuffle(reviewPool);
      return;
    }
    if (rest.length) {
      queue = rest;
      return;
    }
    // End of a unit in the placement test.
    if (unitRight < Math.min(TO_PASS, unitAsked)) return end();
    const cur = placeUnits[unitAt];
    if (!cur) return end();
    passed = [...passed, cur.u.id];
    unitAt += 1;
    unitRight = 0;
    unitAsked = 0;
    const p = placeUnits[unitAt];
    if (!p) return end();
    queue = shuffle(questions(p.u, p.i, false)).slice(0, PER_UNIT);
  }
  function end() {
    ended = true;
    queue = [];
  }

  let placedInto = $derived(placeUnits[passed.length]?.u.title ?? null);
  let current = $derived(mode === "place" ? placeUnits[unitAt]?.u : null);

  function onkeydown(e: KeyboardEvent) {
    if (ended || !q) return;
    if (/^[1-6]$/.test(e.key)) choose(Number(e.key) - 1);
    else if ((e.key === "Enter" || e.key === "ArrowRight") && picked !== null) {
      next();
      e.preventDefault();
    }
  }
</script>

<svelte:window {onkeydown} />

<section class="quiz" aria-labelledby="quiz-title">
  <div class="row">
    <h2 id="quiz-title">{mode === "place" ? "Placement test" : unitId ? `Review: ${units.find((u) => u.id === unitId)?.title ?? ""}` : "Review"}</h2>
    <span class="spacer"></span>
    {#if !ended}
      <span class="muted small">{right} / {asked} right</span>
      <button class="link" onclick={end}>{mode === "place" ? "Stop here" : "Stop"}</button>
    {/if}
  </div>

  {#if ended}
    <div class="card screen done">
      {#if mode === "review"}
        {#if asked}
          <p class="score">{right} of {asked} right</p>
          <p class="muted">Review as often as you like. It doesn't change your progress.</p>
        {:else}
          <p>Nothing to review yet. Finish a lesson first.</p>
        {/if}
        <div class="row"><span class="spacer"></span><button class="primary" onclick={onexit}>Back to the course</button></div>
      {:else if placeUnits.length === 0}
        <p>You've already passed every lesson in this course.</p>
        <div class="row"><span class="spacer"></span><button class="primary" onclick={onexit}>Back to the course</button></div>
      {:else}
        {#if passed.length === 0}
          <p>Best to start at the beginning: {placeUnits[0]?.u.title}.</p>
        {:else if placedInto}
          <p class="score">Start at {placedInto}</p>
          <p class="muted">{passed.length} unit{passed.length === 1 ? "" : "s"} before it will be marked as passed. You can still open and review them any time.</p>
        {:else}
          <p class="score">You tested out of the whole course</p>
          <p class="muted">Every lesson will be marked as passed. Review keeps it fresh.</p>
        {/if}
        <div class="row">
          <button onclick={onexit}>Cancel</button>
          <span class="spacer"></span>
          {#if passed.length}
            <button class="primary" onclick={() => onplace?.(passed)}>Place me here</button>
          {:else}
            <button class="primary" onclick={onexit}>Back to the course</button>
          {/if}
        </div>
      {/if}
    </div>
  {:else if q}
    <div class="card screen">
      <p class="muted small">
        {#if current}{current.title} · question {unitAsked + (picked === null ? 1 : 0)}{:else}{q.unit.title}{/if}
      </p>
      <SideView side={q.prompt} label="Question" language={q.unit.language} />
      <div class="options" role="group" aria-label="Options">
        {#each q.options as o, i (i)}
          <button
            class="option"
            class:right={picked !== null && i === q.answer}
            class:wrong={picked === i && i !== q.answer}
            disabled={picked !== null}
            onclick={() => choose(i)}
            dir="auto"
            lang={textLang(o, q.unit.language)}><kbd>{i + 1}</kbd> {o}</button>
        {/each}
      </div>
      {#if picked !== null}
        <p class="feedback" class:good={picked === q.answer} role="status">
          <strong>{picked === q.answer ? "Right!" : `Not quite. The answer is “${q.options[q.answer]}”.`}</strong>
          {#if q.explanation}<br />{q.explanation}{/if}
        </p>
        <div class="row"><span class="spacer"></span><button class="primary" onclick={next}>Continue</button></div>
      {/if}
    </div>
  {/if}
</section>

<style>
  .quiz { display: flex; flex-direction: column; gap: 0.75rem; }
  h2 { margin: 0; }
  .small { font-size: 0.85rem; margin: 0; }
  .screen { display: flex; flex-direction: column; gap: 0.75rem; }
  .options { display: flex; flex-direction: column; gap: 0.5rem; }
  .option { text-align: start; padding: 0.7rem 0.9rem; }
  .option:disabled { opacity: 1; }
  .option.right { border-color: var(--good); outline: 2px solid var(--good); }
  .option.wrong { border-color: var(--again); outline: 2px solid var(--again); }
  kbd { font-size: 0.75rem; color: var(--muted); border: 1px solid var(--border); border-radius: 4px; padding: 0 0.3rem; margin-inline-end: 0.3rem; }
  .feedback { margin: 0; padding: 0.6rem 0.8rem; border-radius: 8px; background: var(--surface-2); border-inline-start: 4px solid var(--again); }
  .feedback.good { border-inline-start-color: var(--good); }
  .done { text-align: center; }
  .done p { margin: 0; }
  .score { font-size: 1.3rem; font-weight: 600; }
</style>
