<script lang="ts" module>
  import type { ChatMessage } from "./api";
  // Conversations stay while the app is open (leaving for a lesson and coming back keeps
  // them); they're never saved to disk or sent anywhere but with the next question.
  const chats = new Map<string, ChatMessage[]>();
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import {
    api,
    errorText,
    LANGUAGES,
    SUBJECTS,
    type Figure,
    type Language,
    type Material,
    type Subject,
    type Unit,
  } from "./api";
  import Pictures from "./Pictures.svelte";
  import TutorChat from "./TutorChat.svelte";

  type Tab = "tutor" | "lessons" | "pictures";
  let {
    id,
    tab: startTab = "tutor",
    onback,
    onlesson,
  }: {
    id: string;
    tab?: Tab;
    onback: () => void;
    onlesson: (unit: Unit, lessonId: string) => void;
  } = $props();

  let tab = $state<Tab>(untrack(() => startTab));
  let material = $state<Material | null>(null);
  let figures: Figure[] = $state([]);
  let units: Unit[] = $state([]);
  let parts: number[][] = $state([]);
  let messages: ChatMessage[] = $state(untrack(() => chats.get(id) ?? []));
  $effect(() => {
    chats.set(id, $state.snapshot(messages) as ChatMessage[]);
  });
  let error = $state("");

  async function load() {
    try {
      const r = await api.getMaterial(id);
      material = r.material;
      figures = r.figures;
      [units, parts] = await Promise.all([api.listUnits(id), api.materialParts(id)]);
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  // ---- settings ----
  let editing = $state(false);
  let name = $state("");
  let subject = $state<Subject>("general");
  let language = $state<Language | "">("");
  let confirmDelete = $state(false);
  function edit() {
    if (!material) return;
    name = material.name;
    subject = material.subject;
    language = material.language ?? "";
    editing = true;
  }
  async function saveSettings(e: Event) {
    e.preventDefault();
    try {
      material = await api.updateMaterial(id, name, subject, language || null);
      editing = false;
    } catch (err) {
      error = errorText(err);
    }
  }
  async function remove() {
    try {
      await api.deleteMaterial(id);
      chats.delete(id);
      onback();
    } catch (e) {
      error = errorText(e);
    }
  }

  // ---- lessons ----
  let part = $state(0);
  let count = $state(3);
  let goal = $state("");
  let making = $state(false);
  let note = $state("");
  const partLabel = (nums: number[]) => {
    const labels = nums.map((n) => material?.data.pages.find((p) => p.number === n)?.label ?? `Page ${n}`);
    return labels.length > 1 ? `${labels[0]} to ${labels[labels.length - 1]}` : (labels[0] ?? "");
  };
  async function makeLessons(e: Event) {
    e.preventDefault();
    making = true;
    error = "";
    note = "Planning lessons… a local model can take a few minutes.";
    try {
      const u = await api.makeLessons(id, parts[part] ?? [], count, goal.trim() || null);
      units = [...units, u];
      goal = "";
      note = `“${u.title}” is ready with ${u.lessons.length} lesson${u.lessons.length === 1 ? "" : "s"}.`;
    } catch (err) {
      note = "";
      error = errorText(err);
    } finally {
      making = false;
    }
  }
  async function deleteUnit(u: Unit) {
    try {
      await api.deleteUnit(u.id);
      units = units.filter((x) => x.id !== u.id);
    } catch (e) {
      error = errorText(e);
    }
  }
  function toLessons(g: string) {
    goal = g;
    tab = "lessons";
  }
</script>

<section class="material" aria-labelledby="material-title">
  <div class="row">
    <button class="link" onclick={onback}>← Tutor</button>
    <span class="spacer"></span>
    {#if material && !editing}<button class="link" onclick={edit}>Settings</button>{/if}
  </div>
  <h1 id="material-title">{material?.name ?? ""}</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if editing}
    <form class="card settings" onsubmit={saveSettings}>
      <label>Name <input type="text" bind:value={name} maxlength="200" /></label>
      <label>
        Subject
        <select bind:value={subject}>
          {#each SUBJECTS as s (s.value)}<option value={s.value}>{s.label}</option>{/each}
        </select>
        <span class="muted small">Medical school keeps the tutor strictly to your material.</span>
      </label>
      <label>
        Language you're learning (if any)
        <select bind:value={language}>
          <option value="">None</option>
          {#each LANGUAGES as l (l.code)}<option value={l.code}>{l.name}</option>{/each}
        </select>
      </label>
      <div class="row">
        {#if confirmDelete}
          <span>Delete this material, its pictures and lessons? Cards in decks stay.</span>
          <button type="button" class="danger" onclick={remove}>Yes, delete</button>
          <button type="button" onclick={() => (confirmDelete = false)}>Keep it</button>
        {:else}
          <button type="button" class="danger" onclick={() => (confirmDelete = true)}>Delete…</button>
        {/if}
        <span class="spacer"></span>
        <button type="button" onclick={() => (editing = false)}>Cancel</button>
        <button type="submit" class="primary">Save</button>
      </div>
    </form>
  {/if}

  {#if material}
    <div class="tabs" role="tablist" aria-label="Ways to study">
      {#each [["tutor", "Tutor"], ["lessons", "Lessons"], ["pictures", `Pictures (${figures.length})`]] as [t, label] (t)}
        <button role="tab" class="tab" aria-selected={tab === t} onclick={() => (tab = t as Tab)}>{label}</button>
      {/each}
    </div>

    {#if tab === "tutor"}
      <TutorChat {material} {figures} bind:messages onlessons={toLessons} />
    {:else if tab === "pictures"}
      <Pictures {material} bind:figures />
    {:else}
      <div class="lessons">
        {#each units as u (u.id)}
          <div class="card unit">
            <div class="row">
              <h2>{u.title}</h2>
              <span class="spacer"></span>
              <span class="muted small">{u.lessons.filter((l) => l.completed_at).length} of {u.lessons.length} done</span>
              <button class="link danger small" onclick={() => deleteUnit(u)} aria-label="Delete {u.title}">Delete</button>
            </div>
            {#if u.summary}<p class="muted">{u.summary}</p>{/if}
            <ol class="path">
              {#each u.lessons as l, i (l.id)}
                <li>
                  <button class="step" class:done={l.completed_at} onclick={() => onlesson(u, l.id)}>
                    <span class="dot" aria-hidden="true">{l.completed_at ? "✓" : i + 1}</span>
                    <span class="grow">
                      {l.title}
                      <span class="muted small">
                        · {l.steps.length} step{l.steps.length === 1 ? "" : "s"}{l.best_score !== null ? ` · best ${Math.round(l.best_score * 100)}%` : ""}
                      </span>
                    </span>
                  </button>
                </li>
              {/each}
            </ol>
            {#if u.pages.length}<p class="muted small">From {u.pages.join(", ")}</p>{/if}
          </div>
        {/each}

        <form class="card make" onsubmit={makeLessons}>
          <h2>{units.length ? "Make more lessons" : "Make lessons from this material"}</h2>
          <p class="muted small">
            The tutor plans short lessons (slides, flashcards and quizzes) from these pages, with your pictures where
            they help. Uses one of your plan's AI lessons.
          </p>
          {#if parts.length > 1}
            <label>
              Pages
              <select bind:value={part}>
                {#each parts as p, i (i)}<option value={i}>{partLabel(p)}</option>{/each}
              </select>
              <span class="muted small">Long material is split into parts the AI can read at once.</span>
            </label>
          {/if}
          <label>
            Lessons
            <select bind:value={count}>
              {#each [1, 2, 3, 4, 5, 6] as n (n)}<option value={n}>{n}</option>{/each}
            </select>
          </label>
          <label>
            Your goal (optional)
            <input type="text" bind:value={goal} maxlength="300" placeholder="e.g. exam on chapter 3, or I'm a beginner" />
          </label>
          {#if parts.length === 0}<p class="muted">There's no text in this material to make lessons from.</p>{/if}
          <div class="row">
            <span class="muted small" aria-live="polite">{note}</span>
            <span class="spacer"></span>
            <button type="submit" class="primary" disabled={making || parts.length === 0}>
              {making ? "Making lessons…" : "Make lessons"}
            </button>
          </div>
        </form>
      </div>
    {/if}
  {/if}
</section>

<style>
  .material { display: flex; flex-direction: column; gap: 0.75rem; }
  h1 { margin: 0; overflow-wrap: anywhere; }
  h2 { margin: 0; font-size: 1.1rem; }
  .small { font-size: 0.85rem; }
  .settings, .make { display: flex; flex-direction: column; gap: 0.6rem; }
  .settings label, .make label { display: flex; flex-direction: column; gap: 0.2rem; }
  .make p { margin: 0; }
  .tabs { display: flex; gap: 0.25rem; border-bottom: 1px solid var(--border); }
  .tab { border: none; border-bottom: 3px solid transparent; border-radius: 0; background: none; }
  .tab[aria-selected="true"] { border-bottom-color: var(--accent); font-weight: 600; }
  .lessons { display: flex; flex-direction: column; gap: 0.75rem; }
  .unit { display: flex; flex-direction: column; gap: 0.5rem; }
  .unit p { margin: 0; }
  .path { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.4rem; }
  .step { width: 100%; display: flex; align-items: center; gap: 0.6rem; text-align: start; }
  .dot { width: 2rem; height: 2rem; border-radius: 50%; display: grid; place-items: center; background: var(--surface-2); font-weight: 600; flex: none; }
  .step.done .dot { background: var(--good); color: var(--surface); }
  .grow { flex: 1; }
</style>
