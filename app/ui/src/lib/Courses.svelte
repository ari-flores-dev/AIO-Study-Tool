<script lang="ts">
  import {
    api,
    errorText,
    isMedical,
    LANGUAGES,
    SUBJECTS,
    type CoursesHome,
    type CourseSummary,
    type Language,
    type StarterSummary,
    type Subject,
  } from "./api";

  // The Learn tab: streak and XP, a Continue button, the learner's courses, and the free
  // starter courses to add.
  let {
    onopen,
    oncontinue,
  }: {
    onopen: (courseId: string) => void;
    oncontinue: (courseId: string, unitId: string, lessonId: string) => void;
  } = $props();

  let home = $state<CoursesHome | null>(null);
  let error = $state("");
  let busy = $state(false);
  let making = $state(false);
  let title = $state("");
  let subject: Subject = $state("language");
  let language: Language | "" = $state("");

  async function load() {
    try {
      home = await api.listCourses();
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  /** The course to continue: the first with a lesson left. Medical ones open on their page, for the disclaimer. */
  let next = $derived(home?.courses.find((c) => c.next) ?? null);
  function continueWith(c: CourseSummary) {
    if (!c.next || !home) return;
    const gated = isMedical(c.course.subject) && !home.medical_ok;
    if (gated) onopen(c.course.id);
    else oncontinue(c.course.id, c.next.unit_id, c.next.lesson_id);
  }

  async function add(s: StarterSummary) {
    busy = true;
    try {
      const c = await api.startStarter(s.key);
      onopen(c.id);
    } catch (e) {
      error = errorText(e);
      busy = false;
    }
  }
  async function create(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    try {
      const c = await api.createCourse(title, subject, subject === "language" && language ? language : null);
      onopen(c.id);
    } catch (err) {
      error = errorText(err);
      busy = false;
    }
  }
  async function repair() {
    if (!home) return;
    try {
      home.progress = await api.repairStreak();
    } catch (e) {
      error = errorText(e);
    }
  }

  let languages = $derived(home?.starters.filter((s) => s.subject === "language") ?? []);
  let premed = $derived(home?.starters.filter((s) => s.subject !== "language") ?? []);
  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
</script>

<section class="learn" aria-labelledby="learn-title">
  <h1 id="learn-title">Learn</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if home}
    <div class="card stats" aria-label="Your progress">
      <div><span class="big">{home.progress.streak}</span> <span class="muted">day streak</span></div>
      <div><span class="big">{home.progress.xp_today}</span> <span class="muted">XP today</span></div>
      <div><span class="big">{home.progress.xp_total}</span> <span class="muted">XP in all</span></div>
      {#if next?.next}
        <button class="primary go" onclick={() => continueWith(next)}>Continue: {next.next.title}</button>
      {/if}
    </div>
    {#if home.progress.can_repair}
      <p class="card repair" role="status">
        You missed yesterday. You can repair your streak once a week.
        <button onclick={repair}>Repair my streak</button>
      </p>
    {/if}

    {#if home.courses.length}
      <h2>Your courses</h2>
      <ul class="list">
        {#each home.courses as c (c.course.id)}
          <li>
            <button class="card item" onclick={() => onopen(c.course.id)}>
              <strong>{c.course.title}</strong>
              <span class="muted small">
                {c.done} of {plural(c.lessons, "lesson")} done{c.next ? ` · next: ${c.next.title}` : c.lessons ? " · finished!" : ""}
              </span>
              <span class="bar" aria-hidden="true"><span style:width="{c.lessons ? (c.done / c.lessons) * 100 : 0}%"></span></span>
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="muted">Pick a free starter course to begin. They work offline, no account needed.</p>
    {/if}

    {#if languages.length}
      <h2>Start a language</h2>
      <ul class="grid">
        {#each languages as s (s.key)}
          <li>
            <button class="card item" disabled={busy} onclick={() => add(s)}>
              <strong>{s.title}</strong>
              <span class="muted small">{s.description}</span>
              <span class="muted small">{plural(s.lessons, "lesson")}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if premed.length}
      <h2>Start a premed subject</h2>
      <ul class="grid">
        {#each premed as s (s.key)}
          <li>
            <button class="card item" disabled={busy} onclick={() => add(s)}>
              <strong>{s.title}</strong>
              <span class="muted small">{s.description}</span>
              <span class="muted small">{plural(s.lessons, "lesson")}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}

    <h2>Make your own course</h2>
    {#if making}
      <form class="card make" onsubmit={create}>
        <label>Name <input type="text" bind:value={title} required maxlength="200" /></label>
        <label>
          Subject
          <select bind:value={subject}>
            {#each SUBJECTS as s (s.value)}<option value={s.value}>{s.label}</option>{/each}
          </select>
        </label>
        {#if subject === "language"}
          <label>
            Language
            <select bind:value={language}>
              <option value="">Not set</option>
              {#each LANGUAGES as l (l.code)}<option value={l.code}>{l.name}</option>{/each}
            </select>
          </label>
        {/if}
        <p class="muted small">Then add units to it from your decks, from your Tutor material, or with AI.</p>
        <div class="row">
          <span class="spacer"></span>
          <button type="button" onclick={() => (making = false)}>Cancel</button>
          <button class="primary" disabled={busy || !title.trim()}>Create course</button>
        </div>
      </form>
    {:else}
      <button class="start" onclick={() => (making = true)}>New course</button>
    {/if}
  {/if}
</section>

<style>
  .learn { display: flex; flex-direction: column; gap: 0.75rem; }
  .learn > h2 { margin: 0.5rem 0 0; }
  .stats { display: flex; flex-wrap: wrap; gap: 1rem 1.5rem; align-items: center; }
  .big { font-size: 1.5rem; font-weight: 700; }
  .go { margin-inline-start: auto; }
  .repair { display: flex; flex-wrap: wrap; gap: 0.5rem; align-items: center; margin: 0; }
  .list, .grid { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.5rem; }
  .grid { grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr)); }
  .item { width: 100%; height: 100%; text-align: start; display: flex; flex-direction: column; gap: 0.25rem; }
  .small { font-size: 0.85rem; }
  .bar { display: block; height: 0.4rem; border-radius: 999px; background: var(--surface-2); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--good); }
  .make { display: flex; flex-direction: column; gap: 0.6rem; }
  .make label { display: flex; flex-direction: column; gap: 0.25rem; }
  .start { align-self: flex-start; }
</style>
