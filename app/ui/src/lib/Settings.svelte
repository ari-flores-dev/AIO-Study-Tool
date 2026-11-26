<script lang="ts">
  import { api, errorText, type AppInfo } from "./api";

  let { info, onback, onchange }: { info: AppInfo; onback: () => void; onchange: () => void } = $props();
  let error = $state("");

  async function setCrash(enabled: boolean) {
    try {
      await api.setCrashReports(enabled);
      onchange();
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<section aria-labelledby="settings-title">
  <button class="link" onclick={onback}>← Decks</button>
  <h1 id="settings-title">Settings</h1>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <div class="card">
    <h2>Privacy</h2>
    <p class="muted">
      Your cards, images and study history stay on this device. The app has no analytics or tracking.
    </p>
    <label class="row">
      <input
        type="checkbox"
        checked={info.crash_reports === true}
        onchange={(e) => setCrash(e.currentTarget.checked)} />
      <span>Save crash reports to help fix bugs</span>
    </label>
    <p class="muted small">
      A crash report holds the app version, your operating system and where the error happened. No card text, file
      names or account details. Reports are kept on this device for now; sending them will be optional too.
    </p>
  </div>

  <div class="card">
    <h2>Your data</h2>
    <p>Everything is in one folder. To back up or move to another computer, copy it while the app is closed:</p>
    <code>{info.collection_dir}</code>
  </div>

  <p class="muted small">Version {info.version}</p>
</section>

<style>
  section { display: flex; flex-direction: column; gap: 1rem; max-width: 46rem; }
  .small { font-size: 0.85rem; }
  code { display: block; overflow-wrap: anywhere; background: var(--surface-2); padding: 0.5rem; border-radius: 6px; }
  label.row { flex-wrap: nowrap; }
</style>
