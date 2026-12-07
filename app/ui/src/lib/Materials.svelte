<script lang="ts">
  import { api, errorText, SUBJECTS, type MaterialSummary } from "./api";

  // Study material kept for the AI tutor: PDFs and photos imported and then opened with
  // "Study with the AI tutor" on the review screen.
  let { onopen, onimport }: { onopen: (id: string) => void; onimport: () => void } = $props();

  let materials: MaterialSummary[] = $state([]);
  let loaded = $state(false);
  let error = $state("");

  api.listMaterials().then(
    (m) => ((materials = m), (loaded = true)),
    (e) => ((error = errorText(e)), (loaded = true)),
  );

  const subject = (s: string) => SUBJECTS.find((x) => x.value === s)?.label ?? s;
  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
</script>

<section class="materials" aria-labelledby="materials-title">
  <h1 id="materials-title">Learn with the AI tutor</h1>
  <p class="muted">
    Bring a PDF or photos of your notes, and the tutor teaches you from them: it answers questions, makes a study
    plan, builds short lessons with slides, flashcards and quizzes, and uses the pictures from your pages.
  </p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if loaded && materials.length === 0}
    <div class="card empty">
      <p><strong>No material yet.</strong></p>
      <ol>
        <li>Import a PDF or photos.</li>
        <li>On the review screen, choose <em>Study with the AI tutor</em>.</li>
      </ol>
      <button class="primary" onclick={onimport}>Import a PDF or photos</button>
    </div>
  {:else}
    <ul class="list">
      {#each materials as m (m.id)}
        <li>
          <button class="card item" onclick={() => onopen(m.id)}>
            <strong>{m.name}</strong>
            <span class="muted small">
              {subject(m.subject)} · {plural(m.pages, m.kind === "photos" ? "photo" : "page")} · {plural(m.figures, "picture")} ·
              {plural(m.units, "lesson unit")}
            </span>
          </button>
        </li>
      {/each}
    </ul>
    {#if materials.length}
      <button onclick={onimport}>Add material</button>
    {/if}
  {/if}
</section>

<style>
  .materials { display: flex; flex-direction: column; gap: 0.75rem; }
  .materials > p { margin: 0; }
  .empty ol { margin: 0 0 0.75rem; }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .item { width: 100%; text-align: start; display: flex; flex-direction: column; gap: 0.2rem; }
  .small { font-size: 0.85rem; }
  section > button { align-self: flex-start; }
</style>
