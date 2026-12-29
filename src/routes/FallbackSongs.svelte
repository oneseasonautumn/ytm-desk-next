<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { tick, untrack } from 'svelte';
  type Song = {id:string;title:string;detail:string;cover?:string};
  type Entry = Song & {video?:string;videoTitle?:string;channel?:string;status:'pending'|'manual'|'confirmed'|'unmatched'};
  type Rows = Record<string,Entry>;
  let { current, queue, playing, failures = [], mini = false }: {failures?:(string|null|undefined)[];mini?:boolean;current?:Song|null;queue?:(Song|null)[];playing:boolean} = $props();
  let dialog: HTMLDialogElement;
  let rows = $state<Rows>({});
  let clicked = $state<Song | null>(null);
  let original = $state('');
  let replacement = $state('');
  let message = $state('');
  let busy = $state(false);
  let hidden = $state('');
  let revision = 0;
  let replacementField: HTMLInputElement;
  let failedId = $state('');
  let lastAttempt = 0;
  let waiting = '';

  function openFailure(id:string) {
    if (busy || dialog.open) {
      if (id !== original || !dialog.open) waiting = id;
      return;
    }
    show(id);
    failedId = id;
    void tick().then(() => {
      if (dialog.open && failedId === id) {
        dialog.scrollTop = 0;
        replacementField.focus();
      }
    });
  }
  function showWaiting() {
    if (!waiting || busy || dialog.open) return;
    const id = waiting;
    waiting = '';
    openFailure(id);
  }
  $effect(() => {
    const attempts = failures.map(text => text?.match(/\[manual-fallback:([\w-]{11}):(\d+)\]$/))
      .filter((m): m is RegExpMatchArray => !!m)
      .sort((a,b) => Number(b[2]) - Number(a[2]));
    const match = attempts[0];
    if (match && Number(match[2]) > lastAttempt) {
      lastAttempt = Number(match[2]);
      untrack(() => openFailure(match[1]));
    }
  });
  const active = $derived(current ? rows[current.id] : undefined);
  const choices = $derived.by(() => {
    const songs=new Map<string,Song>();
    for(const song of [clicked,current,...(queue??[]),...Object.values(rows)]) {
      if(song && /^[\w-]{11}$/.test(song.id) && !songs.has(song.id)) songs.set(song.id,song);
    }
    return songs;
  });
  function videoId(input:string) {
    const v=input.trim();
    if(/^[\w-]{11}$/.test(v)) return v;
    try {
      const url=new URL(v);
      if(!['https:','http:'].includes(url.protocol)) return '';
      const parts=url.pathname.split('/');
      if(url.hostname==='youtu.be') return parts[1];
      if(!['youtube.com','music.youtube.com','www.youtube.com','m.youtube.com'].includes(url.hostname)) return '';
      if(url.pathname==='/watch') return url.searchParams.get('v')??'';
      if(['embed','shorts','live'].includes(parts[1])) return parts[2]??'';
    } catch {}
    return '';
  }
  async function refresh() {
    const token=++revision;
    try {
      const data=await invoke<Rows>('fallback_songs',{action:'list',song:null,video:null});
      if(token===revision) rows=data;
    } catch(e) { if(token===revision) message=String(e); }
  }
  const playingId=$derived(playing ? current?.id : undefined);
  $effect(()=>{
    const id=playingId;
    if(id) untrack(()=>{void refresh()});
  });
  export function editSong(song:Song) {
    show(song.id);
    clicked={id:song.id,title:song.title,detail:song.detail||'',cover:song.cover||''};
    void tick().then(() => {
      if (dialog.open && original===song.id) {
        dialog.scrollTop=0;
        replacementField.focus();
      }
    });
  }
  export function show(id=current?.id??'') {
    clicked=null;
    failedId=''; original=id; replacement=''; message='';
    if(!dialog.open) dialog.showModal();
    void refresh();
  }
  async function change(action:string, song:Song, video:string) {
    if(busy) return;
    if(!/^[\w-]{11}$/.test(video)||video===song.id) {message='Enter a different YouTube video link or ID.';return;}
    busy=true;message='';++revision;
    try {
      const data=await invoke<Rows>('fallback_songs',{action,song:{id:song.id,title:song.title,detail:song.detail,cover:song.cover??''},video});
      ++revision;rows=data;
      if(action==='manual') {replacement='';failedId='';if(waiting===song.id) waiting='';}
      message=action==='reject'?'Rejected. Replay the song to search again or add a replacement.':'Saved. Changes apply on the next play.';
    } catch(e) {
      message=String(e);
      if(!dialog.open) dialog.showModal();
    } finally {busy=false;showWaiting();}
  }
  function save(event:SubmitEvent) {
    event.preventDefault();
    const id=videoId(original);
    if(!/^[\w-]{11}$/.test(id)) {message='Choose a song or enter its YouTube Music link or ID.';return;}
    void change('manual',choices.get(id)??{id,title:id,detail:''},videoId(replacement));
  }
