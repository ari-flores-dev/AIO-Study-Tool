<script lang="ts">
  import type { Crop } from "./api";

  // Shows part of an image: the crop box is a fraction of the image's width and height, so
  // one stored page or photo can feed many cards.
  let {
    src,
    alt = "",
    crop,
    maxHeight = "45vh",
  }: { src: string; alt?: string; crop: Crop; maxHeight?: string } = $props();

  let natural = $state<{ w: number; h: number } | null>(null);
  let ratio = $derived(natural ? (crop.w * natural.w) / Math.max(1, crop.h * natural.h) : 1);
</script>

<div
  class="crop"
  role="img"
  aria-label={alt}
  style:aspect-ratio={ratio}
  style:width={natural ? `min(100%, ${Math.round(crop.w * natural.w)}px, calc(${maxHeight} * ${ratio}))` : "0"}>
  <img
    {src}
    alt=""
    onload={(e) => {
      const i = e.currentTarget as HTMLImageElement;
      natural = { w: i.naturalWidth, h: i.naturalHeight };
    }}
    style:width="{100 / crop.w}%"
    style:height="{100 / crop.h}%"
    style:left="{(-crop.x / crop.w) * 100}%"
    style:top="{(-crop.y / crop.h) * 100}%" />
</div>

<style>
  .crop {
    position: relative;
    overflow: hidden;
    border-radius: 8px;
    max-width: 100%;
  }
  img {
    position: absolute;
    max-width: none;
  }
</style>
