<script lang="ts">
  import { tick } from "svelte";
  import {
    api,
    DEFAULT_SESSION_OPTIONS,
    errorText,
    type Answer,
    type Feedback,
    type Language,
    type Mode,
    type Progress,
    type Prompt,
    type SessionOptions,
    type Side,
    type TestAnswer,
  } from "./api";
  import { sidePreview } from "./format";
  import SideView from "./SideView.svelte";
  import { deckLanguages } from "./deckLanguages";
  import ScriptTools from "./ScriptTools.svelte";

  let { deckId, deckName, mode, onexit }: { deckId: string; deckName: string; mode: Mode; onexit: () => void } =
    $props();

  // The deck's language, for fonts and text direction on cards and in typed answers.
  let language = $state<Language | null>(null);
  deckLanguages(true).then((m) => (language = m.get(deckId) ?? null));

  const titles: Record<Mode, string> = {
    flashcards: "Flashcards",
    learn: "Learn",
    write: "Write",
    match: "Match",
    test: "Test",
  };
  const blurbs: Record<Mode, string> = {
    flashcards: "Flip through the cards and sort them into “know it” and “still learning”. Cards you're still learning come back.",
    learn: "Multiple choice first, then typing the answer, until you get each card right twice.",
    write: "Type each answer. Small typos and missing accents count, and missed cards come back at the end.",
    match: "Match each term with its answer. Timed for fun, or untimed if you prefer.",
    test: "A practice test with true/false, multiple choice and written questions, scored at the end.",
  };

  // Options are remembered per mode on this device only.
  const storeKey = () => `mode-options:${mode}`;
  function loadOptions(): SessionOptions & { timed: boolean } {
    try {
      const saved = JSON.parse(localStorage.getItem(storeKey()) ?? "null");
      if (saved) return { ...DEFAULT_SESSION_OPTIONS, timed: true, ...saved };
    } catch {
      // Storage can be unavailable; defaults are fine.
    }
    return { ...DEFAULT_SESSION_OPTIONS, timed: true };
  }
  let options = $state(loadOptions());

  let phase: "setup" | "running" | "done" = $state("setup");
  let sessionId = "";
  let prompt = $state<Prompt | null>(null);
  let progress: Progress = $state({ done: 0, total: 0, correct: 0, wrong: 0 });
  let feedback = $state<Feedback | null>(null);
  let lastAnswer = $state<number | null>(null);
  let error = $state("");
  let busy = $state(false);
  let announce = $state("");

  // Flashcards
  let flipped = $state(false);
  // Written
  let typed = $state("");
  let composing = false;
  let input: HTMLInputElement | undefined = $state();
  let continueButton: HTMLButtonElement | undefined = $state();
  let optionButtons: HTMLButtonElement[] = $state([]);
  // Match
  let selected = $state<number | null>(null);
  let matched: number[] = $state([]);
  let wrongPair: number[] = $state([]);
  let startedAt = 0;
  let elapsed = $state(0);
  let penalty = $state(0);
  let timer: ReturnType<typeof setInterval> | undefined;
  // Test
  let testAnswers: (TestAnswer | null)[] = $state([]);
  let testTyped: string[] = $state([]);
  let testInputs: HTMLInputElement[] = $state([]);

  async function start(e?: Event) {
    e?.preventDefault();
    error = "";
    try {
      localStorage.setItem(storeKey(), JSON.stringify(options));
    } catch {
      // Not saved; fine.
    }
    try {
      const v = await api.startSession(deckId, mode, $state.snapshot(options));
      sessionId = v.id;
      phase = "running";
      matched = [];
      penalty = 0;
      show(v.prompt, v.progress, v.finished);
      if (mode === "match") {
        startedAt = performance.now();
        clearInterval(timer);
        timer = setInterval(() => (elapsed = (performance.now() - startedAt) / 1000), 100);
      }
    } catch (err) {
      error = errorText(err);
    }
  }

  async function show(p: Prompt | null, pr: Progress, finished: boolean) {
    prompt = p;
    progress = pr;
    feedback = null;
    lastAnswer = null;
    flipped = false;
    typed = "";
    if (finished || !p) {
      finish();
      return;
    }
    if (p.kind === "test") {
      testAnswers = p.questions.map(() => null);
      testTyped = p.questions.map(() => "");
    }
    await tick();
    if (p.kind === "written") input?.focus();
    else if (p.kind === "multiple_choice") optionButtons[0]?.focus();
  }

  function finish() {
    clearInterval(timer);
    phase = "done";
    if (sessionId) api.endSession(sessionId).catch(() => {});
  }

  async function send(a: Answer) {
    if (busy) return null;
    busy = true;
    error = "";
    try {
      const r = await api.sessionAnswer(sessionId, a);
      progress = r.progress;
      return r;
    } catch (err) {
      error = errorText(err);
      return null;
    } finally {
      busy = false;
    }
  }

  async function next() {
    try {
      const v = await api.sessionNext(sessionId);
      await show(v.prompt, v.progress, v.finished);
    } catch (err) {
      error = errorText(err);
    }
  }

  // ---- Flashcards ----
  async function sortCard(known: boolean) {
    const r = await send({ kind: "known", value: known });
    if (!r) return;
    announce = known ? "Marked as known." : "Marked as still learning.";
    if (r.finished) finish();
    else await next();
  }

  // ---- Multiple choice and written ----
  async function choose(i: number) {
    if (feedback) return;
    lastAnswer = i;
    const r = await send({ kind: "choice", value: i });
    if (!r) return;
    await showFeedback(r.feedback, r.finished);
  }

  async function submitTyped(e?: Event) {
    e?.preventDefault();
    if (feedback || composing) return;
    const r = await send({ kind: "text", value: typed });
    if (!r) return;
    await showFeedback(r.feedback, r.finished);
  }

  let finishedAfterFeedback = false;
  async function showFeedback(f: Feedback, finished: boolean) {
    feedback = f;
    finishedAfterFeedback = finished;
    const answer = sidePreview(f.expected);
    announce =
      f.verdict === "correct"
        ? "Correct."
        : f.verdict === "almost_correct"
          ? `Almost: counted as right. The exact answer is ${answer}.`
          : `Not quite. The answer is ${answer}.`;
    await tick();
    continueButton?.focus();
  }

  async function override() {
    const r = await send({ kind: "override" });
    if (!r) return;
    announce = "Counted as right.";
    finishedAfterFeedback = r.finished;
    if (feedback) feedback = { ...feedback, correct: true, verdict: "correct" };
  }

  async function proceed() {
    if (finishedAfterFeedback) finish();
    else await next();
  }

  // ---- Match ----
  async function pick(id: number) {
    if (matched.includes(id) || busy) return;
    if (selected === null) {
      selected = id;
      return;
    }
    if (selected === id) {
      selected = null;
      return;
    }
    const pair: [number, number] = [selected, id];
    selected = null;
    const r = await send({ kind: "pair", value: pair });
    if (!r) return;
    if (r.feedback.correct) {
      matched = [...matched, ...pair];
      announce = "Matched.";
      if (r.finished) finish();
    } else {
      penalty += 1;
      wrongPair = pair;
      announce = options.timed ? "Not a match. One second added." : "Not a match.";
      setTimeout(() => (wrongPair = []), 500);
    }
  }

  // ---- Test ----
  async function submitTest(e: Event) {
    e.preventDefault();
    if (prompt?.kind !== "test") return;
    const answers = prompt.questions.map((q, i) =>
      q.kind === "written" ? (testTyped[i]?.trim() ? { kind: "text" as const, value: testTyped[i]! } : null) : testAnswers[i] ?? null,
    );
    const r = await send({ kind: "test", value: answers });
    if (!r) return;
    feedback = r.feedback;
    announce = `Your score: ${r.feedback.score}%.`;
    window.scrollTo({ top: 0 });
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") return exit();
    const inField = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
    if (phase !== "running" || !prompt) return;
    if (prompt.kind === "flashcard" && !inField) {
      if (e.key === " " || e.key === "Enter") {
        e.preventDefault();
        flipped = !flipped;
      } else if (e.key === "ArrowLeft" || e.key === "1") {
        e.preventDefault();
        sortCard(false);
      } else if (e.key === "ArrowRight" || e.key === "2") {
        e.preventDefault();
        sortCard(true);
      }
    } else if (prompt.kind === "multiple_choice" && !feedback && !inField && /^[1-9]$/.test(e.key)) {
      const i = Number(e.key) - 1;
      if (i < prompt.options.length) {
        e.preventDefault();
        choose(i);
      }
    } else if (feedback && prompt.kind !== "test" && e.key === "Enter" && e.target !== continueButton) {
      e.preventDefault();
      proceed();
    }
  }

  function exit() {
    clearInterval(timer);
    if (sessionId && phase === "running") api.endSession(sessionId).catch(() => {});
    onexit();
  }

  const verdictWord = (f: { verdict: string }) =>
    f.verdict === "correct" ? "Correct" : f.verdict === "almost_correct" ? "Almost: counted as right" : "Not quite";
  const icon = (ok: boolean) => (ok ? "✓" : "✗");
  const sideText = (s: Side) => sidePreview(s);
