<script lang="ts">
  import LocalMusic from './LocalMusic.svelte';
  import ListeningStats from './ListeningStats.svelte';
  import Artwork from '../Artwork.svelte';
  import TrackJump from './TrackJump.svelte';
  import CollectionActions from './CollectionActions.svelte';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';
  import type { Cover } from '../artwork';
  import type { Translate } from '../i18n';
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  type Item = { id:string; title:string; detail:string; cover:string; coverAlternatives?:string[]; kind?:string };
  type Tab = 'playlists' | 'favorites' | 'history' | 'recap' | 'offline' | 'local' | 'stats';
  type Listening = {song:Item; last:number; count:number; year:number; annual:number};
  type LocalPlaylist = {id:string; name:string; tracks:Item[]};
  let {history,favorites,downloads,busy,downloading,smart,onsmart,onplay,onaccount,currentSong,jump,onqueue,ondownload,onfavorite,onlocal,onopenartist,tab = $bindable('playlists'),translate: t = (s: string) => s}:{
    history:Listening[]; favorites:Item[]; downloads:Item[]; busy:boolean; downloading:boolean;
    smart:boolean; onsmart:(value:boolean)=>void; onplay:(song:Item)=>void; onaccount:()=>void;
    currentSong?:Item|null; jump:boolean; tab?:Tab; onfavorite:(song:Item)=>void;
    onqueue:(songs:Item[], mode:'play'|'next'|'append', index?:number, shuffle?:boolean)=>void;
    ondownload:(songs:Item[])=>void;
    onlocal:(paths:string[],index:number,shuffle:boolean)=>void;
    onopenartist?:(idOrName:string, isId?:boolean, videoId?:string)=>void;
    translate?: Translate;
  } = $props();
  const tabs=[['playlists','保存的歌单'],['history','最近播放'],['recap','Recap'],['offline','离线音乐'],['favorites','本机收藏'],['local','本地音乐'],['stats','听歌统计']] as const;
  let cached=$state<Item[]>([]), remote=$state<Item[]>([]), selection=$state<Item|null>(null);
  let selectionArt=$state<Cover|null>(null);
  let tracks=$state<Item[]>([]), pending=$state(false), message=$state('');
  const localRecap=$derived(history.filter(h=>h.year===new Date().getFullYear()).sort((a,b)=>b.annual-a.annual).map(h=>h.song));
  const rows=$derived(tab==='offline'?downloads:tab==='history'?[...history].sort((a,b)=>b.last-a.last).map(h=>h.song):tab==='recap'?localRecap:tab==='favorites'?favorites:cached);
  const historyDays = $derived.by(() => {
    const days = new Map<string, Item[]>();
    if (tab !== 'history') return days;
    for (const entry of [...history].sort((a,b) => b.last-a.last)) {
      const day = new Date(entry.last).toLocaleDateString();
      const songs = days.get(day) ?? [];
      songs.push(entry.song);
      days.set(day,songs);
    }
    return days;
  });

  function cachedRows(key:string):Item[]{
    const prefix = key === 'lists' ? 'browser-library:' : 'browser-library-v3:';
    try {const rows=JSON.parse(localStorage.getItem(prefix+key)??'[]');return Array.isArray(rows)?rows:[]}
    catch {return []}
  }
  const playlistKey = 'desktop-local-playlists';
  let localLists = $state<LocalPlaylist[]>([]);
  let localId = $state('');
  let name = $state('');
  let confirmDelete = $state(false);
  let cloudHistoryMode = $state(false);
  let cloudHistory = $state<Item[]>([]);
  let cloudHistoryLoading = $state(false);
  let cloudHistoryError = $state('');
  async function loadCloudHistory() {
    cloudHistoryLoading = true;
    cloudHistoryError = '';
    try {
      cloudHistory = await invoke<Item[]>('account_history');
    } catch (e) {
      cloudHistoryError = String(e);
    } finally {
      cloudHistoryLoading = false;
    }
  }
  const local = $derived(tab === 'playlists' ? localLists.find(list => list.id === localId) : undefined);

  onMount(()=>{
    cached=cachedRows('lists').map(item=>({...item,kind:'playlist'}));
    const onPlaylistsSync = () => {
      cached = cachedRows('lists').map(item => ({ ...item, kind: 'playlist' }));
    };
    window.addEventListener('ytm-playlists-updated', onPlaylistsSync);
    window.dispatchEvent(new CustomEvent('ytm-request-playlist-sync'));
    try {
      const data = JSON.parse(localStorage.getItem(playlistKey) ?? '[]');
      if (Array.isArray(data)) localLists = data.filter(list => typeof list?.id === 'string' && typeof list.name === 'string' && Array.isArray(list.tracks));
    } catch {}
    return () => {
      window.removeEventListener('ytm-playlists-updated', onPlaylistsSync);
    };
  });

  function storeLists(next: LocalPlaylist[]) {
    try {
      localStorage.setItem(playlistKey, JSON.stringify(next));
      localLists = next;
      message = '';
      return true;
    } catch {
      message = '无法保存本机歌单。';
      return false;
    }
  }

  function editList(event: SubmitEvent) {
    event.preventDefault();
    const title = name.trim();
    if (!title) return;
    if (local) {
      storeLists(localLists.map(list => list.id === localId ? {...list, name:title} : list));
    } else {
      const entry = {id:crypto.randomUUID(), name:title, tracks:[]};
      if (storeLists([...localLists, entry])) openLocal(entry);
    }
  }

  function openLocal(list: LocalPlaylist) {
    selection = null;
    localId = list.id;
    name = list.name;
    confirmDelete = false;
  }

  function closeLocal() { localId = ''; name = ''; confirmDelete = false; }

  function saveTracks(next: Item[]) {
    storeLists(localLists.map(list => list.id === localId ? {...list, tracks:next} : list));
  }

  function addCurrent() {
    if (local && currentSong && !local.tracks.some(track => track.id === currentSong?.id)) saveTracks([...local.tracks, currentSong]);
  }

  function moveTrack(index: number, shift: number) {
    if (!local || index + shift < 0 || index + shift >= local.tracks.length) return;
    const next = [...local.tracks];
    const [track] = next.splice(index, 1);
    next.splice(index + shift, 0, track);
    saveTracks(next);
  }
  async function loadAccount(){
    if(pending||tab==='offline')return;
    pending=true;message='';remote=[];
    try {
      const shelves=await invoke<{items:Item[]}[]>('account_home',{library:tab});
      const unique=new Map<string,Item>();
      for(const shelf of shelves)for(const item of shelf.items)unique.set(item.id,item);
      remote=[...unique.values()];
      if(!remote.length)message='这个账号分类暂时没有可显示的内容。';
    } catch(e){message=String(e)}
    finally{pending=false}
  }
  let trackFilter = $state('');
  let loadingMoreTracks = $state(false);
  let chooseToken = 0;
  const filteredSelectionTracks = $derived.by(() => {
    const q = trackFilter.trim().toLowerCase();
    if (!q) return tracks;
    return tracks.filter(t => t.title.toLowerCase().includes(q) || (t.detail || '').toLowerCase().includes(q));
  });
  const filteredLocalTracks = $derived.by(() => {
    if (!local) return [];
    const q = trackFilter.trim().toLowerCase();
    if (!q) return local.tracks;
    return local.tracks.filter(t => t.title.toLowerCase().includes(q) || (t.detail || '').toLowerCase().includes(q));
  });
  async function choose(item:Item,readPrivate=false){
    if(!item.kind||item.kind==='song'){onplay(item);return}
    const id=item.id.replace(/^VL/,'');
    const tok = ++chooseToken;
    selection=item;selectionArt=null;message='';trackFilter='';loadingMoreTracks=false;tracks=cachedRows(id);
    if(tracks.length&&!readPrivate)return;
    pending=true;
    const reqId = item.kind==='album' ? item.id : 'VL'+id;
    try {
      if (readPrivate) {
        tracks=await invoke<Item[]>('mobile_library',{playlist:id});
      } else {
        try {
          type PageRes = Cover & { headerArtist?: string; tracks: Item[]; continuation?: string | null };
          const page1 = await invoke<PageRes>('collection_page', { id: reqId });
          if (tok !== chooseToken) return;
          selectionArt = page1;
          tracks = page1.tracks;
          pending = false;
          if (page1.continuation && tracks.length) {
            loadingMoreTracks = true;
            let nextTok: string | null | undefined = page1.continuation;
            let pages = 0;
            const seen = new Set<string>();
            while (nextTok && pages < 24 && !seen.has(nextTok) && tok === chooseToken) {
              seen.add(nextTok);
              try {
                const more: PageRes = await invoke<PageRes>('collection_page', {
                  id: reqId,
                  continuation: nextTok,
                  headerArtist: page1.headerArtist || '',
                });
                if (tok !== chooseToken) return;
                if (!more.tracks.length) break;
                tracks = [...tracks, ...more.tracks];
                nextTok = more.continuation;
                pages++;
              } catch { break; }
            }
            if (tok === chooseToken) loadingMoreTracks = false;
          }
        } catch {
          tracks=[];
        }
      }
      if(tok !== chooseToken) return;
      if(!tracks.length){
        tracks=await invoke<Item[]>('account_collection',{id:reqId});
      }
      if(tok !== chooseToken) return;
      if(tracks.length){try{localStorage.setItem('browser-library-v3:'+id,JSON.stringify(tracks))}catch{}}
      if(!tracks.length)message='没有读取到曲目。';
    }catch(e){if(tok === chooseToken) message=String(e)}
    finally{if(tok === chooseToken) { pending=false; loadingMoreTracks=false; }}
  }