</script>

{#if !mini && active?.status==='pending' && playing && active.video && hidden!==active.id+active.video}
  {@const row=active}
  <aside class="review" aria-label="Review fallback">
    <strong>Is this the correct recording for {current?.title}?</strong>
    <small>{row.videoTitle||row.video} · {row.channel||'YouTube'}</small>
    <div>
      <button disabled={busy} onclick={()=>change('confirm',row,row.video!)}>Yes</button>
      <button disabled={busy} onclick={()=>show(row.id)}>Review / replace</button>
      <button onclick={()=>hidden=row.id+row.video}>Later</button>
    </div>
  </aside>
{/if}
<dialog onclose={showWaiting} bind:this={dialog} aria-label="Fallback Songs">
  <header><h2>Fallback Songs</h2><button onclick={()=>dialog.close()}>Close</button></header>
  {#if failedId && original===failedId}
    <p class="failed" role="alert">No playable match for <strong>{choices.get(failedId)?.title || failedId}</strong>. Paste a replacement YouTube link or video ID below.</p>
  {/if}
  <form onsubmit={save}>
    <label>Original song
      <select disabled={busy} value={choices.has(original)?original:''} onchange={e=>original=e.currentTarget.value}>
        <option value="">Enter a YouTube Music link or ID</option>
        {#each [...choices.values()] as item (item.id)}
          <option value={item.id}>{item.title} · {item.detail}</option>
        {/each}
      </select>
    </label>
    <input disabled={busy} aria-label="Original song link or ID" placeholder="Original song link or ID" bind:value={original} required/>
    {#if rows[original]?.video}
      <small>Current fallback · {rows[original].videoTitle || rows[original].video} {rows[original].channel || ''}</small>
    {/if}
    <label>Replacement recording
      <input bind:this={replacementField} disabled={busy} placeholder="Public YouTube link or video ID" bind:value={replacement} required/>
    </label>
    <small>Manual choices override title matching. Check the artist and recording before saving.</small>
    <button class="save" disabled={busy}>{busy?'Checking…':'Save fallback'}</button>
  </form>
  <p role="status">{message}</p>
  <header><strong>Saved and unmatched songs</strong><button disabled={busy} onclick={refresh}>Refresh</button></header>
  {#each Object.values(rows).reverse() as row (row.id)}
    <section>
      <strong>{choices.get(row.id)?.title||row.title} · {row.detail}</strong>
      <small>{row.status==='pending'?'Is this the right recording?':row.status==='unmatched'?'No match saved':row.status==='manual'?'Manual choice':'Confirmed'}</small>
      {#if row.video}<span>{row.videoTitle||row.video} {row.channel||''}</span><small>{row.video}</small>{/if}
      <div>
        {#if row.status==='pending'}<button disabled={busy} onclick={()=>change('confirm',row,row.video!)}>Yes, correct</button>{/if}
        {#if row.video}<button disabled={busy} onclick={()=>change('reject',row,row.video!)}>Reject</button>{/if}
        <button disabled={busy} onclick={()=>{original=row.id;replacement='';message='';dialog.scrollTop=0;}}>{row.video?'Replace':'Add fallback'}</button>
      </div>
    </section>
  {:else}<small>No fallback requests yet.</small>{/each}
</dialog>
<style>
  dialog,.review{color:var(--ink);background:var(--surface);border:1px solid var(--border);border-radius:16px;box-shadow:0 16px 50px #0004;padding:18px;overflow-wrap:anywhere;box-sizing:border-box}
  dialog{width:min(540px,94vw);max-height:86dvh;overflow:auto;margin:auto}
  .failed{padding:10px 12px;background:var(--card);border-left:3px solid var(--accent);color:var(--ink);border-radius:8px}
  dialog::backdrop{background:#0007}
  .review{position:fixed;z-index:55;right:18px;bottom:min(106px,21vh);width:min(390px,calc(100vw - 36px));max-height:46dvh;overflow:auto}
  header,div{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
  header{justify-content:space-between}h2{font-size:19px}
  section,form,label{display:grid;grid-template-columns:minmax(0,1fr);gap:8px}
  section,form{margin-top:12px;padding-block:12px;border-top:1px solid var(--border)}
  input,select,button{background:var(--card);color:var(--ink);border:1px solid var(--border);padding:8px;border-radius:9px;font:inherit;min-width:0}
  option{background:var(--surface);color:var(--ink)}
  button{font-size:13px}button:hover{background:var(--hover)}.save{background:var(--accent);color:var(--on-accent)}
  small,p{display:block;color:var(--muted);font-size:12px;margin:4px 0 8px}
</style>
