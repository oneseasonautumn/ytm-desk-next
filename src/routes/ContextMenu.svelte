<script lang="ts">
  import { tick } from 'svelte';
  import Artwork from '../Artwork.svelte';
  import type { ContextMenuItem, ContextMenuRequest } from './context-menu';
  import {
    ArrowDown,
    ArrowUp,
    Ban,
    ChevronRight,
    Download,
    ExternalLink,
    FolderOpen,
    FolderPlus,
    Heart,
    Link2,
    ListEnd,
    ListPlus,
    Pin,
    Play,
    Radio,
    RefreshCw,
    Search,
    Shuffle,
    Trash2,
    UserRound,
  } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  let {
    request,
    favoriteIds,
    downloadedIds,
    playlists = [],
    translate: t = (s: string) => s,
    onplay,
    onshuffle,
    onqueuenext,
    onqueueappend,
    onradio,
    ontogglefavorite,
    onaddtoplaylist,
    onsyncplaylists,
    onshortcut,
    ondownload,
    oncopyshare,
    onopenweb,
    onfallback,
    onlyricsmanager,
    onopenartist,
    onblockartist,
    onremovequeue,
    onmovequeue,
    onclearupcoming,
    onclose,
  }: {
    request: ContextMenuRequest | null;
    favoriteIds: ReadonlySet<string>;
    downloadedIds: ReadonlySet<string>;
    playlists?: ContextMenuItem[];
    translate?: Translate;
    onplay: (item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) => void;
    onshuffle?: (item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) => void;
    onqueuenext: (item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) => void;
    onqueueappend: (item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) => void;
    onradio: (item: ContextMenuItem) => void;
    ontogglefavorite: (item: ContextMenuItem) => void;
    onaddtoplaylist?: (item: ContextMenuItem, playlist: ContextMenuItem) => void;
    onsyncplaylists?: () => void;
    onshortcut?: (item: ContextMenuItem) => void;
    ondownload: (item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) => void;
    oncopyshare: (item: ContextMenuItem, isCollection: boolean) => void;
    onopenweb: (item: ContextMenuItem, isCollection: boolean) => void;
    onfallback?: (item: ContextMenuItem) => void;
    onlyricsmanager: (item: ContextMenuItem) => void;
    onopenartist?: (item: ContextMenuItem, artist: string) => void;
    onblockartist: (artist: string) => void;
    onremovequeue: (index: number) => void;
    onmovequeue: (from: number, to: number) => void;
    onclearupcoming: () => void;
    onclose: () => void;
  } = $props();

  let menuEl = $state<HTMLDivElement>();
  let posX = $state(0);
  let posY = $state(0);
  let playlistPickerOpen = $state(false);
  const editablePlaylists = $derived(
    (playlists ?? []).filter(pl => pl?.id && pl.id !== 'VLLM' && pl.id !== 'LM')
  );

  function clampMenuPosition(anchorX: number, anchorY: number) {
    void tick().then(() => {
      if (!menuEl) return;
      const rect = menuEl.getBoundingClientRect();
      const pad = 10;
      const maxX = Math.max(pad, window.innerWidth - rect.width - pad);
      const maxY = Math.max(pad, window.innerHeight - rect.height - pad);
      posX = Math.max(pad, Math.min(anchorX, maxX));
      posY = Math.max(pad, Math.min(anchorY, maxY));
    });
  }

  $effect(() => {
    const req = request;
    playlistPickerOpen = false;
    if (!req) return;
    posX = req.x;
    posY = req.y;
    clampMenuPosition(req.x, req.y);
  });

  $effect(() => {
    void playlistPickerOpen;
    void editablePlaylists.length;
    if (!request) return;
    clampMenuPosition(posX, posY);
  });

  function primaryArtist(detail: string): string {
    return (detail ?? '')
      .split(/\s*[•·,]\s*/)[0]
      ?.replace(/\s*-\s*Topic$/i, '')
      .trim() || '';
  }

  function run(fn: () => void) {
    try {
      fn();
    } finally {
      onclose();
    }
  }
</script>