</script>

<div class="music-library">
  {#if jump && currentSong}<TrackJump/>{/if}
  <div class="lib-head">
    <h1>{t('音乐库')}</h1>
    <div class="lib-head-actions">
      <button class="lib-pill-btn" onclick={onaccount}>{t('账号与歌单同步')}</button>
      {#if tab === 'playlists'}
        <button class="lib-pill-btn primary" disabled={pending} onclick={loadAccount}>{t('读取账号内容')}</button>
      {/if}
    </div>
  </div>
  <nav class="lib-pills" aria-label={t('音乐库')}>
    {#each tabs as [id,label]}<button aria-pressed={tab===id} disabled={pending} onclick={()=>{tab=id;selection=null;closeLocal();remote=[];message='';if(id==='playlists')cached=cachedRows('lists').map(item=>({...item,kind:'playlist'}));}}>{t(label)}</button>{/each}
  </nav>
  {#if tab === 'local'}
    <LocalMusic {busy} onplay={onlocal}/>
  {:else if tab === 'stats'}
    <ListeningStats/>
  {:else if local}
    <button onclick={closeLocal}>{t('‹ 返回')}</button>
    <div class="selection-header"><span class="playlist-glow" aria-hidden="true"><Artwork item={local.tracks.find(track=>track.cover)}/></span><h2>{local.name}</h2></div>
    <form class="local-actions" onsubmit={editList}>
      <input aria-label="歌单名称" maxlength="80" bind:value={name} required/>
      <button type="submit">{t('重命名')}</button>
      <button type="button" disabled={!currentSong || local.tracks.some(track => track.id === currentSong?.id)} onclick={addCurrent}>{t('添加当前歌曲')}</button>
      <button type="button" onclick={() => confirmDelete = true}>{t('删除歌单')}</button>
      {#if confirmDelete}
        <button type="button" onclick={() => { if (storeLists(localLists.filter(list => list.id !== localId))) closeLocal(); }}>确认删除「{local.name}」</button>
        <button type="button" onclick={() => confirmDelete = false}>{t('取消')}</button>
      {/if}
    </form>
    {#if local.tracks.length}
      {@render collectionActions(filteredLocalTracks)}
      <div class="playlist-filter-bar">
        <input type="search" placeholder={t('在歌单内搜索歌曲或歌手…')} bind:value={trackFilter} />
        {#if trackFilter.trim()}<small>{filteredLocalTracks.length} / {local.tracks.length}</small>{/if}
      </div>
    {/if}
    <ol>
      {#each filteredLocalTracks as item, index (item.id)}
        <li class="editable-track" data-playing-row={item.id===currentSong?.id}>
          <button
            class="track-title"
            disabled={busy}
            use:contextTrigger={() => coords => showTrackContextMenu(coords, item)}
            onclick={() => onqueue(filteredLocalTracks,'play',index)}
          ><span class="list-cover"><Artwork {item}/></span><span><strong>{item.title}</strong><small>{item.detail}</small></span></button>
          {#if !trackFilter.trim()}
            <button disabled={index === 0} aria-label={'上移 ' + item.title} onclick={() => moveTrack(index,-1)}>↑</button>
            <button disabled={index === local.tracks.length - 1} aria-label={'下移 ' + item.title} onclick={() => moveTrack(index,1)}>↓</button>
          {/if}
          <button aria-label={'移除 ' + item.title} onclick={() => saveTracks(local?.tracks.filter(track => track.id !== item.id) ?? [])}>×</button>
        </li>
      {:else}<li>{t(trackFilter.trim() ? '没有找到匹配的曲目' : '这是空歌单。')}</li>{/each}
    </ol>
  {:else if selection}
    <button disabled={pending} onclick={()=>{selection=null;message='';trackFilter='';chooseToken++;}}>{t('‹ 返回')}</button>
    {#if selection.kind==='playlist'}<button disabled={pending} onclick={()=>selection&&choose(selection,true)}>{t('用登录会话读取曲目')}</button>{/if}
    <div class="selection-header">
      <span class="playlist-glow" aria-hidden="true"><Artwork item={selectionArt??selection}/></span>
      <span class="selection-cover"><Artwork item={selectionArt?.cover ? selectionArt : selection} fallback={selectionArt?.cover ? selection : tracks.find(item=>item.cover)} eager /></span>
      <h2>{selection.title}</h2>
    </div>
    {#if tracks.length}
      {@render collectionActions(filteredSelectionTracks)}
      <div class="playlist-filter-bar">
        <input type="search" placeholder={t('在歌单内搜索歌曲或歌手…')} bind:value={trackFilter} />
        <small>{trackFilter.trim() ? `${filteredSelectionTracks.length} / ${tracks.length}` : `${tracks.length}`}{loadingMoreTracks ? ` · ${t('正在加载更多…')}` : ''}</small>
      </div>
    {/if}
    {@render list(filteredSelectionTracks,true)}
  {:else}
    {#if tab === 'playlists'}
      <div class="lib-sec-head">
        <h2>{t('本机歌单')}</h2>
        <form class="local-actions" onsubmit={editList}>
          <input aria-label={t('新歌单名称')} placeholder={t('歌单名称')} maxlength="80" bind:value={name} required/>
          <button type="submit">+ {t('新建歌单')}</button>
        </form>
      </div>
      {#if localLists.length}
        <div class="lib-grid">
          {#each localLists as list (list.id)}
            <button class="lib-card" onclick={() => openLocal(list)}>
              <span class="lib-card-art"><Artwork item={list.tracks.find(tr => tr.cover)} /></span>
              <strong>{list.name}</strong>
              <small>{list.tracks.length} {t('首')}</small>
            </button>
          {/each}
        </div>
      {/if}
      <h2>{t('账号歌单')}</h2>
    {/if}
    {#if tab==='offline'}
      <label class="smart-check"><input type="checkbox" checked={smart} onchange={e=>onsmart(e.currentTarget.checked)}/> {t('智能下载')}</label>
      <p>{t('应用打开时自动保存播放过两次的歌曲，最多 25 首。')}</p>
    {/if}
    {#if remote.length}
      <div class="lib-grid">
        {#each remote as item (item.id)}
          <button
            class="lib-card"
            disabled={pending||busy}
            use:contextTrigger={() => coords => showCollectionContextMenu(coords, item, { onOpen: () => choose(item) })}
            onclick={() => choose(item)}
          >
            <span class="lib-card-art"><Artwork {item} /></span>
            <strong>{item.title}</strong>
            <small>{item.detail}</small>
          </button>
        {/each}
      </div>
    {/if}
    {#if tab === 'history'}
      <div class="lib-sec-head" style="margin-bottom:10px">
        <div style="display:flex;gap:8px;align-items:center">
          <button class="lib-pill-btn" aria-pressed={!cloudHistoryMode} onclick={() => { cloudHistoryMode = false; }}>{t('本机记录')}</button>
          <button class="lib-pill-btn" aria-pressed={cloudHistoryMode} onclick={() => { cloudHistoryMode = true; if (!cloudHistory.length) void loadCloudHistory(); }}>{t('账号记录 (云端)')}</button>
        </div>
        {#if cloudHistoryMode}
          <button class="lib-pill-btn" disabled={cloudHistoryLoading} onclick={() => void loadCloudHistory()}>{t(cloudHistoryLoading ? '正在读取…' : '刷新')}</button>
        {/if}
      </div>
    {/if}
    {#if tab === 'history' && cloudHistoryMode}
      {#if cloudHistoryLoading}
        <p role="status">{t('正在读取…')}</p>
      {:else if cloudHistoryError}
        <p role="status">{cloudHistoryError}</p>
      {:else if cloudHistory.length}
        {@render list(cloudHistory, true)}
      {:else}
        <p>{t('暂无本机记录。')}</p>
      {/if}
    {:else if rows.length}
      {#if tab==='history'}
        {#each [...historyDays] as [date,items] (date)}<h2>{date}</h2>{@render list(items)}{/each}
      {:else}
        {#if tab==='recap'}<h2>{t('本机记录')}</h2>{/if}
        {#if tab==='favorites'}{@render collectionActions(rows)}{/if}
        {@render list(rows,tab==='offline'||tab==='favorites')}
      {/if}
    {:else if !pending&&!remote.length}<p>{t(tab==='offline'?'暂无已下载歌曲。':tab==='playlists'?'登录或同步后可在这里查看歌单。':tab==='favorites'?'暂无收藏。可在正在播放页或搜索结果中收藏歌曲。':'暂无本机记录。')}</p>{/if}
  {/if}
  {#if pending}<p role="status">{t('正在读取…')}</p>{:else if message}<p role="status">{t(message)}</p>{/if}
</div>

{#snippet collectionActions(items:Item[])}
  <CollectionActions busy={busy||pending} {downloading} play={() => onqueue(items,'play')} shuffle={() => onqueue(items,'play',undefined,true)}
    next={() => onqueue(items,'next')} append={() => onqueue(items,'append')} download={() => ondownload(items)}/>
{/snippet}

{#snippet list(items:Item[], sequence = false)}
  <ol>{#each items as item, index}
    {@const isCol = item.kind && item.kind !== 'song'}
    <li class:editable-track={tab==='favorites'} data-playing-row={item.id===currentSong?.id}><button
      class="track-title"
      disabled={pending||busy}
      use:contextTrigger={() => coords => isCol ? showCollectionContextMenu(coords, item, { onOpen: () => choose(item) }) : showTrackContextMenu(coords, item)}
      onclick={()=>sequence ? onqueue(items,'play',index) : choose(item)}
    ><span class="list-cover"><Artwork item={item}/></span>
      <span><strong>{item.title}</strong>{#if !isCol && item.detail && onopenartist}<small class="artist-link" role="button" tabindex="0" onclick={e => { e.stopPropagation(); onopenartist(item.detail.split(/\s*[•·,、]\s*/)[0].trim(), false, /^[\w-]{11}$/.test(item.id) ? item.id : undefined); }} onkeydown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); onopenartist(item.detail.split(/\s*[•·,、]\s*/)[0].trim(), false, /^[\w-]{11}$/.test(item.id) ? item.id : undefined); } }}>{item.detail}</small>{:else}<small>{item.detail}</small>{/if}</span></button>
      {#if tab==='favorites'}<button aria-label={'取消收藏 ' + item.title} onclick={() => onfavorite(item)}>×</button>{/if}
    </li>
  {/each}</ol>
{/snippet}

<style>
  .music-library{overflow:auto;height:100%;padding:12px var(--pad) 24px}
  .lib-head{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;margin-bottom:14px}
  .lib-head h1{margin:0}
  .lib-head-actions{display:flex;gap:8px;flex-wrap:wrap}
  .lib-pill-btn{border-radius:999px;padding:7px 14px;font-size:13px;font-weight:600}
  .lib-pill-btn.primary{background:var(--accent);color:var(--on-accent);border-color:transparent}
  .lib-sec-head{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;margin:4px 0 10px}
  .lib-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(154px,1fr));gap:16px 14px;margin:10px 0 22px}
  .lib-card{display:flex;flex-direction:column;align-items:stretch;text-align:left;padding:6px;border-radius:14px;border:1px solid transparent;background:transparent;gap:6px;min-width:0}
  .lib-card:hover:enabled{background:var(--hover);border-color:var(--border)}
  .lib-card-art{display:block;width:100%;aspect-ratio:1;border-radius:11px;overflow:hidden;background:var(--card)}
  .lib-card strong{font-size:13.5px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
  .lib-card small{font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
  .smart-check{display:inline-flex;align-items:center;gap:8px;font-weight:600;margin:4px 0}
  h1{margin:0 0 14px}h2{font-size:18px;margin:14px 0 8px}
  nav{display:flex;flex-wrap:wrap;gap:8px;margin-bottom:16px}
  nav button{border-radius:999px;padding:7px 14px;font-size:13px}
  button{font:inherit;color:inherit;border:1px solid var(--border);background:var(--card);border-radius:12px;padding:8px 12px;cursor:pointer}
  li button:hover:enabled {background:var(--hover)}
  [aria-pressed=true]{background:var(--accent);color:var(--on-accent)}
  button:disabled{opacity:.55}
  ol{list-style:none;padding:0}li button{width:100%;display:flex;align-items:center;gap:12px;text-align:left;margin:3px 0}
  .list-cover{display:block;height:46px;width:46px;flex:none;border-radius:7px;overflow:hidden;background:var(--selected)}small{display:block;color:var(--muted)}
  .selection-header{display:flex;align-items:center;gap:13px;margin:10px 0}
  .selection-header h2{margin:0;overflow-wrap:anywhere}
  .selection-cover{display:block;width:76px;aspect-ratio:1;flex:none;overflow:hidden;border-radius:10px;background:var(--card)}
  p{color:var(--muted)}
  .local-actions{display:flex;flex-wrap:wrap;gap:6px;margin:10px 0}
  .local-actions input{font:inherit;min-width:0;padding:7px 10px;background:var(--card);color:inherit;border:1px solid var(--border);border-radius:10px}
  .editable-track{display:flex;align-items:center;gap:5px}
  .editable-track button{width:auto;flex:none}
  .editable-track .track-title{flex:1;min-width:0;overflow-wrap:anywhere}
  .playlist-filter-bar{display:flex;align-items:center;gap:10px;margin:8px 0 10px}
  .playlist-filter-bar input{flex:1;max-width:360px;font:inherit;font-size:13px;padding:7px 12px;background:var(--card);color:inherit;border:1px solid var(--border);border-radius:999px;outline:none}
  .playlist-filter-bar input:focus{border-color:var(--accent)}
  .playlist-filter-bar small{font-size:12px;color:var(--muted);white-space:nowrap}
</style>
