<script lang="ts">
  import {
    api,
    errorText,
    MEDICAL_DISCLAIMER,
    PLANS,
    type AiStatus,
    type BillingInterval,
    type Me,
    type Tier,
  } from "./api";
  import { isMobile } from "./platform";

  // AI account and plan, in Settings. Studying never needs any of this: only AI features do.

  let status = $state<AiStatus | null>(null);
  let error = $state("");
  let notice = $state("");
  let busy = $state(false);
  let email = $state("");
  let code = $state("");
  let codeSent = $state(false);
  let interval = $state<BillingInterval>("month");
  let agreed = $state(false);
  let confirmDelete = $state(false);
  let serverDraft = $state("");
  let showServer = $state(false);

  async function load() {
    try {
      status = await api.aiStatus();
      serverDraft = status.server;
      agreed = status.consented;
    } catch (e) {
      error = errorText(e);
    }
  }
  load();

  async function run(task: () => Promise<string | void>) {
    busy = true;
    error = "";
    notice = "";
    try {
      notice = (await task()) ?? "";
      await load();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  const sendCode = () =>
    run(async () => {
      if (!status?.consented) await api.aiSetConsent(true);
      await api.aiSignInStart(email.trim());
      codeSent = true;
      return `We emailed a 6-digit code to ${email.trim()}. It works for 15 minutes.`;
    });

  const verify = () =>
    run(async () => {
      await api.aiSignInVerify(email.trim(), code.trim());
      codeSent = false;
      code = "";
      return "Signed in.";
    });

  const signOut = () => run(() => api.aiSignOut());
  const trial = () =>
    run(async () => {
      await api.aiStartTrial();
      return "Your 7-day Plus trial has started. No card needed.";
    });
  const cancel = () =>
    run(async () => {
      const me = await api.aiCancel();
      return me.plan
        ? `Cancelled. AI keeps working until ${date(me.plan.ends_at)}, and nothing renews.`
        : "Trial ended. Nothing will be charged.";
    });
  const resume = () =>
    run(async () => {
      await api.aiResume();
      return "Your plan will renew as before.";
    });
  const checkout = (tier: Tier) =>
    run(async () => {
      await api.aiCheckout(tier, interval);
      return "The checkout page opened in your browser. Your plan shows here once payment is done; press Refresh if it doesn't.";
    });
  const manage = () => run(() => api.aiManageBilling());
  const deleteAccount = () =>
    run(async () => {
      confirmDelete = false;
      await api.aiDeleteAccount();
      return "Your AI account is deleted. Your cards and study history on this device are untouched.";
    });
  const saveServer = () =>
    run(async () => {
      await api.aiSetServer(serverDraft);
      return "Server saved. Sign in again if asked.";
    });

  function date(t: number | null | undefined) {
    return t ? new Date(t * 1000).toLocaleDateString(undefined, { month: "long", day: "numeric", year: "numeric" }) : "";
  }
  const planName = (t: Tier) => PLANS.find((p) => p.tier === t)?.name ?? t;
  function daysLeft(me: Me) {
    return me.plan?.ends_at ? Math.ceil((me.plan.ends_at * 1000 - Date.now()) / 86_400_000) : null;
  }
  const meters = [
    { key: "chat", label: "AI messages" },
    { key: "cards", label: "AI cards" },
  ] as const;
</script>

<div class="card ai" aria-labelledby="ai-title">
  <h2 id="ai-title">AI</h2>
  <p class="muted">
    AI can make cards from your PDFs and photos, explain answers and tutor you on a card. It needs an account and a
    plan; everything else in the app is free and works offline.
  </p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}

  {#if !status}
    <p class="muted">Loading…</p>
  {:else if !status.signed_in}
    <details class="consent" open={!status.consented}>
      <summary>What is sent, and where</summary>
      <p>
        When you use an AI feature, the text you ask about (a page of an import, or one card and your chat about it)
        goes to our server and on to OpenAI to get an answer. Neither keeps it after answering, and it is never used to
        train models. Your cards, files and study history otherwise stay on this device.
      </p>
      <p>
        Your account is a random id. Your email is used only to send the sign-in code and is never stored. Payments
        are handled by Stripe; we never see your card. We collect no analytics and never sell or share data.
      </p>
      <p>Don't send anything that identifies a patient.</p>
      <p class="small">{MEDICAL_DISCLAIMER}</p>
    </details>
    <label class="row agree">
      <input type="checkbox" bind:checked={agreed} />
      <span>I understand what AI features send</span>
    </label>
    {#if !codeSent}
      <form class="row" onsubmit={(e) => (e.preventDefault(), sendCode())}>
        <label class="sr-only" for="ai-email">Email</label>
        <input id="ai-email" type="email" autocomplete="email" placeholder="you@example.com" bind:value={email} required />
        <button class="primary" type="submit" disabled={busy || !agreed || !email.includes("@")}>Email me a code</button>
      </form>
    {:else}
      <form class="row" onsubmit={(e) => (e.preventDefault(), verify())}>
        <label for="ai-code">Code</label>
        <input
          id="ai-code"
          inputmode="numeric"
          autocomplete="one-time-code"
          maxlength="7"
          bind:value={code}
          required />
        <button class="primary" type="submit" disabled={busy || code.trim().length < 6}>Sign in</button>
        <button type="button" class="link" onclick={() => (codeSent = false)}>Use another email</button>
      </form>
    {/if}
  {:else if status.error}
    <p class="error">{status.error}</p>
    <div class="row">
      <button onclick={() => run(async () => {})} disabled={busy}>Try again</button>
      <button class="link" onclick={signOut} disabled={busy}>Sign out</button>
    </div>
  {:else if status.me}
    {@const me = status.me}
    {#if me.plan}
      {@const left = daysLeft(me)}
      <p>
        <strong>{planName(me.plan.tier)}{me.plan.source === "trial" ? " free trial" : ""}</strong>
        {#if me.plan.source === "dev"}
          · free, because the AI server runs in developer mode.
        {:else if me.plan.source === "trial"}
          · ends {date(me.plan.ends_at)}. Nothing is charged when it ends.
        {:else if me.plan.cancel_at_period_end}
          · cancelled, AI works until {date(me.plan.ends_at)}
        {:else if me.plan.ends_at}
          · renews {date(me.plan.ends_at)}
        {/if}
        {#if me.plan.status === "past_due"}<span class="error"> · Payment failed. Update your card in Manage billing.</span>{/if}
      </p>
      {#if me.plan.source === "trial" && left !== null && left <= 2}
        <p class="notice-box" role="status">
          Your trial ends in {left} day{left === 1 ? "" : "s"}. Pick a plan below to keep AI, or do nothing and it simply
          stops.
        </p>
      {/if}
      <ul class="meters">
        {#each meters as m (m.key)}
          <li>
            <span>{m.label}</span>
            <progress max={me.limits[m.key]} value={me.usage[m.key]} aria-label="{m.label} used"></progress>
            <span class="muted small">{me.usage[m.key].toLocaleString()} of {me.limits[m.key].toLocaleString()}</span>
          </li>
        {/each}
      </ul>
      {#if me.resets_at}<p class="muted small">Usage resets {date(me.resets_at)}.</p>{/if}
      <div class="row">
        {#if me.plan.source === "stripe"}
          {#if me.plan.cancel_at_period_end}
            <button onclick={resume} disabled={busy}>Keep my plan</button>
          {:else}
            <button onclick={cancel} disabled={busy}>Cancel subscription</button>
          {/if}
          <button onclick={manage} disabled={busy}>Manage billing…</button>
        {:else if me.plan.source === "trial"}
          <button onclick={cancel} disabled={busy}>End trial now</button>
        {:else if me.plan.source === "dev"}
          <p class="muted small">Nothing to manage: no plan or payment is involved.</p>
        {:else}
          <p class="muted small">This plan is managed in the App Store or Google Play.</p>
        {/if}
      </div>
    {:else}
      <p>No plan yet.</p>
      {#if me.trial_available}
        <button class="primary" onclick={trial} disabled={busy}>Start 7-day free trial of Plus</button>
        <p class="muted small">No card needed. When the trial ends, AI just stops; you are never charged by surprise.</p>
      {/if}
    {/if}

    {#if !me.plan || me.plan.source === "trial"}
      {#if isMobile}
        <p class="muted small">Buying a plan on phones and tablets comes with the app store release.</p>
      {:else}
        <fieldset class="interval">
          <legend class="sr-only">Billing period</legend>
          <label><input type="radio" bind:group={interval} value="month" /> Monthly</label>
          <label><input type="radio" bind:group={interval} value="year" /> Yearly (save 33%)</label>
        </fieldset>
        <ul class="plans">
          {#each PLANS as p (p.tier)}
            <li class="plan">
              <h3>{p.name}</h3>
              <p class="price">
                ${interval === "month" ? p.month.toFixed(2) : p.year.toFixed(2)}<span class="muted small">/{interval}</span>
              </p>
              <p class="muted small">{p.blurb}</p>
              <ul class="small">
                <li>{p.limits.chat.toLocaleString()} AI messages a month</li>
                <li>{p.limits.cards.toLocaleString()} AI cards a month</li>
              </ul>
              <button onclick={() => checkout(p.tier)} disabled={busy}>Choose {p.name}</button>
            </li>
          {/each}
        </ul>
        <p class="muted small">
          Prices in US dollars; tax is added at checkout where it applies. It renews each {interval} until you cancel,
          which is one click here. After cancelling, AI works until the end of the period you paid for.
        </p>
      {/if}
    {/if}

    <div class="row account">
      <button class="link" onclick={() => run(async () => {})} disabled={busy}>Refresh</button>
      <button class="link" onclick={signOut} disabled={busy}>Sign out</button>
      {#if !confirmDelete}
        <button class="link danger" onclick={() => (confirmDelete = true)}>Delete AI account…</button>
      {:else}
        <span role="alertdialog" aria-label="Delete AI account" class="row">
          <span>Delete the account{status.me.plan?.source === "stripe" ? " and end the subscription now" : ""}? Cards on this device stay.</span>
          <button class="danger" onclick={deleteAccount} disabled={busy}>Delete</button>
          <button onclick={() => (confirmDelete = false)}>Keep</button>
        </span>
      {/if}
    </div>
  {/if}

  {#if status}
    <button class="link small server-toggle" onclick={() => (showServer = !showServer)} aria-expanded={showServer}>AI server…</button>
    {#if showServer}
      <form class="row" onsubmit={(e) => (e.preventDefault(), saveServer())}>
        <label for="ai-server">Server address</label>
        <input id="ai-server" bind:value={serverDraft} />
        <button type="submit" disabled={busy}>Save</button>
      </form>
    {/if}
  {/if}
</div>

<style>
  .ai { display: flex; flex-direction: column; gap: 0.6rem; }
  .ai p { margin: 0; }
  .small { font-size: 0.85rem; }
  .consent { border: 1px solid var(--border); border-radius: 8px; padding: 0.5rem 0.75rem; }
  .consent p { margin: 0.4rem 0; }
  .agree { flex-wrap: nowrap; }
  input[type="email"], #ai-server { flex: 1; min-width: 12rem; }
  #ai-code { width: 7rem; letter-spacing: 0.2em; }
  .meters { list-style: none; padding: 0; margin: 0; display: grid; gap: 0.3rem; }
  .meters li { display: grid; grid-template-columns: 8rem 1fr auto; gap: 0.5rem; align-items: center; }
  progress { width: 100%; }
  .interval { border: none; padding: 0; display: flex; gap: 1rem; }
  .plans { list-style: none; padding: 0; margin: 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(11rem, 1fr)); gap: 0.6rem; }
  .plan { border: 1px solid var(--border); border-radius: 8px; padding: 0.75rem; display: flex; flex-direction: column; gap: 0.3rem; }
  .plan h3 { margin: 0; font-size: 1.05rem; }
  .plan ul { margin: 0; padding-left: 1.1rem; }
  .plan button { margin-top: auto; }
  .price { font-size: 1.3rem; font-weight: 700; }
  .notice-box { border: 1px solid var(--accent); border-radius: 8px; padding: 0.5rem 0.75rem; }
  .account { gap: 1rem; }
  .server-toggle { align-self: flex-start; }
  @media (max-width: 40rem) {
    .meters li { grid-template-columns: 1fr auto; }
    .meters progress { grid-column: 1 / -1; grid-row: 2; }
  }
</style>
