<script lang="ts">
  import LocalMusic from './LocalMusic.svelte';
  import ListeningStats from './ListeningStats.svelte';
  import Artwork from '../Artwork.svelte';
  import TrackJump from './TrackJump.svelte';
  import CollectionActions, { type OfflineBatchProgress } from './CollectionActions.svelte';
  import { CheckCircle2 } from '@lucide/svelte';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';
  import { writeCollectionCache } from './storage-quota';
  import type { Cover } from '../artwork';
  import type { Translate } from '../i18n';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  type Item = { id:string; title:string; detail:string; cover:string; localCover?:string; coverAlternatives?:string[]; kind?:string };
  type OfflineSnapshot = {
    playlists?: Item[];
    playlistTracks?: Record<string, Item[]>;
  };
  type Tab = 'playlists' | 'favorites' | 'history' | 'recap' | 'offline' | 'local' | 'stats';
  type Listening = {song:Item; last:number; count:number; year:number; annual:number};
  type LocalPlaylist = {id:string; name:string; tracks:Item[]};
  let {history,favorites,downloads,busy,downloading,smart,smartMaxTracks = 100,smartRunning = false,onRunSmartNow,onsmart,onplay,onaccount,currentSong,jump,onqueue,ondownload,onfavorite,onlocal,onopenartist,onback,isOffline = false,isWeakNetwork = false,downloadedIds,batchProgress = null,onCancelDownload,tab = $bindable('playlists'),localId = $bindable(''),selection = $bindable<Item | null>(null),translate: t = (s: string) => s}:{
    history:Listening[]; favorites:Item[]; downloads:Item[]; busy:boolean; downloading:boolean;
    smart:boolean; smartMaxTracks?:number; smartRunning?:boolean; onRunSmartNow?:()=>void; onsmart:(value:boolean)=>void; onplay:(song:Item)=>void; onaccount:()=>void;
    currentSong?:Item|null; jump:boolean; tab?:Tab; localId?:string; selection?:Item|null; onfavorite:(song:Item)=>void;
    onqueue:(songs:Item[], mode:'play'|'next'|'append', index?:number, shuffle?:boolean)=>void;
    ondownload:(songs:Item[])=>void;
    onlocal:(paths:string[],index:number,shuffle:boolean)=>void;
    onopenartist?:(idOrName:string, isId?:boolean, videoId?:string)=>void;
    onback?:()=>void;
    isOffline?: boolean;
    isWeakNetwork?: boolean;
    downloadedIds?: ReadonlySet<string>;
    batchProgress?: OfflineBatchProgress | null;
    onCancelDownload?: () => void;
    translate?: Translate;
  } = $props();
  const dlIds = $derived(downloadedIds ?? new Set(downloads.map(d => d.id)));
  let offlineOnlyFilter = $state(false);
  let snapshotTracks = $state<Record<string, Item[]>>({});
  const tabs=[['playlists','保存的歌单'],['history','最近播放'],['recap','Recap'],['offline','离线音乐'],['favorites','本机收藏'],['local','本地音乐'],['stats','听歌统计']] as const;
  let cached=$state<Item[]>([]), remote=$state<Item[]>([]);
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
  let name = $state('');
  let confirmDelete = $state(false);
  let cloudHistoryMode = $state(false);
  let cloudHistory = $state<Item[]>([]);
  let cloudHistoryLoading = $state(false);
  let cloudHistoryError = $state('');
  async function loadCloudHistory() {
    if (isOffline) {
      cloudHistoryError = t('当前处于离线模式，已为您展示本机缓存内容。');
      return;
    }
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
    if (isTauri()) {
      void invoke<OfflineSnapshot>('load_offline_library_snapshot')
        .then(snap => {
          if (snap?.playlistTracks && typeof snap.playlistTracks === 'object') {
            snapshotTracks = snap.playlistTracks;
          }
          if (!cached.length && Array.isArray(snap?.playlists) && snap.playlists.length) {
            cached = snap.playlists.map(item => ({ ...item, kind: 'playlist' }));
          }
        })
        .catch(() => {});
    }
    const onPlaylistsSync = () => {
      cached = cachedRows('lists').map(item => ({ ...item, kind: 'playlist' }));
    };
    window.addEventListener('ytm-playlists-updated', onPlaylistsSync);
    if (!isOffline) window.dispatchEvent(new CustomEvent('ytm-request-playlist-sync'));
    try {
      const data = JSON.parse(localStorage.getItem(playlistKey) ?? '[]');
      if (Array.isArray(data)) {
        localLists = data.filter(list => typeof list?.id === 'string' && typeof list.name === 'string' && Array.isArray(list.tracks));
        if (localId) {
          const found = localLists.find(list => list.id === localId);
          if (found) name = found.name;
        }
      }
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
    if (isOffline) {
      message = '当前处于离线模式，已为您展示本机缓存内容。';
      return;
    }
    pending=true;message='';
    try {
      const shelves=await invoke<{items:Item[]}[]>('account_home',{library:tab});
      const unique=new Map<string,Item>();
      for(const shelf of shelves)for(const item of shelf.items)unique.set(item.id,item);
      const nextRemote = [...unique.values()];
      if (nextRemote.length) {
        remote = nextRemote;
      } else if (!remote.length && !cached.length) {
        message = '这个账号分类暂时没有可显示的内容。';
      }
    } catch(e){
      // Cache-first: preserve already-displayed playlists on weak-network timeout
      message = (remote.length || cached.length || isWeakNetwork) ? '网络较弱，已继续显示缓存内容' : String(e);
    }
    finally{pending=false}
  }
  let trackFilter = $state('');
  let loadingMoreTracks = $state(false);
  let chooseToken = 0;
  let loadedSelectionId = '';
  let lastLocalId = '';
  $effect(() => {
    const sel = selection;
    if (!sel) {
      if (loadedSelectionId || pending || loadingMoreTracks) {
        chooseToken++;
        pending = false;
        loadingMoreTracks = false;
        message = '';
        trackFilter = '';
        offlineOnlyFilter = false;
      }
      loadedSelectionId = '';
      return;
    }
    if (sel.id !== loadedSelectionId) {
      loadedSelectionId = sel.id;
      void choose(sel);
    }
  });
  $effect(() => {
    const id = localId;
    if (id !== lastLocalId) {
      lastLocalId = id;
      const found = localLists.find(list => list.id === id);
      name = found ? found.name : '';
      confirmDelete = false;
      trackFilter = '';
      offlineOnlyFilter = false;
    }
  });
  const filteredSelectionTracks = $derived.by(() => {
    const q = trackFilter.trim().toLowerCase();
    return tracks.filter(tr => {
      if (offlineOnlyFilter && !dlIds.has(tr.id)) return false;
      if (!q) return true;
      return tr.title.toLowerCase().includes(q) || (tr.detail || '').toLowerCase().includes(q);
    });
  });
  const filteredLocalTracks = $derived.by(() => {
    if (!local) return [];
    const q = trackFilter.trim().toLowerCase();
    return local.tracks.filter(tr => {
      if (offlineOnlyFilter && !dlIds.has(tr.id)) return false;
      if (!q) return true;
      return tr.title.toLowerCase().includes(q) || (tr.detail || '').toLowerCase().includes(q);
    });
  });
  const filteredFavorites = $derived.by(() =>
    offlineOnlyFilter ? favorites.filter(tr => dlIds.has(tr.id)) : favorites
  );
  async function choose(item:Item,readPrivate=false){
    if(!item.kind||item.kind==='song'){onplay(item);return}
    const id=item.id.replace(/^VL/,'');
    const tok = ++chooseToken;
    loadedSelectionId = item.id;
    selection=item;selectionArt=null;message='';trackFilter='';offlineOnlyFilter=false;loadingMoreTracks=false;
    let initial = cachedRows(id);
    if (!initial.length) {
      const fromSnap = snapshotTracks[id] ?? snapshotTracks['VL' + id] ?? snapshotTracks[item.id];
      if (Array.isArray(fromSnap) && fromSnap.length) initial = fromSnap;
    }
    tracks = initial;
    if(tracks.length&&!readPrivate)return;
    if (isOffline) {
      if (!tracks.length) message = '当前处于离线模式，该歌单尚未缓存到本地。';
      return;
    }
    pending=true;
    const reqId = item.kind==='album' ? item.id : 'VL'+id;
    try {
      if (readPrivate) {
        const privTracks = await invoke<Item[]>('mobile_library',{playlist:id});
        if (tok !== chooseToken) return;
        tracks = privTracks;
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
          if (tok !== chooseToken) return;
          if (!tracks.length) tracks=[];
        }
      }
      if(tok !== chooseToken) return;
      if(!tracks.length){
        tracks=await invoke<Item[]>('account_collection',{id:reqId});
      }
      if(tok !== chooseToken) return;
      if(tracks.length){
        writeCollectionCache('browser-library-v3:'+id,tracks);
        snapshotTracks = { ...snapshotTracks, [id]: tracks };
        if (isTauri()) void invoke('save_offline_playlist_tracks', { playlistId: id, tracks, collection: item }).catch(() => {});
      }
      if(!tracks.length)message='没有读取到曲目。';
    }catch(e){if(tok === chooseToken) message = tracks.length ? '网络较弱，已继续显示缓存内容' : String(e)}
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
    {#each tabs as [id,label]}<button aria-pressed={tab===id} disabled={pending} onclick={()=>{tab=id;selection=null;closeLocal();remote=[];message='';offlineOnlyFilter=false;if(id==='playlists')cached=cachedRows('lists').map(item=>({...item,kind:'playlist'}));}}>{t(label)}</button>{/each}
  </nav>
  {#if tab === 'local'}
    <LocalMusic {busy} onplay={onlocal}/>
  {:else if tab === 'stats'}
    <ListeningStats/>
  {:else if local}
    <button onclick={() => { if (onback) onback(); else closeLocal(); }}>{t('‹ 返回')}</button>
    <div class="selection-header"><span class="playlist-glow" aria-hidden="true"><Artwork item={local.tracks.find(track=>track.cover)}/></span><h2>{local.name}</h2></div>
    <form class="local-actions" onsubmit={editList}>
      <input aria-label="歌单名称" maxlength="80" bind:value={name} required/>
      <button type="submit">{t('重命名')}</button>
      <button type="button" disabled={!currentSong || local.tracks.some(track => track.id === currentSong?.id)} onclick={addCurrent}>{t('添加当前歌曲')}</button>
      <button type="button" onclick={() => confirmDelete = true}>{t('删除歌单')}</button>
      {#if confirmDelete}
        <button type="button" onclick={() => { if (storeLists(localLists.filter(list => list.id !== localId))) closeLocal(); }}>{t(`确认删除「${local.name}」`)}</button>
        <button type="button" onclick={() => confirmDelete = false}>{t('取消')}</button>
      {/if}
    </form>
    {#if local.tracks.length}
      {@render collectionActions(filteredLocalTracks, local.tracks, true)}
      <div class="playlist-filter-bar">
        <input type="search" placeholder={t('在歌单内搜索歌曲或歌手…')} bind:value={trackFilter} />
        {#if trackFilter.trim() || offlineOnlyFilter}<small>{filteredLocalTracks.length} / {local.tracks.length}</small>{/if}
      </div>
    {/if}
    <ol>
      {#each filteredLocalTracks as item, index (item.id)}
        {@const isDownloaded = dlIds.has(item.id)}
        <li class="editable-track" class:offline-unavailable={isOffline && !isDownloaded} data-playing-row={item.id===currentSong?.id}>
          <button
            class="track-title"
            disabled={busy}
            use:contextTrigger={() => coords => showTrackContextMenu(coords, item)}
            onclick={() => onqueue(filteredLocalTracks,'play',index)}
          ><span class="list-cover"><Artwork {item}/></span><span class="track-meta"><strong>{item.title}{#if isDownloaded}<span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>{/if}</strong><small>{item.detail}</small></span></button>
          {#if !trackFilter.trim() && !offlineOnlyFilter}
            <button disabled={index === 0} aria-label={'上移 ' + item.title} onclick={() => moveTrack(index,-1)}>↑</button>
            <button disabled={index === local.tracks.length - 1} aria-label={'下移 ' + item.title} onclick={() => moveTrack(index,1)}>↓</button>
          {/if}
          <button aria-label={'移除 ' + item.title} onclick={() => saveTracks(local?.tracks.filter(track => track.id !== item.id) ?? [])}>×</button>
        </li>
      {:else}<li>{t(offlineOnlyFilter ? '此歌单中暂无已离线的歌曲。' : trackFilter.trim() ? '没有找到匹配的曲目' : '这是空歌单。')}</li>{/each}
    </ol>
  {:else if selection}
    <button disabled={pending} onclick={() => { if (onback) onback(); else { selection=null;message='';trackFilter='';chooseToken++; } }}>{t('‹ 返回')}</button>
    {#if selection.kind==='playlist'}<button disabled={pending} onclick={()=>selection&&choose(selection,true)}>{t('用登录会话读取曲目')}</button>{/if}
    <div class="selection-header">
      <span class="playlist-glow" aria-hidden="true"><Artwork item={selectionArt??selection}/></span>
      <span class="selection-cover"><Artwork item={selectionArt?.cover ? selectionArt : selection} fallback={selectionArt?.cover ? selection : tracks.find(item=>item.cover)} eager /></span>
      <h2>{selection.title}</h2>
    </div>
    {#if tracks.length}
      {@render collectionActions(filteredSelectionTracks, tracks, true)}
      <div class="playlist-filter-bar">
        <input type="search" placeholder={t('在歌单内搜索歌曲或歌手…')} bind:value={trackFilter} />
        <small>{trackFilter.trim() || offlineOnlyFilter ? `${filteredSelectionTracks.length} / ${tracks.length}` : `${tracks.length}`}{loadingMoreTracks ? ` · ${t('正在加载更多…')}` : ''}</small>
      </div>
    {/if}
    {#if tracks.length && !filteredSelectionTracks.length && offlineOnlyFilter}
      <p>{t('此歌单中暂无已离线的歌曲。')}</p>
    {:else}
      {@render list(filteredSelectionTracks,true)}
    {/if}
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
      <div style="display:flex;align-items:center;gap:12px;flex-wrap:wrap">
        <label class="smart-check"><input type="checkbox" checked={smart} onchange={e=>onsmart(e.currentTarget.checked)}/> {t('智能下载')}</label>
        {#if smart && onRunSmartNow}
          <button class="lib-pill-btn" disabled={smartRunning || isOffline} onclick={onRunSmartNow}>
            {t(smartRunning ? '正在智能下载…' : '立即执行智能下载')}
          </button>
        {/if}
      </div>
      <p>{t(`网络良好时自动缓存常听与收藏歌曲，上限 ${smartMaxTracks} 首（2 GiB），弱网与离线时自动暂停。`)}</p>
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
        {#if tab==='favorites'}
          {@render collectionActions(filteredFavorites, favorites, true)}
          {#if !filteredFavorites.length && offlineOnlyFilter}
            <p>{t('此歌单中暂无已离线的歌曲。')}</p>
          {:else}
            {@render list(filteredFavorites, true)}
          {/if}
        {:else}
          {@render list(rows, tab==='offline')}
        {/if}
      {/if}
    {:else if !pending&&!remote.length}
      {#if tab === 'playlists'}
        <div class="lib-signed-out">
          <p>{t('登录后即可同步你的个人歌单、赞过的音乐与专属推荐。')}</p>
          <button class="lib-pill-btn primary" onclick={onaccount}>{t('登录 YouTube Music')}</button>
        </div>
      {:else}
        <p>{t(tab==='offline'?'暂无已下载歌曲。':tab==='favorites'?'暂无收藏。可在正在播放页或搜索结果中收藏歌曲。':'暂无本机记录。')}</p>
      {/if}
    {/if}
  {/if}
  {#if pending}<p role="status">{t('正在读取…')}</p>{:else if message}<p role="status">{t(message)}</p>{/if}
</div>

{#snippet collectionActions(items:Item[], allItems:Item[] = items, allowOfflineFilter = false)}
  {@const offCount = allItems.filter(tr => dlIds.has(tr.id)).length}
  <CollectionActions
    busy={busy||pending}
    {downloading}
    {batchProgress}
    {onCancelDownload}
    {isOffline}
    translate={t}
    offlineOnly={allowOfflineFilter ? offlineOnlyFilter : false}
    onToggleOfflineOnly={allowOfflineFilter ? () => { offlineOnlyFilter = !offlineOnlyFilter; } : undefined}
    offlineCount={allowOfflineFilter ? offCount : undefined}
    totalCount={allowOfflineFilter ? allItems.length : undefined}
    play={() => onqueue(items,'play')}
    shuffle={() => onqueue(items,'play',undefined,true)}
    next={() => onqueue(items,'next')}
    append={() => onqueue(items,'append')}
    download={() => ondownload(allItems)}
  />
{/snippet}

{#snippet list(items:Item[], sequence = false)}
  <ol>{#each items as item, index}
    {@const isCol = item.kind && item.kind !== 'song'}
    {@const isDownloaded = !isCol && dlIds.has(item.id)}
    <li class:editable-track={tab==='favorites'} class:offline-unavailable={isOffline && !isCol && !isDownloaded} data-playing-row={item.id===currentSong?.id}><button
      class="track-title"
      disabled={pending||busy}
      use:contextTrigger={() => coords => isCol ? showCollectionContextMenu(coords, item, { onOpen: () => choose(item) }) : showTrackContextMenu(coords, item)}
      onclick={()=>sequence ? onqueue(items,'play',index) : choose(item)}
    ><span class="list-cover"><Artwork item={item}/></span>
      <span class="track-meta"><strong>{item.title}{#if isDownloaded}<span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>{/if}</strong>{#if !isCol && item.detail && onopenartist}<small class="artist-link" role="button" tabindex="0" onclick={e => { e.stopPropagation(); onopenartist(item.detail.split(/\s*[•·,、]\s*/)[0].trim(), false, /^[\w-]{11}$/.test(item.id) ? item.id : undefined); }} onkeydown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); onopenartist(item.detail.split(/\s*[•·,、]\s*/)[0].trim(), false, /^[\w-]{11}$/.test(item.id) ? item.id : undefined); } }}>{item.detail}</small>{:else}<small>{item.detail}</small>{/if}</span></button>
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
  .track-meta{min-width:0;display:flex;flex-direction:column;gap:2px}
  .track-meta strong{display:inline-flex;align-items:center;gap:6px;flex-wrap:wrap}
  .offline-badge{
    display:inline-flex;align-items:center;gap:3px;
    padding:1px 6px;border-radius:999px;font-size:11px;font-weight:600;
    color:var(--accent);background:color-mix(in srgb, var(--accent) 14%, transparent);
    border:1px solid color-mix(in srgb, var(--accent) 32%, transparent);
    flex:none;line-height:1.4;
  }
  .offline-unavailable{opacity:.45;transition:opacity .15s ease}
  .offline-unavailable:hover{opacity:.7}
  .lib-signed-out{display:flex;flex-direction:column;align-items:flex-start;gap:10px;padding:16px 18px;border-radius:14px;border:1px solid var(--border);background:var(--card);margin-top:8px}
  .lib-signed-out p{margin:0}
</style>
