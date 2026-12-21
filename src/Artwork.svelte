<script lang="ts">
  import { onMount } from 'svelte';
  import { Disc3 } from '@lucide/svelte';
  import { artworkSources, type Cover } from './artwork';
  let { item, fallback, alt = '', eager = false }: {
    item?: Cover | null; fallback?: Cover | null; alt?: string; eager?: boolean;
  } = $props();
  let coverRevision = $state(0);
  onMount(() => {
    const onCoversUpdated = () => { coverRevision += 1; };
    window.addEventListener('ytm-offline-covers-updated', onCoversUpdated);
    return () => window.removeEventListener('ytm-offline-covers-updated', onCoversUpdated);
  });
  const sources = $derived.by(() => {
    void coverRevision;
    return artworkSources(item, fallback);
  });
  const sourceKey = $derived(sources.join('\n'));
  let failures = $state<Record<string, boolean>>({});
  const current = $derived(sources.find(source => !failures[source]));
  $effect(() => { void sourceKey; failures = {}; });
</script>

<span class="artwork">
  {#if current}
    {#key current}<img src={current} {alt} decoding="async" loading={eager ? 'eager' : 'lazy'}
      referrerpolicy="no-referrer"
      onload={event => {
        const img = event.currentTarget as HTMLImageElement;
        if (img.naturalWidth === 120 && img.naturalHeight === 90 && sources.length > 1) {
          const failed = img.getAttribute('src');
          if (failed) failures[failed] = true;
        }
      }}
      onerror={event => {
        const failed = event.currentTarget.getAttribute('src');
        if (failed) failures[failed] = true;
      }} />{/key}
  {:else}
    <span class="artwork-placeholder" aria-hidden="true"><Disc3 size={23}/></span>
  {/if}
</span>

<style>
  .artwork { display: grid; width: 100%; height: 100%; min-width: 0; min-height: 0; place-items: center; overflow: hidden; }
  img { width: 100%; height: 100%; min-height: 0; object-fit: cover; display: block; }
  .artwork-placeholder { color: var(--muted); display: grid; place-items: center; }
</style>
