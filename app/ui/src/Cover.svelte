<script lang="ts">
  // A drawn cover: every title has a colour of its own.
  const COLOURS = ["#21397f", "#9c2f22", "#2f5d62", "#6a3d6b", "#7a5a1e", "#2f6b45", "#8a3a5a", "#44506b"];

  let { title }: { title: string } = $props();
  const colour = $derived(COLOURS[[...title].reduce((sum, c) => (sum * 31 + c.codePointAt(0)!) >>> 0, 7) % COLOURS.length]);
</script>

<div class="cover" style:--c={colour} dir="auto" aria-hidden="true">
  <svg viewBox="0 0 100 100">
    <path d="M50 4 63 19 82 18 81 37 96 50 81 63 82 82 63 81 50 96 37 81 18 82 19 63 4 50 19 37 18 18 37 19Z" />
    <path d="M50 22 78 50 50 78 22 50ZM30 30H70V70H30Z" />
  </svg>
  <strong>{title}</strong>
</div>
