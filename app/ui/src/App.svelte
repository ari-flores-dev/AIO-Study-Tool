<script lang="ts">
  import { api, errorText, type AppInfo } from "./lib/api";
  import Courses from "./lib/Courses.svelte";
  import CourseView from "./lib/CourseView.svelte";
  import DeckList from "./lib/DeckList.svelte";
  import DeckView from "./lib/DeckView.svelte";
  import Import from "./lib/Import.svelte";
  import LessonPlayer from "./lib/LessonPlayer.svelte";
  import Materials from "./lib/Materials.svelte";
  import MaterialView from "./lib/MaterialView.svelte";
  import ModeSession from "./lib/ModeSession.svelte";
  import Review from "./lib/Review.svelte";
  import Settings from "./lib/Settings.svelte";
  import Stats from "./lib/Stats.svelte";
  import Study from "./lib/Study.svelte";
  import type { Mode, Unit } from "./lib/api";

  type View =
    | { name: "decks" }
    | { name: "deck"; id: string }
    | { name: "study"; deckId: string | null; from: View }
    | { name: "settings" }
    | { name: "stats"; deckId: string | null; deckName: string | null; from: View }
    | { name: "mode"; deckId: string; deckName: string; mode: Mode; from: View }
    | { name: "import" }
    | { name: "review"; jobId: string }
    | { name: "materials" }
    | { name: "material"; id: string; tab: "tutor" | "lessons" | "pictures" }
    | { name: "courses" }
    | { name: "course"; id: string }
    | { name: "lesson"; unit: Unit; lessonId: string; materialId: string | null; courseId?: string };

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

  // Phones have a system back button (Android) or swipe (iOS webview history). Keep one
  // history entry pushed while away from the deck list, and treat "back" as going up a level.
  let historyEntry = false;
  $effect(() => {
    if (view.name !== "decks" && !historyEntry) {
      history.pushState({ aio: true }, "");
      historyEntry = true;
    }
  });
  function parentOf(v: View): View {
    switch (v.name) {
      case "study":
      case "stats":
      case "mode":
        return v.from;
      case "review":
        return { name: "import" };
      case "material":
        return { name: "materials" };
      case "course":
        return { name: "courses" };
      case "lesson":
        if (v.courseId) return { name: "course", id: v.courseId };
        return v.materialId ? { name: "material", id: v.materialId, tab: "lessons" } : { name: "materials" };
      default:
        return { name: "decks" };
    }
  }
  function onpopstate() {
    historyEntry = false;
    // A dialog that's open handles back itself by closing.
    if (view.name !== "decks") view = parentOf(view);
  }

  const tabs = [
    { name: "decks", label: "Decks", go: (): View => ({ name: "decks" }) },
    { name: "courses", label: "Learn", go: (): View => ({ name: "courses" }) },
    { name: "materials", label: "Tutor", go: (): View => ({ name: "materials" }) },
    { name: "import", label: "Import", go: (): View => ({ name: "import" }) },
    { name: "stats", label: "Stats", go: (): View => ({ name: "stats", deckId: null, deckName: null, from: view }) },
    { name: "settings", label: "Settings", go: (): View => ({ name: "settings" }) },
  ] as const;
  function current(tab: string) {
    if (tab === "decks") return view.name === "decks" || view.name === "deck";
    if (tab === "import") return view.name === "import" || view.name === "review";
    if (tab === "courses") return view.name === "courses" || view.name === "course" || (view.name === "lesson" && !!view.courseId);
    if (tab === "materials") return view.name === "materials" || view.name === "material" || (view.name === "lesson" && !view.courseId);
    if (tab === "stats") return view.name === "stats" && view.deckId === null;
    return view.name === tab;
  }

  async function openCourseLesson(courseId: string, unitId: string, lessonId: string) {
    try {
      const unit = await api.getUnit(unitId);
      view = { name: "lesson", unit, lessonId, materialId: null, courseId };
    } catch (e) {
      error = errorText(e);
    }
  }

  async function answerCrashQuestion(enabled: boolean) {
    await api.setCrashReports(enabled);
    await loadInfo();
  }
</script>

<svelte:window {onpopstate} />

