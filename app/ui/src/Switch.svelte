<script lang="ts">
  let { on, label, change }: { on: boolean; label: string; change: (on: boolean) => void } = $props();
</script>

<button class="switch" type="button" role="switch" aria-checked={on} aria-label={label} onclick={() => change(!on)}><i></i></button>
