<script lang="ts">
  import { mediaUrl, type Language, type Side } from "./api";
  import CroppedImage from "./CroppedImage.svelte";
  import { textLang } from "./format";

  let {
    side,
    label,
    compact = false,
    language = null,
  }: { side: Side; label: string; compact?: boolean; language?: Language | null } = $props();
</script>

<div class="side" class:compact role="group" aria-label={label}>
  {#each side as block, i (i)}
    {#if block.kind === "text"}
      <p class="text" lang={textLang(block.text, language)} dir="auto">{block.text}</p>
    {:else if block.kind === "image" && block.crop}
      <CroppedImage src={mediaUrl(block.media)} alt={block.alt ?? ""} crop={block.crop} maxHeight={compact ? "8rem" : "45vh"} />
    {:else if block.kind === "image"}
      <!-- The description is for screen readers only, so it can't give away the answer. -->
      <img src={mediaUrl(block.media)} alt={block.alt ?? ""} />
    {:else}
      <audio controls src={mediaUrl(block.media)} aria-label={block.label ?? "Audio"}></audio>
      {#if block.label}<p class="caption muted">{block.label}</p>{/if}
    {/if}
  {/each}
</div>

<style>
  .side {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.5rem;
    text-align: center;
  }
  .text {
    font-size: 1.6rem;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    margin: 0;
    unicode-bidi: plaintext;
  }
  img {
    max-width: 100%;
    max-height: 45vh;
    border-radius: 8px;
    object-fit: contain;
  }
  .caption { margin: 0; font-size: 0.95rem; }
  .compact .text { font-size: 1.05rem; }
  .compact img { max-height: 8rem; }
  audio { width: min(100%, 22rem); }
</style>
