<script lang="ts">
  import {
    api,
    errorText,
    isMedical,
    MEDICAL_DISCLAIMER,
    MEDICAL_SHORT,
    type CourseView,
    type DeckSummary,
    type Unit,
  } from "./api";
  import CourseQuiz from "./CourseQuiz.svelte";

  // One course as a path: units in order, each a row of lessons that open one after the
  // other. Units can be added from a deck, from Tutor material, or planned by the AI.
  let {
    id,
    onback,
    onlesson,
  }: { id: string; onback: () => void; onlesson: (unit: Unit, lessonId: string) => void } = $props();

  let view = $state<CourseView | null>(null);
  let error = $state("");
  let busy = $state(false);
  let adding: "" | "deck" | "tutor" | "ai" = $state("");
  let decks: DeckSummary[] = $state([]);
  let tutorUnits: Unit[] = $state([]);
  let pick = $state("");
  let topic = $state("");
  let lessons = $state(3);
  let renaming = $state(false);
  let newTitle = $state("");
  let confirmDelete = $state(false);
  let quiz: { mode: "place" | "review"; unitId: string | null } | null = $state(null);

  async function run(f: () => Promise<CourseView | void>) {
    busy = true;
    error = "";
    try {
      const v = await f();
      if (v) view = v;
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
  run(() => api.getCourse(id));

  let medical = $derived(view ? isMedical(view.course.subject) : false);
  let gated = $derived(medical && view !== null && !view.medical_ok);
  let starterUnit = (u: Unit) => u.id.startsWith("starter-");
  let anyDone = $derived(view ? view.states.some((st) => st.includes("done")) : false);
  let allDone = $derived(view ? view.states.every((st) => st.every((s) => s === "done")) : true);

  async function open(kind: "deck" | "tutor" | "ai") {
    adding = kind;
    pick = "";
    try {
      if (kind === "deck") decks = await api.listDecks();
      if (kind === "tutor") {
        const have = new Set(view?.course.units ?? []);
        tutorUnits = (await api.listUnits(null)).filter((u) => u.material_id && !have.has(u.id));
      }
    } catch (e) {
      error = errorText(e);
    }
  }
  function addUnit(e: SubmitEvent) {
    e.preventDefault();
    const kind = adding;
    run(async () => {
      let v: CourseView;
      if (kind === "deck") v = await api.courseUnitFromDeck(id, pick);
      else if (kind === "tutor") v = await api.courseAddUnit(id, pick);
      else v = await api.courseUnitFromTopic(id, topic, lessons);
      adding = "";
      topic = "";
      return v;
    });
  }
  function rename(e: SubmitEvent) {
    e.preventDefault();
    run(async () => {
      const v = await api.renameCourse(id, newTitle);
      renaming = false;
      return v;
    });
  }
  async function remove() {
    await run(() => api.deleteCourse(id));
    if (!error) onback();
  }
  const pct = (s: number | null) => (s === null ? "" : ` · best ${Math.round(s * 100)}%`);
</script>

<section class="course" aria-labelledby="course-title">
  <div class="row"><button class="link" onclick={onback}>← Learn</button></div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if view}
    {@const v = view}
    {#if renaming}
      <form class="row" onsubmit={rename}>
        <label class="sr-only" for="course-name">Course name</label>
        <input id="course-name" type="text" bind:value={newTitle} maxlength="200" required />
        <button class="primary" disabled={busy || !newTitle.trim()}>Save</button>
        <button type="button" onclick={() => (renaming = false)}>Cancel</button>
      </form>
    {:else}
      <div class="row">
        <h1 id="course-title">{v.course.title}</h1>
        <span class="spacer"></span>
        <button class="link" onclick={() => ((newTitle = v.course.title), (renaming = true))}>Rename</button>
        {#if confirmDelete}
          <span>Delete this course?</span>
          <button class="danger" disabled={busy} onclick={remove}>Delete</button>
          <button onclick={() => (confirmDelete = false)}>Keep</button>
        {:else}
          <button class="link danger" onclick={() => (confirmDelete = true)}>Delete</button>
        {/if}
      </div>
    {/if}
    {#if v.course.description}<p class="muted">{v.course.description}</p>{/if}
    {#if medical}<p class="muted small">{MEDICAL_SHORT}</p>{/if}
    {#if v.course.origin === "starter"}
      <p class="muted small">A free starter course. Finished lessons add their flashcards to your deck “{v.course.title}” for spaced repetition.</p>
    {/if}

    {#if gated}
      <div class="card" role="region" aria-labelledby="disclaimer-title">
        <h2 id="disclaimer-title">Before you start</h2>
        <p>{MEDICAL_DISCLAIMER}</p>
        <div class="row">
          <span class="spacer"></span>
          <button class="primary" onclick={() => run(async () => { await api.acceptMedicalDisclaimer(); return api.getCourse(id); })}>
            I understand
          </button>
        </div>
      </div>
    {:else if quiz}
      <CourseQuiz
        mode={quiz.mode}
        unitId={quiz.unitId}
        units={v.units}
        states={v.states}
        onplace={(ids) => run(async () => { const r = await api.placeInCourse(id, ids); quiz = null; return r; })}
        onexit={() => (quiz = null)} />
    {:else}
      {#if v.units.length > 0}
        <div class="row">
          {#if !allDone}
            <button onclick={() => (quiz = { mode: "place", unitId: null })}>Placement test</button>
          {/if}
          {#if anyDone}
            <button onclick={() => (quiz = { mode: "review", unitId: null })}>Review all</button>
          {/if}
          <span class="muted small">{allDone ? "Review past lessons as often as you like." : "Already know some of this? Take the placement test to skip ahead."}</span>
        </div>
      {/if}
      {#if v.units.length === 0}
        <p class="card">This course has no units yet. Add one below.</p>
      {/if}
      <ol class="path">
        {#each v.units as u, ui (u.id)}
          <li class="unit">
            <div class="row">
              <h2>{u.title}</h2>
              <span class="spacer"></span>
              {#if v.states[ui]?.includes("done")}
                <button class="link" onclick={() => (quiz = { mode: "review", unitId: u.id })}>Review</button>
              {/if}
              {#if !starterUnit(u)}
                <button class="link" aria-label="Move {u.title} up" disabled={busy || ui === 0} onclick={() => run(() => api.courseMoveUnit(id, u.id, true))}>↑</button>
                <button class="link" aria-label="Move {u.title} down" disabled={busy || ui === v.units.length - 1} onclick={() => run(() => api.courseMoveUnit(id, u.id, false))}>↓</button>
                <button class="link danger" disabled={busy} onclick={() => run(() => api.courseRemoveUnit(id, u.id))}>Remove</button>
              {/if}
            </div>
            {#if u.summary}<p class="muted small">{u.summary}</p>{/if}
            <ol class="lessons">
              {#each u.lessons as l, li (l.id)}
                {@const st = v.states[ui]?.[li] ?? "locked"}
                <li>
                  <button
                    class="lesson {st}"
                    class:primary={st === "next"}
                    disabled={st === "locked"}
                    onclick={() => onlesson(u, l.id)}>
                    <span class="dot" aria-hidden="true">{st === "done" ? "✓" : st === "next" ? "▶" : "🔒"}</span>
                    <span class="name">{l.title}</span>
                    <span class="sr-only">{st === "done" ? "done" : st === "next" ? "next lesson" : "locked"}</span>
                    {#if st === "done"}<span class="small">{pct(l.best_score)}</span>{/if}
                  </button>
                </li>
              {/each}
            </ol>
          </li>
        {/each}
      </ol>

      <h2>Add a unit</h2>
      {#if adding}
        <form class="card add" onsubmit={addUnit}>
          {#if adding === "deck"}
            <label>
              Deck
              <select bind:value={pick} required>
                <option value="" disabled>Choose a deck</option>
                {#each decks as d (d.deck.id)}<option value={d.deck.id}>{d.deck.name} ({d.total_cards})</option>{/each}
              </select>
            </label>
            <p class="muted small">Makes lessons of 8 cards each: the cards, then a question on each.</p>
          {:else if adding === "tutor"}
            {#if tutorUnits.length}
              <label>
                Lesson unit
                <select bind:value={pick} required>
                  <option value="" disabled>Choose a unit</option>
                  {#each tutorUnits as t (t.id)}<option value={t.id}>{t.title}</option>{/each}
                </select>
              </label>
            {:else}
              <p class="muted">No lesson units from Tutor material yet. Make some in the Tutor tab first.</p>
            {/if}
          {:else}
            <label>What should it teach? <input type="text" bind:value={topic} maxlength="200" placeholder="e.g. ordering food, or cardiac physiology" required /></label>
            <label>Lessons <input type="number" min="1" max="6" bind:value={lessons} /></label>
            <p class="muted small">The AI plans the lessons. Uses one of your plan's AI lessons. AI can make mistakes.{medical ? ` ${MEDICAL_SHORT}` : ""}</p>
          {/if}
          <div class="row">
            <span class="spacer"></span>
            <button type="button" onclick={() => (adding = "")}>Cancel</button>
            <button class="primary" disabled={busy || (adding === "ai" ? !topic.trim() : !pick)}>{busy ? "Adding…" : "Add unit"}</button>
          </div>
        </form>
      {:else}
        <div class="row">
          <button onclick={() => open("deck")}>From a deck</button>
          <button onclick={() => open("tutor")}>From Tutor material</button>
          <button onclick={() => open("ai")}>With AI</button>
        </div>
      {/if}
    {/if}
  {/if}
</section>

<style>
  .course { display: flex; flex-direction: column; gap: 0.75rem; max-width: 44rem; margin: 0 auto; }
  .course > p { margin: 0; }
  h1, h2 { margin: 0; }
  .small { font-size: 0.85rem; }
  .path { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 1.25rem; }
  .unit { display: flex; flex-direction: column; gap: 0.5rem; }
  .unit p { margin: 0; }
  .lessons { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; align-items: center; }
  .lessons li:nth-child(4n + 2) { transform: translateX(2.5rem); }
  .lessons li:nth-child(4n + 4) { transform: translateX(-2.5rem); }
  .lesson { display: flex; align-items: center; gap: 0.6rem; min-width: 14rem; border-radius: 999px; padding: 0.6rem 1rem; }
  .lesson.done { border-color: var(--good); }
  .dot { width: 1.6rem; height: 1.6rem; display: grid; place-items: center; border-radius: 50%; background: var(--surface-2); color: var(--text); font-size: 0.85rem; }
  .lesson.done .dot { background: var(--good); color: #fff; }
  .name { flex: 1; text-align: start; }
  .add { display: flex; flex-direction: column; gap: 0.6rem; }
  .add label { display: flex; flex-direction: column; gap: 0.25rem; }
  @media (prefers-reduced-motion: no-preference) {
    .lesson.next { animation: pulse 2s ease-in-out infinite; }
  }
  @keyframes pulse { 50% { box-shadow: 0 0 0 0.35rem color-mix(in srgb, var(--accent) 25%, transparent); } }
</style>