<svelte:window
  onkeydown={e => {
    if (request && e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }}
/>

{#if request}
  {@const req = request}
  {@const item = req.item}
  {@const isTrackId = /^[\w-]{11}$/.test(item.id)}
  {@const isFav = !req.isCollection && favoriteIds.has(item.id)}
  {@const isSaved = !req.isCollection && downloadedIds.has(item.id)}
  {@const artist = primaryArtist(item.detail)}

  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="ctx-backdrop"
    onpointerdown={e => {
      if (e.target === e.currentTarget) onclose();
    }}
    oncontextmenu={e => {
      e.preventDefault();
      if (e.target === e.currentTarget) onclose();
    }}
  >
    <div
      bind:this={menuEl}
      class="ctx-menu"
      role="menu"
      aria-label={item.title}
      style:left={`${posX}px`}
      style:top={`${posY}px`}
    >
      <div class="ctx-header">
        <span class="ctx-art"><Artwork {item} /></span>
        <div class="ctx-meta">
          <strong>{item.title}</strong>
          <small>{item.detail || t(req.isCollection ? '专辑 / 歌单' : '歌曲')}</small>
        </div>
      </div>

      <div class="ctx-sep"></div>

      {#if req.isCollection}
        {#if req.onOpen}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => req.onOpen?.())}>
            <FolderOpen size={15} /><span>{t('打开详情')}</span>
          </button>
        {/if}
        <div class="ctx-split-row">
          <button class="ctx-item ctx-split-main" role="menuitem" onclick={() => run(() => onplay(item, req.collectionTracks))}>
            <Play size={15} /><span>{t('立即播放全部')}</span>
          </button>
          {#if onshuffle}
            <button class="ctx-item ctx-split-sub" role="menuitem" title={t('随机播放')} aria-label={t('随机播放')} onclick={() => run(() => onshuffle(item, req.collectionTracks))}>
              <Shuffle size={15} />
            </button>
          {/if}
        </div>
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onqueuenext(item, req.collectionTracks))}>
          <ListPlus size={15} /><span>{t('下一首插队播放')}</span>
        </button>
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onqueueappend(item, req.collectionTracks))}>
          <ListEnd size={15} /><span>{t('加入待播清单')}</span>
        </button>
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onradio(item))}>
          <Radio size={15} /><span>{t('播放电台')}</span>
        </button>
        {#if onshortcut}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => onshortcut(item))}>
            <Pin size={15} /><span>{t('新增至捷径')}</span>
          </button>
        {/if}
        <button class="ctx-item" role="menuitem" onclick={() => run(() => ontogglefavorite(item))}>
          <Heart size={15} /><span>{t('储存至收藏库')}</span>
        </button>
        {#if req.collectionTracks?.length}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => ondownload(item, req.collectionTracks))}>
            <Download size={15} /><span>{t('下载全部歌曲')}</span>
          </button>
        {/if}
      {:else}
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onplay(item))}>
          <Play size={15} /><span>{t('立即播放')}</span>
        </button>
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onqueuenext(item))}>
          <ListPlus size={15} /><span>{t('下一首播放')}</span>
        </button>
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onqueueappend(item))}>
          <ListEnd size={15} /><span>{t('加入队列末尾')}</span>
        </button>
        {#if isTrackId}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => onradio(item))}>
            <Radio size={15} /><span>{t('相似歌曲电台')}</span>
          </button>
        {/if}

        <div class="ctx-sep"></div>

        <button class="ctx-item" role="menuitem" onclick={() => run(() => ontogglefavorite(item))}>
          <Heart size={15} fill={isFav ? 'currentColor' : 'none'} />
          <span>{t(isFav ? '取消收藏' : '加入收藏')}</span>
        </button>
        {#if isTrackId && onaddtoplaylist}
          <button
            class="ctx-item"
            role="menuitem"
            aria-expanded={playlistPickerOpen}
            onclick={() => (playlistPickerOpen = !playlistPickerOpen)}
          >
            <FolderPlus size={15} />
            <span>{t('将此歌曲加入歌单')}</span>
            <ChevronRight size={14} class={playlistPickerOpen ? 'ctx-chev open' : 'ctx-chev'} />
          </button>
          {#if playlistPickerOpen}
            <div class="ctx-sublist" role="menu" aria-label={t('选择目标歌单')}>
              {#if editablePlaylists.length}
                {#each editablePlaylists as pl (pl.id)}
                  <button
                    class="ctx-subitem"
                    role="menuitem"
                    title={pl.title}
                    onclick={() => run(() => onaddtoplaylist?.(item, pl))}
                  >
                    <span class="ctx-subart"><Artwork item={pl} /></span>
                    <span class="ctx-submeta">
                      <strong>{pl.title}</strong>
                      {#if pl.detail}<small>{pl.detail}</small>{/if}
                    </span>
                  </button>
                {/each}
              {:else}
                <div class="ctx-subempty">{t('暂无账号歌单')}</div>
              {/if}
              {#if onsyncplaylists}
                <button class="ctx-subitem ctx-subsync" role="menuitem" onclick={() => { onsyncplaylists?.(); }}>
                  <RefreshCw size={13} />
                  <span>{t('刷新账号歌单')}</span>
                </button>
              {/if}
            </div>
          {/if}
        {/if}
        {#if isTrackId}
          <button class="ctx-item" role="menuitem" disabled={isSaved} onclick={() => run(() => ondownload(item))}>
            <Download size={15} /><span>{t(isSaved ? '已下载离线' : '下载歌曲离线听')}</span>
          </button>
          {#if onfallback}
            <button class="ctx-item" role="menuitem" onclick={() => run(() => onfallback?.(item))}>
              <RefreshCw size={15} /><span>{t('更换备用音源')}</span>
            </button>
          {/if}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => onlyricsmanager(item))}>
            <Search size={15} /><span>{t('管理歌词 / 来源与网易云关联')}</span>
          </button>
        {/if}

        {#if req.queue}
          {@const q = req.queue}
          <div class="ctx-sep"></div>
          {#if q.queueIndex > 0}
            <button class="ctx-item" role="menuitem" onclick={() => run(() => onmovequeue(q.queueIndex, q.queueIndex - 1))}>
              <ArrowUp size={15} /><span>{t('队列中上移一位')}</span>
            </button>
          {/if}
          {#if q.queueIndex < q.total - 1}
            <button class="ctx-item" role="menuitem" onclick={() => run(() => onmovequeue(q.queueIndex, q.queueIndex + 1))}>
              <ArrowDown size={15} /><span>{t('队列中下移一位')}</span>
            </button>
          {/if}
          {#if !q.isCurrent}
            <button class="ctx-item danger" role="menuitem" onclick={() => run(() => onremovequeue(q.queueIndex))}>
              <Trash2 size={15} /><span>{t('从待播清单移除')}</span>
            </button>
          {/if}
          {#if q.queueIndex < q.total - 1}
            <button class="ctx-item" role="menuitem" onclick={() => run(() => onclearupcoming())}>
              <Trash2 size={15} /><span>{t('清除后续待播')}</span>
            </button>
          {/if}
        {/if}
      {/if}

      <div class="ctx-sep"></div>
      <button class="ctx-item" role="menuitem" onclick={() => run(() => oncopyshare(item, req.isCollection))}>
        <Link2 size={15} /><span>{t('复制分享链接')}</span>
      </button>
      {#if isTrackId || req.isCollection}
        <button class="ctx-item" role="menuitem" onclick={() => run(() => onopenweb(item, req.isCollection))}>
          <ExternalLink size={15} /><span>{t('在官网 / YouTube Music 打开')}</span>
        </button>
      {/if}
      {#if !req.isCollection && artist}
        {#if onopenartist}
          <button class="ctx-item" role="menuitem" onclick={() => run(() => onopenartist(item, artist))}>
            <UserRound size={15} /><span>{t(`查看歌手「${artist}」`)}</span>
          </button>
        {/if}
        <button class="ctx-item danger" role="menuitem" onclick={() => run(() => onblockartist(artist))}>
          <Ban size={15} /><span>{t(`屏蔽艺人「${artist}」`)}</span>
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .ctx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 95;
  }
  .ctx-menu {
    position: fixed;
    min-width: 224px;
    max-width: 280px;
    max-height: calc(100vh - 20px);
    overflow-y: auto;
    padding: 6px;
    border-radius: 14px;
    background: var(--surface, #1d1c24);
    border: 1px solid var(--border);
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.58);
    display: flex;
    flex-direction: column;
    gap: 2px;
    color: var(--ink);
  }
  .ctx-header {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 8px;
  }
  .ctx-art {
    width: 34px;
    height: 34px;
    border-radius: 7px;
    overflow: hidden;
    flex: none;
    background: var(--card);
  }
  .ctx-meta {
    flex: 1;
    min-width: 0;
  }
  .ctx-meta strong,
  .ctx-meta small {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ctx-meta strong {
    font-size: 12.5px;
  }
  .ctx-meta small {
    font-size: 11px;
    color: var(--muted);
  }
  .ctx-sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--border);
  }
  .ctx-item {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    padding: 7px 10px;
    border-radius: 9px;
    font-size: 13px;
    text-align: left;
    color: var(--ink);
  }
  .ctx-item:hover:enabled {
    background: var(--hover);
  }
  .ctx-item:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .ctx-item.danger {
    color: #fda4af;
  }
  .ctx-item span {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ctx-split-row {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .ctx-split-main {
    flex: 1;
    min-width: 0;
  }
  .ctx-split-sub {
    width: auto;
    flex: none;
    padding: 8px 10px;
  }
  :global(.ctx-chev) {
    flex: none;
    color: var(--muted);
    transition: transform 0.16s ease;
  }
  :global(.ctx-chev.open) {
    transform: rotate(90deg);
  }
  .ctx-sublist {
    margin: 2px 4px 4px 12px;
    padding: 4px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--border);
    max-height: 210px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ctx-subitem {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 5px 7px;
    border-radius: 8px;
    text-align: left;
    color: var(--ink);
    font-size: 12.5px;
  }
  .ctx-subitem:hover {
    background: var(--hover);
  }
  .ctx-subart {
    width: 24px;
    height: 24px;
    border-radius: 5px;
    overflow: hidden;
    flex: none;
    background: var(--hover);
  }
  .ctx-submeta {
    flex: 1;
    min-width: 0;
  }
  .ctx-submeta strong,
  .ctx-submeta small {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ctx-submeta strong {
    font-size: 12px;
    font-weight: 600;
  }
  .ctx-submeta small {
    font-size: 10.5px;
    color: var(--muted);
  }
  .ctx-subempty {
    padding: 7px 8px;
    font-size: 12px;
    color: var(--muted);
    text-align: center;
  }
  .ctx-subsync {
    color: var(--muted);
    font-size: 12px;
    justify-content: center;
    border-top: 1px solid var(--border);
    margin-top: 2px;
    padding-top: 6px;
  }
</style>