</script>

<svelte:window {onkeydown} />

<section class="mode" aria-labelledby="mode-title">
  <div class="row top">
    <button class="link" onclick={exit}>← Back</button>
    <span class="spacer"></span>
    {#if phase === "running" && mode !== "test"}
      <span class="muted" aria-hidden="true">{progress.done} / {progress.total}</span>
    {/if}
  </div>
  <h1 id="mode-title">{titles[mode]} <span class="muted deck">· {deckName}</span></h1>
  {#if phase === "running" && mode !== "test" && progress.total}
    <div
      class="meter"
      role="progressbar"
      aria-label="Progress"
      aria-valuemin="0"
      aria-valuemax={progress.total}
      aria-valuenow={progress.done}>
      <div style:width="{(progress.done / progress.total) * 100}%"></div>
    </div>
  {/if}
  <p class="sr-only" aria-live="polite">{announce}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if phase === "setup"}
    <form class="card setup" onsubmit={start}>
      <p>{blurbs[mode]}</p>
      <fieldset>
        <legend>Answer with</legend>
        <label><input type="radio" name="dir" checked={!options.reverse} onchange={() => (options.reverse = false)} /> The back (definition)</label>
        <label><input type="radio" name="dir" checked={options.reverse} onchange={() => (options.reverse = true)} /> The front (term)</label>
      </fieldset>
      {#if mode === "flashcards" || mode === "learn" || mode === "write"}
        <label class="check"><input type="checkbox" bind:checked={options.shuffle} /> Shuffle</label>
      {/if}
      {#if mode === "match"}
        <label class="check"><input type="checkbox" bind:checked={options.timed} /> Show a timer</label>
        <label>Pairs <input type="number" min="2" max="10" bind:value={options.match_pairs} /></label>
      {/if}
      {#if mode === "test"}
        <label>Questions <input type="number" min="1" max="200" bind:value={options.test_questions} /></label>
        <fieldset>
          <legend>Question types</legend>
          <label class="check"><input type="checkbox" bind:checked={options.test_true_false} /> True / false</label>
          <label class="check"><input type="checkbox" bind:checked={options.test_multiple_choice} /> Multiple choice</label>
          <label class="check"><input type="checkbox" bind:checked={options.test_written} /> Written</label>
        </fieldset>
      {/if}
      <div class="row">
        <span class="spacer"></span>
        <!-- svelte-ignore a11y_autofocus -->
        <button type="submit" class="primary" autofocus>Start</button>
      </div>
    </form>
  {:else if phase === "done"}
    <div class="card done" role="status">
      <h2>{mode === "test" && feedback?.score != null ? `Score: ${feedback.score}%` : "Nice work!"}</h2>
      <p>
        {#if mode === "match"}
          All matched in {(elapsed + penalty).toFixed(1)} seconds{penalty ? ` (including ${penalty} s for misses)` : ""}.
        {:else if mode === "flashcards"}
          You know all {progress.total} cards.
        {:else}
          {progress.correct} right, {progress.wrong} to keep practising.
        {/if}
      </p>
      <p class="muted small">Study modes don't change when cards are due. Use Study to review on schedule.</p>
      <div class="row center">
        <button onclick={exit}>Back</button>
        <button class="primary" onclick={() => start()}>Go again</button>
      </div>
    </div>
  {:else if prompt?.kind === "flashcard"}
    <p class="muted center">{prompt.round > 1 ? `Round ${prompt.round}: cards you're still learning` : ""}</p>
    <!-- Clicking the card flips it; the Flip button and Space do the same from the keyboard. -->
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="card flash" onclick={(e) => { if (!(e.target instanceof HTMLAudioElement)) flipped = !flipped; }}>
      {#key flipped}
        {#if flipped}
          <SideView side={prompt.back} label="Answer" {language} />
        {:else}
          <SideView side={prompt.front} label="Question" {language} />
        {/if}
      {/key}
    </div>
    <div class="row center">
      <button class="link" onclick={() => (flipped = !flipped)} aria-label={flipped ? "Show the question" : "Show the answer"}>
        {flipped ? "Showing the answer" : "Showing the question"} · Flip <kbd>Space</kbd>
      </button>
    </div>
    <div class="row center">
      <button class="sort learning" onclick={() => sortCard(false)} disabled={busy}>
        <span aria-hidden="true">✗</span> Still learning <kbd>←</kbd>
      </button>
      <button class="sort known" onclick={() => sortCard(true)} disabled={busy}>
        <span aria-hidden="true">✓</span> Know it <kbd>→</kbd>
      </button>
    </div>
  {:else if prompt?.kind === "multiple_choice"}
    <div class="card face"><SideView side={prompt.prompt} label="Question" {language} /></div>
    <div class="options" role="group" aria-label="Choose the answer">
      {#each prompt.options as opt, i (i)}
        {@const isRight = feedback && feedback.expected_choice === i}
        {@const isWrongPick = feedback && !feedback.correct && lastAnswer === i}
        <button
          bind:this={optionButtons[i]}
          class="option"
          class:right={isRight}
          class:wrong={isWrongPick}
          onclick={() => choose(i)}
          disabled={!!feedback || busy}
          aria-label="Option {i + 1}: {sideText(opt) || 'picture'}{isRight ? ', correct answer' : ''}{isWrongPick ? ', your answer' : ''}">
          <kbd>{i + 1}</kbd>
          <SideView side={opt} label="Option {i + 1}" compact {language} />
          {#if isRight}<span class="mark">✓ Correct</span>{:else if isWrongPick}<span class="mark">✗ Your answer</span>{/if}
        </button>
      {/each}
    </div>
  {:else if prompt?.kind === "written"}
    <div class="card face"><SideView side={prompt.prompt} label="Question" {language} /></div>
    <form class="row answer" onsubmit={submitTyped}>
      <label class="sr-only" for="typed">Your answer</label>
      <input
        id="typed"
        bind:this={input}
        type="text"
        dir="auto"
        lang={language ?? undefined}
        bind:value={typed}
        disabled={!!feedback}
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        placeholder="Type the answer"
        oncompositionstart={() => (composing = true)}
        oncompositionend={() => (composing = false)} />
      <button type="submit" class="primary" disabled={!!feedback || busy}>Check</button>
      <button type="button" onclick={() => { typed = ""; submitTyped(); }} disabled={!!feedback || busy}>Don't know</button>
    </form>
    {#key prompt}
      <ScriptTools {language} {input} bind:value={typed} disabled={!!feedback} />
    {/key}
  {:else if prompt?.kind === "match"}
    {#if options.timed}
      <p class="timer" aria-hidden="true">{(elapsed + penalty).toFixed(1)} s</p>
    {/if}
    <div class="tiles" role="group" aria-label="Tiles to match: pick two that go together">
      {#each prompt.tiles as t (t.id)}
        {#if !matched.includes(t.id)}
          <button
            class="tile"
            class:selected={selected === t.id}
            class:wrong={wrongPair.includes(t.id)}
            aria-pressed={selected === t.id}
            onclick={() => pick(t.id)}>
            <SideView side={t.side} label="Tile" compact {language} />
          </button>
        {:else}
          <div class="tile gone" aria-hidden="true"></div>
        {/if}
      {/each}
    </div>
  {:else if prompt?.kind === "test"}
    {#if feedback}
      <div class="card score" role="status">
        <h2>Score: {feedback.score}%</h2>
        <p>{feedback.results.filter((r) => r.correct).length} of {feedback.results.length} right.</p>
        <div class="row">
          <button onclick={exit}>Back</button>
          <button class="primary" onclick={() => start()}>New test</button>
        </div>
      </div>
    {/if}
    <form class="test" onsubmit={submitTest}>
      {#each prompt.questions as q, i (i)}
        {@const res = feedback?.results[i]}
        <fieldset class="card question" class:right={res?.correct} class:wrong={res && !res.correct}>
          <legend class="qnum">
            Question {i + 1}
            {#if res}<span class="mark">{icon(res.correct)} {verdictWord(res)}</span>{/if}
          </legend>
          <SideView side={q.prompt} label="Question {i + 1}" compact {language} />
          {#if q.kind === "true_false"}
            <div class="statement"><span class="muted">Is the answer:</span> <SideView side={q.statement} label="Proposed answer" compact {language} /></div>
            <div class="row">
              {#each [true, false] as v (v)}
                <label class="choice">
                  <input
                    type="radio"
                    name="q{i}"
                    disabled={!!feedback}
                    checked={testAnswers[i]?.kind === "true_false" && testAnswers[i]?.value === v}
                    onchange={() => (testAnswers[i] = { kind: "true_false", value: v })} />
                  {v ? "True" : "False"}
                </label>
              {/each}
            </div>
            {#if res && !res.correct}<p class="expected">✓ It's {res.expected_bool ? "true" : "false"}. The answer is: {sideText(res.expected)}</p>{/if}
          {:else if q.kind === "multiple_choice"}
            <div class="mc">
              {#each q.options as opt, j (j)}
                <label class="choice" class:rightopt={res && res.expected_choice === j}>
                  <input
                    type="radio"
                    name="q{i}"
                    disabled={!!feedback}
                    checked={testAnswers[i]?.kind === "choice" && testAnswers[i]?.value === j}
                    onchange={() => (testAnswers[i] = { kind: "choice", value: j })} />
                  <SideView side={opt} label="Option {j + 1}" compact {language} />
                  {#if res && res.expected_choice === j}<span class="mark">✓ Correct</span>{/if}
                </label>
              {/each}
            </div>
          {:else}
            <label class="sr-only" for="tq{i}">Answer to question {i + 1}</label>
            <input id="tq{i}" bind:this={testInputs[i]} type="text" dir="auto" lang={language ?? undefined} bind:value={testTyped[i]} disabled={!!feedback} autocomplete="off" spellcheck="false" />
            <ScriptTools {language} input={testInputs[i]} bind:value={testTyped[i]!} disabled={!!feedback} draw={false} />
            {#if res && res.verdict !== "correct"}<p class="expected">✓ {sideText(res.expected)}</p>{/if}
          {/if}
        </fieldset>
      {/each}
      {#if !feedback}
        <div class="row">
          <span class="spacer"></span>
          <button type="submit" class="primary" disabled={busy}>Submit test</button>
        </div>
      {/if}
    </form>
  {/if}

  {#if feedback && prompt && (prompt.kind === "multiple_choice" || prompt.kind === "written")}
    <div class="card feedback" class:right={feedback.correct} class:wrong={!feedback.correct}>
      <p class="verdict"><span aria-hidden="true">{icon(feedback.correct)}</span> {verdictWord(feedback)}</p>
      {#if feedback.verdict !== "correct"}
        <div class="expected"><span class="muted">Answer:</span> <SideView side={feedback.expected} label="Correct answer" compact {language} /></div>
        {#if prompt.kind === "written" && typed}<p class="muted">You wrote: {typed}</p>{/if}
      {/if}
      <div class="row">
        {#if prompt.kind === "written" && !feedback.correct}
          <button onclick={override}>I was right</button>
        {/if}
        <span class="spacer"></span>
        <button class="primary" bind:this={continueButton} onclick={proceed}>Continue <kbd>Enter</kbd></button>
      </div>
    </div>
  {/if}
</section>

<style>
  .mode { display: flex; flex-direction: column; gap: 0.75rem; max-width: 46rem; margin: 0 auto; width: 100%; }
  h1 { margin: 0; }
  .deck { font-weight: 400; font-size: 1rem; }
  .meter { height: 6px; background: var(--surface-2); border-radius: 3px; overflow: hidden; }
  .meter div { height: 100%; background: var(--good); transition: width 0.3s; }
  .setup { display: flex; flex-direction: column; gap: 0.75rem; }
  .setup label { display: flex; gap: 0.5rem; align-items: center; }
  .setup input[type="number"] { width: 6rem; }
  fieldset { border: 1px solid var(--border); border-radius: 8px; display: flex; flex-direction: column; gap: 0.35rem; }
  .center { justify-content: center; text-align: center; margin: 0; }
  .small { font-size: 0.85rem; }
  .flash { min-height: 16rem; display: flex; flex-direction: column; justify-content: center; gap: 1rem; padding: 2rem 1rem; width: 100%; cursor: pointer; }
  .sort { min-width: 11rem; min-height: 3rem; font-weight: 600; }
  .sort.learning { color: var(--hard); border-color: var(--hard); }
  .sort.known { color: var(--good); border-color: var(--good); }
  .face { min-height: 10rem; display: flex; flex-direction: column; justify-content: center; padding: 1.5rem 1rem; }
  .options { display: grid; grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr)); gap: 0.5rem; }
  .option { display: flex; align-items: center; gap: 0.6rem; text-align: left; min-height: 3.5rem; padding: 0.6rem 0.8rem; }
  .option :global(.side) { align-items: flex-start; text-align: left; flex: 1; }
  .option.right, .question.right, .feedback.right { border-color: var(--good); border-width: 2px; }
  .option.wrong, .question.wrong, .feedback.wrong { border-color: var(--again); border-width: 2px; }
  .option:disabled { opacity: 1; }
  .mark { font-weight: 600; white-space: nowrap; }
  .right .mark, .rightopt .mark { color: var(--good); }
  .wrong > .mark, .qnum .mark { color: inherit; }
  .question.wrong .qnum .mark { color: var(--again); }
  .question.right .qnum .mark { color: var(--good); }
  .answer input { flex: 1; min-width: 10rem; font-size: 1.15rem; }
  .feedback .verdict { font-weight: 700; font-size: 1.1rem; margin: 0 0 0.5rem; }
  .feedback.right .verdict { color: var(--good); }
  .feedback.wrong .verdict { color: var(--again); }
  .expected { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .expected :global(.side) { align-items: flex-start; }
  .timer { font-size: 1.4rem; font-weight: 700; text-align: center; margin: 0; font-variant-numeric: tabular-nums; }
  .tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(10rem, 1fr)); gap: 0.5rem; }
  .tile { min-height: 6rem; padding: 0.5rem; display: flex; align-items: center; justify-content: center; }
  .tile.selected { border-color: var(--accent); border-width: 3px; background: var(--surface-2); }
  .tile.wrong { border-color: var(--again); border-width: 3px; animation: shake 0.3s; }
  .tile.gone { border: 1px dashed var(--border); border-radius: 8px; opacity: 0.4; }
  @keyframes shake { 25% { transform: translateX(-4px); } 75% { transform: translateX(4px); } }
  .test { display: flex; flex-direction: column; gap: 0.75rem; }
  .question { gap: 0.5rem; }
  .question :global(.side) { align-items: flex-start; text-align: left; }
  .qnum { font-weight: 600; display: flex; gap: 0.75rem; }
  .statement { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .mc { display: flex; flex-direction: column; gap: 0.35rem; }
  .choice { display: flex; gap: 0.5rem; align-items: center; padding: 0.25rem 0.4rem; border-radius: 6px; }
  .choice.rightopt { outline: 2px solid var(--good); }
  .done, .score { text-align: center; padding: 2rem; }
  .score .row { justify-content: center; }
  kbd { font-size: 0.7rem; color: var(--muted); font-family: inherit; border: 1px solid var(--border); border-radius: 4px; padding: 0 0.3rem; }
</style>