<header class="bar" class:focus={view.name === "study" || view.name === "mode" || view.name === "lesson"}>
  <button class="link brand" onclick={() => (view = { name: "decks" })}>AIO Study Tool</button>
  <span class="spacer"></span>
  <nav class="tabs" aria-label="Main">
    {#each tabs as t (t.name)}
      <button
        class="link tab"
        class:desk-hidden={t.name === "decks"}
        aria-current={current(t.name) ? "page" : undefined}
        onclick={() => (view = t.go())}>{t.label}</button>
    {/each}
  </nav>
</header>

<main>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if view.name === "decks"}
    <DeckList
      onopen={(id) => (view = { name: "deck", id })}
      onstudy={(deckId) => (view = { name: "study", deckId, from: { name: "decks" } })}
      onimport={() => (view = { name: "import" })} />
  {:else if view.name === "deck"}
    {@const here = view}
    {#key here.id}
      <DeckView
        deckId={here.id}
        onback={() => (view = { name: "decks" })}
        onstudy={(deckId) => (view = { name: "study", deckId, from: here })}
        onmode={(mode, deckName) => (view = { name: "mode", deckId: here.id, deckName, mode, from: here })}
        onstats={(deckName) => (view = { name: "stats", deckId: here.id, deckName, from: here })} />
    {/key}
  {:else if view.name === "study"}
    {@const from = view.from}
    <Study deckId={view.deckId} onexit={() => (view = from)} />
  {:else if view.name === "stats"}
    {@const from = view.from}
    {#key view.deckId}
      <Stats deckId={view.deckId} deckName={view.deckName} onback={() => (view = from)} />
    {/key}
  {:else if view.name === "mode"}
    {@const from = view.from}
    {#key view}
      <ModeSession deckId={view.deckId} deckName={view.deckName} mode={view.mode} onexit={() => (view = from)} />
    {/key}
  {:else if view.name === "import"}
    <Import onreview={(jobId) => (view = { name: "review", jobId })} ondecks={() => (view = { name: "decks" })} />
  {:else if view.name === "review"}
    {#key view.jobId}
      <Review
        jobId={view.jobId}
        ondone={(id) => (view = { name: "deck", id })}
        onstudy={(id) => (view = { name: "material", id, tab: "tutor" })}
        onback={() => (view = { name: "import" })} />
    {/key}
  {:else if view.name === "courses"}
    <Courses
      onopen={(id) => (view = { name: "course", id })}
      oncontinue={openCourseLesson} />
  {:else if view.name === "course"}
    {@const id = view.id}
    {#key id}
      <CourseView
        {id}
        onback={() => (view = { name: "courses" })}
        onlesson={(unit, lessonId) => (view = { name: "lesson", unit, lessonId, materialId: null, courseId: id })} />
    {/key}
  {:else if view.name === "materials"}
    <Materials
      onopen={(id) => (view = { name: "material", id, tab: "tutor" })}
      onimport={() => (view = { name: "import" })} />
  {:else if view.name === "material"}
    {#key view.id}
      <MaterialView
        id={view.id}
        tab={view.tab}
        onback={() => (view = { name: "materials" })}
        onlesson={(unit, lessonId) => (view = { name: "lesson", unit, lessonId, materialId: unit.material_id })} />
    {/key}
  {:else if view.name === "lesson"}
    {@const here = view}
    {#key here.lessonId}
      <LessonPlayer
        unit={here.unit}
        lessonId={here.lessonId}
        courseId={here.courseId ?? null}
        onexit={() => (view = parentOf(here))} />
    {/key}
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
  .bar { padding-top: max(0.5rem, env(safe-area-inset-top)); padding-left: max(1rem, env(safe-area-inset-left)); padding-right: max(1rem, env(safe-area-inset-right)); }
  .brand { font-weight: 700; font-size: 1.05rem; color: var(--text); }
  .tabs { display: flex; gap: 0.25rem; }
  .tab { min-height: 2.75rem; padding: 0.25rem 0.6rem; }
  .tab[aria-current="page"] { font-weight: 600; }
  .desk-hidden { display: none; }
  main {
    padding: 1rem max(1rem, env(safe-area-inset-right)) max(1rem, env(safe-area-inset-bottom)) max(1rem, env(safe-area-inset-left));
    max-width: 64rem;
    margin: 0 auto;
  }

  /* Phones: the main sections move to a tab bar at the bottom, within thumb reach. */
  @media (max-width: 40rem) {
    .tabs {
      position: fixed;
      left: 0;
      right: 0;
      bottom: 0;
      z-index: 5;
      justify-content: space-around;
      background: var(--surface);
      border-top: 1px solid var(--border);
      padding: 0.25rem max(0.5rem, env(safe-area-inset-right)) max(0.25rem, env(safe-area-inset-bottom)) max(0.5rem, env(safe-area-inset-left));
    }
    .tab { flex: 1; min-height: 3rem; color: var(--muted); border-radius: 8px; }
    .tab[aria-current="page"] { color: var(--accent); background: var(--surface-2); }
    .desk-hidden { display: inline-block; }
    main { padding-bottom: calc(4.5rem + env(safe-area-inset-bottom)); }
    /* While studying, the screen is the card; Back leaves. */
    .focus .tabs { display: none; }
    .focus + main { padding-bottom: 0; }
  }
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
