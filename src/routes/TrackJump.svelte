<script lang="ts">
  import { Target } from '@lucide/svelte';
  import { onMount } from 'svelte';
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  let {label='返回当前歌曲'}:{label?:string}=$props();
  let slot:HTMLElement;
  let target:HTMLElement|null=null;
  let hiddenTrack=$state(false);
  onMount(()=>{
    const list=slot.closest('.queue,.collection,.music-library');
    if (!list) return;
    const intersection=new IntersectionObserver(entries=>{
      const row=entries.find(entry=>entry.target===target);
      hiddenTrack=!!row && !row.isIntersecting && !!(target?.getClientRects().length) && list.clientHeight>0;
    },{root:list});
    const find=()=>{
      const next=list.querySelector<HTMLElement>('[data-playing-row="true"]');
      if (next===target) return;
      intersection.disconnect();hiddenTrack=false;target=next;
      if (next) intersection.observe(next);
    };
    const mutation=new MutationObserver(find);
    mutation.observe(list,{subtree:true,childList:true,attributes:true,attributeFilter:['data-playing-row']});
    find();
    return ()=>{mutation.disconnect();intersection.disconnect();};
  });
</script>

<div class="track-jump" bind:this={slot}>
  {#if hiddenTrack}<button class="pill" onclick={()=>target?.scrollIntoView({block:'center',behavior:matchMedia('(prefers-reduced-motion: reduce)').matches?'auto':'smooth'})}>
    <Target size={15}/> {t(label)}</button>{/if}
</div>
