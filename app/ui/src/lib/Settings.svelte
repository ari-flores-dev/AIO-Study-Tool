<script lang="ts">
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo, type BackupInfo } from "./api";
  import { isMobile } from "./platform";
  import AiAccount from "./AiAccount.svelte";

  let { info, onback, onchange }: { info: AppInfo; onback: () => void; onchange: () => void } = $props();
  let error = $state("");
  let notice = $state("");
  let backups: BackupInfo[] = $state([]);
  let busy = $state(false);
  let confirmRestore = $state<string | null>(null);

  async function loadBackups() {
    try {
      backups = await api.listBackups();
    } catch (e) {
      error = errorText(e);
    }
  }
  loadBackups();

  async function run(task: () => Promise<string>) {
    busy = true;
    error = "";
    notice = "";
    try {
      notice = await task();
      await loadBackups();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  const backupNow = () => run(async () => `Backed up as ${(await api.backupNow()).name}.`);

  async function restore(path: string) {
    confirmRestore = null;
    await run(async () => {
      const safety = await api.restoreBackup(path);
      // Everything on screen came from the old database; start fresh.
      setTimeout(() => window.location.reload(), 1500);
      return `Restored. Your collection from just before is saved as ${safety.name}, so this can be undone.`;
    });
  }

  async function restoreFile() {
    const path = await open({
      multiple: false,
      filters: [{ name: "Backup or exported collection", extensions: ["sqlite", "zip"] }],
    });
    if (typeof path === "string") confirmRestore = path;
  }

  async function exportZip() {
    const day = new Date().toISOString().slice(0, 10);
    const path = await save({
      defaultPath: `AIO Study Tool collection ${day}.zip`,
      filters: [{ name: "Zip", extensions: ["zip"] }],
    });
    if (!path) return;
    await run(async () => `Exported ${size(await api.exportCollection(path))}, with all images and sounds.`);
  }

  function size(bytes: number) {
    return bytes > 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1e3))} KB`;
  }
  const kinds: Record<string, string> = { daily: "Daily", manual: "Manual", "before-restore": "Before a restore" };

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
      AI features, if you use them, are covered in the AI section below.
    </p>
  </div>

  <AiAccount />

  <div class="card backups">
    <h2>Backups</h2>
    <p class="muted">
      The app backs up your cards and study history once a day and keeps the last 7 days. Images and sounds are
      never changed or deleted, so they don't need daily copies. To move to another device, export the whole
      collection and restore it there.
    </p>
    {#if notice}<p role="status">{notice}</p>{/if}
    <div class="row">
      <button onclick={backupNow} disabled={busy}>Back up now</button>
      <button onclick={exportZip} disabled={busy}>Export collection…</button>
      <button onclick={restoreFile} disabled={busy}>Restore from file…</button>
    </div>
    {#if confirmRestore}
      <div class="confirm" role="alertdialog" aria-labelledby="restore-q">
        <p id="restore-q">
          Replace your current collection with this backup? A copy of what you have now is saved first, so you can
          switch back.
        </p>
        {#if !isMobile}<code>{confirmRestore}</code>{/if}
        <div class="row">
          <button onclick={() => (confirmRestore = null)}>Cancel</button>
          <button class="primary" onclick={() => restore(confirmRestore!)} disabled={busy}>Restore</button>
        </div>
      </div>
    {/if}
    {#if backups.length}
      <table>
        <thead><tr><th scope="col">Backup</th><th scope="col">Made</th><th scope="col" class="num">Size</th><th scope="col"><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>
          {#each backups as b (b.path)}
            <tr>
              <td>{kinds[b.kind] ?? "Other"}</td>
              <td>{new Date(b.modified).toLocaleString()}</td>
              <td class="num">{size(b.size)}</td>
              <td class="num"><button class="link" onclick={() => (confirmRestore = b.path)} disabled={busy} aria-label="Restore backup from {new Date(b.modified).toLocaleString()}">Restore…</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="muted">No backups yet.</p>
    {/if}
  </div>

  <div class="card">
    <h2>Your data</h2>
    {#if isMobile}
      <p>Everything is stored inside the app on this device. Export the collection to keep a copy somewhere else.</p>
    {:else}
      <p>Everything is in one folder on this device:</p>
      <code>{info.collection_dir}</code>
    {/if}
  </div>

  <p class="muted small">Version {info.version}</p>
</section>

<style>
  section { display: flex; flex-direction: column; gap: 1rem; max-width: 46rem; }
  .small { font-size: 0.85rem; }
  code { display: block; overflow-wrap: anywhere; background: var(--surface-2); padding: 0.5rem; border-radius: 6px; }
  label.row { flex-wrap: nowrap; }
  .backups { display: flex; flex-direction: column; gap: 0.6rem; }
  .backups p { margin: 0; }
  .confirm { border: 1px solid var(--accent); border-radius: 8px; padding: 0.75rem; display: flex; flex-direction: column; gap: 0.5rem; }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; color: var(--muted); font-weight: 600; font-size: 0.9rem; padding: 0.3rem 0.4rem; }
  td { padding: 0.3rem 0.4rem; border-top: 1px solid var(--border); }
  .num { text-align: right; white-space: nowrap; }
</style>
