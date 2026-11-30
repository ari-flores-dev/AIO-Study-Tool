<script lang="ts">
  import { api, errorText, type Stats } from "./api";

  let { deckId, deckName, onback }: { deckId: string | null; deckName: string | null; onback: () => void } =
    $props();

  let stats = $state<Stats | null>(null);
  let error = $state("");
  let tuning = $state(false);
  let notice = $state("");

  async function load() {
    try {
      stats = await api.stats(deckId);
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  async function tune() {
    tuning = true;
    notice = "";
    error = "";
    try {
      const r = await api.tuneFsrs();
      notice = r.applied
        ? `Done. Scheduling now fits your own memory, learned from ${r.reviews} reviews (${r.cards_updated} cards updated).`
        : `Not enough history yet: ${r.reviews} of ${r.needed} reviews. Until then the defaults work well.`;
      await load();
    } catch (e) {
      error = errorText(e);
    } finally {
      tuning = false;
    }
  }

  async function reset() {
    try {
      await api.resetFsrs();
      notice = "Back to the default scheduling.";
      await load();
    } catch (e) {
      error = errorText(e);
    }
  }

  const pct = (n: number) => `${Math.round(n * 100)}%`;
  const dayLabel = (i: number, n: number) => {
    const back = n - 1 - i;
    return back === 0 ? "today" : back === 1 ? "yesterday" : `${back} days ago`;
  };
  const aheadLabel = (i: number) => (i === 0 ? "today" : i === 1 ? "tomorrow" : `in ${i} days`);
  let maxHistory = $derived(Math.max(1, ...(stats?.history.map((d) => d.reviews) ?? [1])));
  let maxForecast = $derived(Math.max(1, ...(stats?.forecast ?? [1])));
</script>

<section class="stats" aria-labelledby="stats-title">
  <button class="link back" onclick={onback}>← Back</button>
  <h1 id="stats-title">Stats{deckName ? `: ${deckName}` : " for all decks"}</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}

  {#if stats}
    <div class="tiles">
      <div class="card tile">
        <span class="big">{stats.today.reviews}</span>
        <span class="muted">reviews today</span>
        {#if stats.today.reviews}<span class="small muted">{Math.round(stats.today.minutes)} min, {pct(stats.today.correct / stats.today.reviews)} right</span>{/if}
      </div>
      <div class="card tile">
        <span class="big">{stats.streak}</span>
        <span class="muted">day streak</span>
      </div>
      <div class="card tile">
        <span class="big">{stats.retention === null ? "–" : pct(stats.retention)}</span>
        <span class="muted">remembered (30 days)</span>
        {#if stats.retention === null}<span class="small muted">Shows after 20 reviews of learned cards</span>{/if}
      </div>
      <div class="card tile">
        <span class="big">{stats.total_reviews}</span>
        <span class="muted">reviews in total</span>
        {#if stats.mode_answers}<span class="small muted">plus {stats.mode_answers} study mode answers this month</span>{/if}
      </div>
    </div>

    <div class="card">
      <h2>Cards</h2>
      <ul class="counts">
        <li><span class="dot new"></span>New <strong>{stats.new_cards}</strong></li>
        <li><span class="dot learning"></span>Learning <strong>{stats.learning_cards}</strong></li>
        <li><span class="dot young"></span>Young <strong>{stats.young_cards}</strong></li>
        <li><span class="dot mature"></span>Mature (3 weeks or more) <strong>{stats.mature_cards}</strong></li>
      </ul>
    </div>

    <div class="card">
      <h2 id="history-title">Reviews, last 30 days</h2>
      <div class="bars" aria-hidden="true">
        {#each stats.history as d, i (i)}
          <div class="bar" title="{d.reviews} reviews {dayLabel(i, stats.history.length)}">
            <div class="fill" style:height="{(d.reviews / maxHistory) * 100}%"></div>
          </div>
        {/each}
      </div>
      <div class="axis muted small" aria-hidden="true"><span>30 days ago</span><span>today</span></div>
      <table class="sr-only" aria-labelledby="history-title">
        <thead><tr><th>Day</th><th>Reviews</th><th>Right</th></tr></thead>
        <tbody>
          {#each stats.history as d, i (i)}
            {#if d.reviews}
              <tr><td>{dayLabel(i, stats.history.length)}</td><td>{d.reviews}</td><td>{d.correct}</td></tr>
            {/if}
          {/each}
        </tbody>
      </table>
    </div>

    <div class="card">
      <h2 id="forecast-title">Due in the next 30 days</h2>
      <div class="bars" aria-hidden="true">
        {#each stats.forecast as n, i (i)}
          <div class="bar" title="{n} due {aheadLabel(i)}">
            <div class="fill due" style:height="{(n / maxForecast) * 100}%"></div>
          </div>
        {/each}
      </div>
      <div class="axis muted small" aria-hidden="true"><span>today</span><span>in 30 days</span></div>
      <table class="sr-only" aria-labelledby="forecast-title">
        <thead><tr><th>Day</th><th>Cards due</th></tr></thead>
        <tbody>
          {#each stats.forecast as n, i (i)}
            {#if n}<tr><td>{aheadLabel(i)}</td><td>{n}</td></tr>{/if}
          {/each}
        </tbody>
      </table>
    </div>

    <div class="card">
      <h2>Fit scheduling to your memory</h2>
      <p class="muted">
        The scheduler (FSRS) starts with settings learned from millions of reviews. Once you have
        {stats.reviews_needed_to_tune} reviews, it can learn how quickly <em>you</em> forget, for all decks. It runs on
        this device; nothing is sent anywhere.
      </p>
      <p>
        {#if stats.tuned}
          Tuned to your reviews.
        {:else}
          {Math.min(stats.tunable_reviews, stats.reviews_needed_to_tune)} of {stats.reviews_needed_to_tune} reviews so far.
        {/if}
      </p>
      <div class="row">
        <button class="primary" onclick={tune} disabled={tuning || stats.tunable_reviews < stats.reviews_needed_to_tune}>
          {tuning ? "Tuning…" : stats.tuned ? "Tune again" : "Tune now"}
        </button>
        {#if stats.tuned}<button onclick={reset}>Use defaults</button>{/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .stats { display: flex; flex-direction: column; gap: 1rem; max-width: 52rem; margin: 0 auto; }
  .back { align-self: flex-start; }
  h1 { margin: 0; overflow-wrap: anywhere; }
  .tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(10rem, 1fr)); gap: 0.75rem; }
  .tile { display: flex; flex-direction: column; gap: 0.15rem; }
  .big { font-size: 2rem; font-weight: 700; line-height: 1.1; }
  .small { font-size: 0.85rem; }
  .counts { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 0.5rem 1.5rem; }
  .counts li { display: flex; align-items: center; gap: 0.4rem; }
  .dot { width: 0.8rem; height: 0.8rem; border-radius: 50%; display: inline-block; }
  .dot.new { background: var(--easy); }
  .dot.learning { background: var(--again); }
  .dot.young { background: var(--good); opacity: 0.6; }
  .dot.mature { background: var(--good); }
  .bars { display: flex; align-items: flex-end; gap: 2px; height: 8rem; border-bottom: 1px solid var(--border); }
  .bar { flex: 1; height: 100%; display: flex; align-items: flex-end; }
  .fill { width: 100%; background: var(--accent); border-radius: 3px 3px 0 0; min-height: 0; }
  .fill.due { background: var(--good); }
  .axis { display: flex; justify-content: space-between; margin-top: 0.25rem; }
</style>
