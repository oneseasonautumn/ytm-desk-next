<script lang="ts">
  import Artwork from '../Artwork.svelte';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';
  import { prefetchSong } from './prefetch-song';
  import { invoke } from '@tauri-apps/api/core';
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import {
    Check,
    ChevronLeft,
    ChevronRight,
    Disc3,
    Ellipsis,
    Film,
    Heart,
    Library,
    ListMusic,
    Music2,
    Play,
    Radio,
    Shuffle,
    Users,
  } from '@lucide/svelte';

  export type ArtistCardItem = {
    id: string;
    title: string;
    detail: string;
    cover: string;
    coverAlternatives?: string[];
    kind?: string;
    artistId?: string;
  };

  export type ArtistSection = {
    title: string;
    kind: 'songs' | 'videos' | 'albums' | 'playlists' | 'artists';
    items: ArtistCardItem[];
    browseId?: string;
    browseParams?: string;
    playPlaylistId?: string;
  };

  export type ArtistPageData = {
    id: string;
    name: string;
    banner: string;
    subscribers: string;
    monthlyListeners: string;
    shufflePlaylistId?: string;
    radioPlaylistId?: string;
    sections: ArtistSection[];
  };

  let {
    artistTarget,
    currentSongId = '',
    busy = false,
    favoriteIds = new Set<string>(),
    downloadedIds = new Set<string>(),
    libraryTracks = [],
    onBack,
    onOpenArtist,
    onOpenCollection,
    onPlaySong,
    onQueueSongs,
    onToggleFavorite,
    onBlockArtist,
  }: {
    artistTarget: { id?: string; name: string; videoId?: string };
    currentSongId?: string;
    busy?: boolean;
    favoriteIds?: ReadonlySet<string>;
    downloadedIds?: ReadonlySet<string>;
    libraryTracks?: ArtistCardItem[];
    onBack: () => void;
    onOpenArtist: (idOrName: string, isId?: boolean, videoId?: string) => void;
    onOpenCollection: (item: ArtistCardItem) => void;
    onPlaySong: (song: ArtistCardItem) => void;
    onQueueSongs: (songs: ArtistCardItem[], mode: 'play' | 'next' | 'append', index?: number, shuffle?: boolean) => void;
    onToggleFavorite: (song: ArtistCardItem) => void;
    onBlockArtist?: (artist: string) => void;
  } = $props();

  const SUBS_KEY = 'next-subscribed-artists';
  let loading = $state(true);
  let error = $state('');
  let data = $state<ArtistPageData | null>(null);
  let subscribedIds = $state<string[]>([]);
  let expandedSections = $state<Record<string, ArtistCardItem[]>>({});
  let loadingMoreSection = $state('');
  let moreMenuOpen = $state(false);
  let requestToken = 0;

  try {
    const raw = JSON.parse(localStorage.getItem(SUBS_KEY) ?? '[]');
    if (Array.isArray(raw)) subscribedIds = raw.filter((s): s is string => typeof s === 'string');
  } catch {}

  const isSubscribed = $derived(
    !!data?.id && subscribedIds.includes(data.id)
  );

  function toggleSubscribe() {
    if (!data?.id) return;
    const next = isSubscribed
      ? subscribedIds.filter(id => id !== data!.id)
      : [data.id, ...subscribedIds].slice(0, 200);
    subscribedIds = next;
    try {
      localStorage.setItem(SUBS_KEY, JSON.stringify(next));
    } catch {}
  }

  $effect(() => {
    const keyId = artistTarget.id;
    const keyName = artistTarget.name;
    const keyVid = artistTarget.videoId;
    const token = ++requestToken;
    loading = true;
    error = '';
    expandedSections = {};
    moreMenuOpen = false;
    void invoke<ArtistPageData>('discover_artist', {
      idOrName: keyId || keyName,
      isId: !!keyId,
      videoId: keyVid ?? null,
    })
      .then(res => {
        if (token === requestToken) data = res;
      })
      .catch(err => {
        if (token === requestToken) error = String(err);
      })
      .finally(() => {
        if (token === requestToken) loading = false;
      });
  });

  const matchingLibrarySongs = $derived.by(() => {
    const targetName = (data?.name || artistTarget.name || '').trim().toLowerCase();
    const targetId = data?.id;
    if (!targetName) return [];
    const seen = new Set<string>();
    return libraryTracks.filter(t => {
      if (!t.id || seen.has(t.id)) return false;
      const matches =
        (targetId && t.artistId === targetId) ||
        t.detail.toLowerCase().includes(targetName);
      if (matches) seen.add(t.id);
      return matches;
    });
  });

  const topSongItems = $derived.by(() => {
    const sec = data?.sections.find(s => s.kind === 'songs');
    if (!sec) return [];
    return expandedSections[sec.title] ?? sec.items;
  });

  async function loadSectionAll(sec: ArtistSection) {
    if (expandedSections[sec.title]) {
      const next = { ...expandedSections };
      delete next[sec.title];
      expandedSections = next;
      return;
    }
    if (!sec.browseId || loadingMoreSection) return;
    loadingMoreSection = sec.title;
    try {
      const items = await invoke<ArtistCardItem[]>('browse_section_more', {
        browseId: sec.browseId,
        params: sec.browseParams ?? null,
      });
      if (items.length) {
        expandedSections = { ...expandedSections, [sec.title]: items };
      }
    } catch {
    } finally {
      loadingMoreSection = '';
    }
  }

  async function shuffleArtist() {
    if (data?.shufflePlaylistId) {
      try {
        const res = await invoke<{ tracks: ArtistCardItem[] }>('collection_details', {
          id: data.shufflePlaylistId.startsWith('VL') ? data.shufflePlaylistId : 'VL' + data.shufflePlaylistId,
        });
        if (res?.tracks?.length) {
          onQueueSongs(res.tracks, 'play', undefined, true);
          return;
        }
      } catch {}
    }
    if (topSongItems.length) {
      onQueueSongs(topSongItems, 'play', undefined, true);
    }
  }

  async function playArtistRadio() {
    const seed = topSongItems[0]?.id;
    if (seed && /^[\w-]{11}$/.test(seed)) {
      try {
        const tracks = await invoke<ArtistCardItem[]>('radio_tracks', { id: seed });
        if (tracks.length) {
          onQueueSongs(tracks, 'play', 0, false);
          return;
        }
      } catch {}
    }
    if (data?.radioPlaylistId) {
      try {
        const res = await invoke<{ tracks: ArtistCardItem[] }>('collection_details', {
          id: data.radioPlaylistId.startsWith('VL') ? data.radioPlaylistId : 'VL' + data.radioPlaylistId,
        });
        if (res?.tracks?.length) {
          onQueueSongs(res.tracks, 'play', 0, false);
          return;
        }
      } catch {}
    }
    if (topSongItems.length) onQueueSongs(topSongItems, 'play', 0, false);
  }

  function scrollCarousel(el: HTMLElement, dir: number) {
    el.closest('.artist-section')
      ?.querySelector('.artist-rail, .artist-playlists-rail')
      ?.scrollBy({ left: dir * 640, behavior: 'smooth' });
  }

  function formatTitle(raw: string): string {
    const lower = raw.toLowerCase().trim();
    if (lower === 'top songs' || lower === 'songs') return t('热门歌曲');
    if (lower === 'albums') return t('专辑');
    if (lower === 'singles & eps' || lower === 'singles') return t('单曲与迷你专辑');
    if (lower === 'videos') return t('影片');
    if (lower === 'live performances') return t('现场表演');
    if (lower === 'featured on') return t('精选收录');
    if (lower === 'fans might also like') return t('粉丝可能也会喜欢');
    return raw;
  }
</script>

<div class="artist-page">
  <div class="artist-topbar">
    <button class="back-pill" onclick={onBack}>
      <ChevronLeft size={17} /> {t('返回')}
    </button>
  </div>

  {#if loading}
    <div class="artist-status" role="status">{t('正在加载歌手主页…')}</div>
  {:else if error}
    <div class="artist-status" role="alert">
      <p>{error}</p>
      <button class="pill" onclick={() => onOpenArtist(artistTarget.id || artistTarget.name, !!artistTarget.id, artistTarget.videoId)}>{t('重试')}</button>
    </div>
  {:else if data}
    <!-- Hero Banner matching Limusic screenshot 1 -->
    <div class="artist-hero">
      {#if data.banner}
        <img class="artist-banner-img" src={data.banner} alt={data.name} referrerpolicy="no-referrer" />
      {/if}
      <div class="artist-banner-scrim"></div>
      <div class="artist-hero-content">
        <h1>{data.name}</h1>
        <p class="artist-stats">
          {#if data.subscribers}<span>{data.subscribers}</span>{/if}
          {#if data.subscribers && data.monthlyListeners}<span> · </span>{/if}
          {#if data.monthlyListeners}<span>{data.monthlyListeners}</span>{/if}
        </p>
        <div class="artist-hero-actions">
          <button class="hero-btn-primary" disabled={busy || !topSongItems.length} onclick={shuffleArtist}>
            <Shuffle size={16} /> {t('随机播放')}
          </button>
          <button class="hero-btn-glass" disabled={busy || !topSongItems.length} onclick={playArtistRadio}>
            <Radio size={16} /> {t('电台')}
          </button>
          <button class="hero-btn-glass" class:subscribed={isSubscribed} onclick={toggleSubscribe}>
            {#if isSubscribed}<Check size={16} /> {t('已订阅')}{:else}{t('+ 订阅')}{/if}
          </button>
          <div class="artist-more-wrap">
            <button class="hero-btn-circle" aria-label={t('更多歌手操作')} onclick={() => (moreMenuOpen = !moreMenuOpen)}>
              <Ellipsis size={17} />
            </button>
            {#if moreMenuOpen}
              <div class="artist-more-pop" role="menu">
                {#if topSongItems.length}
                  <button onclick={() => { moreMenuOpen = false; onQueueSongs(topSongItems, 'play', 0, false); }}>{t('顺序播放热门歌曲')}</button>
                {/if}
                <button onclick={() => {
                  moreMenuOpen = false;
                  void navigator.clipboard.writeText(`https://music.youtube.com/channel/${data!.id}`);
                }}>{t('复制歌手主页链接')}</button>
                <button onclick={() => {
                  moreMenuOpen = false;
                  window.open(`https://music.youtube.com/channel/${data!.id}`, '_blank');
                }}>{t('在 YouTube Music 打开')}</button>
                {#if onBlockArtist}
                  <button class="danger" onclick={() => { moreMenuOpen = false; onBlockArtist?.(data!.name); }}>{t('屏蔽该歌手')}</button>
                {/if}
              </div>
            {/if}
          </div>
        </div>
      </div>
    </div>

    {#each data.sections as sec, secIdx (sec.title + ':' + secIdx)}
      {@const shownItems = expandedSections[sec.title] ?? sec.items}
      {@const title = formatTitle(sec.title)}
      <section class="artist-section">
        <header class="section-head">
          <div class="section-title">
            {#if sec.kind === 'songs'}<Music2 size={17} />
            {:else if sec.kind === 'albums'}<Disc3 size={17} />
            {:else if sec.kind === 'videos'}<Film size={17} />
            {:else if sec.kind === 'playlists'}<ListMusic size={17} />
            {:else if sec.kind === 'artists'}<Users size={17} />
            {/if}
            <h2>{title}</h2>
          </div>
          <div class="section-controls">
            {#if (sec.kind === 'videos' || sec.kind === 'songs') && shownItems.length}
              <button class="head-pill" disabled={busy} onclick={() => onQueueSongs(shownItems, 'play', 0, false)}>
                <Play size={13} fill="currentColor" /> {t('全部播放')}
              </button>
            {/if}
            {#if sec.browseId}
              <button class="head-link" disabled={loadingMoreSection === sec.title} onclick={() => loadSectionAll(sec)}>
                {t(loadingMoreSection === sec.title ? '加载中…' : expandedSections[sec.title] ? '收起' : '查看全部 ›')}
              </button>
            {/if}
            {#if sec.kind === 'albums' || sec.kind === 'playlists' || sec.kind === 'artists'}
              <button class="head-arrow" aria-label={t('向左')} onclick={e => scrollCarousel(e.currentTarget, -1)}><ChevronLeft size={16} /></button>
              <button class="head-arrow" aria-label={t('向右')} onclick={e => scrollCarousel(e.currentTarget, 1)}><ChevronRight size={16} /></button>
            {/if}
          </div>
        </header>

        {#if sec.kind === 'songs'}
          <!-- Top Songs list matching Limusic Screenshot 1 -->
          <ol class="top-songs-list">
            {#each shownItems as song, idx (song.id)}
              {@const active = song.id === currentSongId}
              {@const saved = downloadedIds.has(song.id) || favoriteIds.has(song.id)}
              <li class:active>
                <button
                  class="song-row-btn"
                  use:prefetchSong={song.id}
                  use:contextTrigger={() => coords => showTrackContextMenu(coords, song)}
                  disabled={busy}
                  onclick={() => onQueueSongs(shownItems, 'play', idx, false)}
                >
                  <span class="song-art"><Artwork item={song} /></span>
                  <span class="song-meta">
                    <strong>{song.title}</strong>
                    <small>{song.detail || data.name}</small>
                  </span>
                </button>
                <div class="song-row-right">
                  {#if saved}
                    <span class="saved-badge" title={t('已在媒体库 / 已离线')}><Check size={14} /></span>
                  {/if}
                  <button
                    class="row-icon-btn"
                    class:faved={favoriteIds.has(song.id)}
                    aria-label={t('收藏')}
                    onclick={() => onToggleFavorite(song)}
                  >
                    <Heart size={15} fill={favoriteIds.has(song.id) ? 'currentColor' : 'none'} />
                  </button>
                  <button
                    class="row-icon-btn"
                    aria-label={t('更多操作')}
                    onclick={e => {
                      const rect = e.currentTarget.getBoundingClientRect();
                      showTrackContextMenu({ x: rect.left, y: rect.bottom + 4 }, song);
                    }}
                  >
                    <Ellipsis size={15} />
                  </button>
                </div>
              </li>
            {/each}
          </ol>

        {:else if sec.kind === 'videos'}
          <!-- 2-column numbered grid matching Limusic Screenshot 2 & 3 (影片 / 現場表演) -->
          <div class="videos-grid">
            {#each shownItems as vid, idx (vid.id)}
              <div class="video-row" class:active={vid.id === currentSongId}>
                <span class="video-num">{idx + 1}</span>
                <button
                  class="video-btn"
                  use:prefetchSong={vid.id}
                  use:contextTrigger={() => coords => showTrackContextMenu(coords, vid)}
                  disabled={busy}
                  onclick={() => onPlaySong(vid)}
                >
                  <span class="video-thumb"><Artwork item={vid} /></span>
                  <span class="video-meta">
                    <strong>{vid.title}</strong>
                    <small>{vid.detail || data.name}</small>
                  </span>
                </button>
                <button
                  class="row-icon-btn"
                  class:faved={favoriteIds.has(vid.id)}
                  aria-label={t('收藏')}
                  onclick={() => onToggleFavorite(vid)}
                >
                  <Heart size={14} fill={favoriteIds.has(vid.id) ? 'currentColor' : 'none'} />
                </button>
                <button
                  class="row-icon-btn"
                  aria-label={t('更多操作')}
                  onclick={e => {
                    const rect = e.currentTarget.getBoundingClientRect();
                    showTrackContextMenu({ x: rect.left, y: rect.bottom + 4 }, vid);
                  }}
                >
                  <Ellipsis size={14} />
                </button>
              </div>
            {/each}
          </div>

        {:else if sec.kind === 'playlists'}
          <!-- Featured On / Artist Playlists: 4 cards visible per row (社区播放清单一次显示四个) -->
          <div class="artist-playlists-rail">
            {#each shownItems as col (col.id)}
              <button
                class="artist-playlist-card"
                use:contextTrigger={() => coords => showCollectionContextMenu(coords, col, { onOpen: () => onOpenCollection(col) })}
                onclick={() => onOpenCollection(col)}
              >
                <span class="pl-cover">
                  <Artwork item={col} />
                  <span class="card-play-fab"><Play size={18} fill="currentColor" /></span>
                </span>
                <strong>{col.title}</strong>
                <small>{col.detail}</small>
              </button>
            {/each}
          </div>

        {:else if sec.kind === 'artists'}
          <!-- Fans Might Also Like (粉絲可能也會喜歡) -->
          <div class="artist-rail">
            {#each shownItems as sim (sim.id)}
              <button
                class="similar-artist-card"
                onclick={() => onOpenArtist(sim.id || sim.title, sim.id?.startsWith('UC'))}
              >
                <span class="sim-cover"><Artwork item={sim} /></span>
                <strong>{sim.title}</strong>
                <small>{sim.detail}</small>
              </button>
            {/each}
          </div>

        {:else}
          <!-- Singles & EPs / Albums horizontal rail -->
          <div class="artist-rail">
            {#each shownItems as col (col.id)}
              <button
                class="album-card"
                use:contextTrigger={() => coords => showCollectionContextMenu(coords, col, { onOpen: () => onOpenCollection(col) })}
                onclick={() => onOpenCollection(col)}
              >
                <span class="alb-cover">
                  <Artwork item={col} />
                  <span class="card-play-fab"><Play size={18} fill="currentColor" /></span>
                </span>
                <strong>{col.title}</strong>
                <small>{col.detail}</small>
              </button>
            {/each}
          </div>
        {/if}
      </section>
    {/each}

    {#if matchingLibrarySongs.length}
      <!-- Your Library section matching Limusic Screenshot 3 (你的媒體庫) -->
      <section class="artist-section">
        <header class="section-head">
          <div class="section-title">
            <Library size={17} />
            <h2>{t('你的媒体库')}</h2>
          </div>
          <div class="section-controls">
            <button class="head-pill" disabled={busy} onclick={() => onQueueSongs(matchingLibrarySongs, 'play', 0, false)}>
              <Play size={13} fill="currentColor" /> {t('全部播放')}
            </button>
          </div>
        </header>
        <div class="videos-grid">
          {#each matchingLibrarySongs.slice(0, 10) as libTrack, idx (libTrack.id)}
            <div class="video-row" class:active={libTrack.id === currentSongId}>
              <span class="video-num">{idx + 1}</span>
              <button
                class="video-btn"
                use:prefetchSong={libTrack.id}
                use:contextTrigger={() => coords => showTrackContextMenu(coords, libTrack)}
                disabled={busy}
                onclick={() => onQueueSongs(matchingLibrarySongs, 'play', idx, false)}
              >
                <span class="video-thumb"><Artwork item={libTrack} /></span>
                <span class="video-meta">
                  <strong>{libTrack.title}</strong>
                  <small>{libTrack.detail}</small>
                </span>
              </button>
              <button
                class="row-icon-btn faved"
                aria-label={t('已收藏')}
                onclick={() => onToggleFavorite(libTrack)}
              >
                <Heart size={14} fill={favoriteIds.has(libTrack.id) ? 'currentColor' : 'none'} />
              </button>
            </div>
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>

<style>
  .artist-page {
    height: 100%;
    overflow-y: auto;
    padding: 12px var(--pad, 24px) 64px;
    scrollbar-gutter: stable;
  }
  .artist-topbar {
    margin-bottom: 10px;
  }
  .back-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    font-size: 13px;
    font-weight: 600;
  }
  .back-pill:hover {
    background: var(--hover);
  }
  .artist-status {
    padding: 36px 0;
    color: var(--muted);
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
  }

  /* Hero Banner */
  .artist-hero {
    position: relative;
    min-height: 290px;
    border-radius: 20px;
    overflow: hidden;
    background: linear-gradient(135deg, #272238, #141418);
    display: flex;
    align-items: flex-end;
    margin-bottom: 28px;
    border: 1px solid var(--border);
  }
  .artist-banner-img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center 22%;
  }
  .artist-banner-scrim {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      to top,
      rgba(12, 12, 16, 0.94) 0%,
      rgba(12, 12, 16, 0.62) 48%,
      rgba(12, 12, 16, 0.14) 100%
    );
  }
  .artist-hero-content {
    position: relative;
    z-index: 2;
    padding: 26px 28px 24px;
    width: 100%;
  }
  .artist-hero-content h1 {
    margin: 0;
    font-size: clamp(32px, 4.4vw, 48px);
    font-weight: 800;
    letter-spacing: -0.03em;
    color: #fff;
    text-shadow: 0 2px 16px rgba(0, 0, 0, 0.55);
  }
  .artist-stats {
    margin: 6px 0 16px;
    font-size: 13.5px;
    color: rgba(255, 255, 255, 0.78);
  }
  .artist-hero-actions {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .hero-btn-primary {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 9px 18px;
    border-radius: 999px;
    background: #fff;
    color: #111;
    font-weight: 700;
    font-size: 13.5px;
  }
  .hero-btn-primary:hover:enabled {
    opacity: 0.92;
  }
  .hero-btn-glass {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 9px 17px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    backdrop-filter: blur(10px);
    border: 1px solid rgba(255, 255, 255, 0.22);
    color: #fff;
    font-weight: 600;
    font-size: 13.5px;
  }
  .hero-btn-glass.subscribed {
    background: color-mix(in srgb, var(--accent) 26%, rgba(255, 255, 255, 0.12));
    border-color: var(--accent);
  }
  .hero-btn-glass:hover:enabled {
    background: rgba(255, 255, 255, 0.24);
  }
  .artist-more-wrap {
    position: relative;
  }
  .hero-btn-circle {
    width: 38px;
    height: 38px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: rgba(255, 255, 255, 0.14);
    border: 1px solid rgba(255, 255, 255, 0.22);
    color: #fff;
  }
  .artist-more-pop {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    min-width: 196px;
    padding: 6px;
    border-radius: 12px;
    background: var(--surface, #1d1c24);
    border: 1px solid var(--border);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.55);
    display: flex;
    flex-direction: column;
    z-index: 20;
  }
  .artist-more-pop button {
    text-align: left;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 13px;
  }
  .artist-more-pop button:hover {
    background: var(--hover);
  }
  .artist-more-pop button.danger {
    color: #f87171;
  }

  /* Section Headers */
  .artist-section {
    margin-bottom: 30px;
  }
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 12px;
  }
  .section-title {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .section-title h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .section-controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .head-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 12px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    font-size: 12.5px;
    font-weight: 600;
  }
  .head-pill:hover:enabled {
    background: var(--hover);
  }
  .head-link {
    font-size: 13px;
    color: var(--muted);
    padding: 4px 8px;
    border-radius: 8px;
  }
  .head-link:hover {
    color: var(--ink);
    background: var(--hover);
  }
  .head-arrow {
    width: 30px;
    height: 30px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--card);
    border: 1px solid var(--border);
  }

  /* Top Songs */
  .top-songs-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .top-songs-list li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 8px;
    border-radius: 10px;
  }
  .top-songs-list li:hover,
  .top-songs-list li.active {
    background: var(--hover);
  }
  .song-row-btn {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
  }
  .song-art {
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .song-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .song-meta strong {
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .song-meta small {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .song-row-right {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .saved-badge {
    width: 22px;
    height: 22px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--accent);
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .row-icon-btn {
    width: 30px;
    height: 30px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
  .row-icon-btn:hover {
    color: var(--ink);
    background: var(--card);
  }
  .row-icon-btn.faved {
    color: var(--accent);
  }

  /* 2-Column Video / Live / Library Grid */
  .videos-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 22px;
  }
  @media (max-width: 780px) {
    .videos-grid {
      grid-template-columns: 1fr;
    }
  }
  .video-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 8px;
    border-radius: 10px;
  }
  .video-row:hover,
  .video-row.active {
    background: var(--hover);
  }
  .video-num {
    width: 18px;
    text-align: center;
    font-size: 12.5px;
    color: var(--muted);
    flex-shrink: 0;
  }
  .video-btn {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
  }
  .video-thumb {
    width: 54px;
    height: 40px;
    border-radius: 7px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .video-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .video-meta strong {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .video-meta small {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Albums & Singles Carousel */
  .artist-rail {
    display: flex;
    gap: 14px;
    overflow-x: auto;
    padding-bottom: 8px;
    scrollbar-width: thin;
  }
  .album-card {
    flex: 0 0 156px;
    display: flex;
    flex-direction: column;
    text-align: left;
    gap: 6px;
  }
  .alb-cover {
    position: relative;
    width: 156px;
    height: 156px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--surface);
  }
  .album-card strong,
  .artist-playlist-card strong,
  .similar-artist-card strong {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .album-card small,
  .artist-playlist-card small,
  .similar-artist-card small {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Playlists: 4 cards across per row (社区播放清单/精选收录一次显示四个) */
  .artist-playlists-rail {
    display: flex;
    gap: 14px;
    overflow-x: auto;
    padding-bottom: 8px;
    scrollbar-width: thin;
  }
  .artist-playlist-card {
    flex: 0 0 calc((100% - 42px) / 4);
    min-width: 165px;
    display: flex;
    flex-direction: column;
    text-align: left;
    gap: 6px;
  }
  @media (max-width: 820px) {
    .artist-playlist-card {
      flex: 0 0 calc((100% - 14px) / 2);
    }
  }
  .pl-cover {
    position: relative;
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 14px;
    overflow: hidden;
    background: var(--surface);
  }

  /* Similar Artists */
  .similar-artist-card {
    flex: 0 0 148px;
    display: flex;
    flex-direction: column;
    text-align: left;
    gap: 6px;
  }
  .sim-cover {
    width: 148px;
    height: 186px;
    border-radius: 16px;
    overflow: hidden;
    background: var(--surface);
  }

  .card-play-fab {
    position: absolute;
    right: 8px;
    bottom: 8px;
    width: 36px;
    height: 36px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    display: grid;
    place-items: center;
    opacity: 0;
    transform: translateY(4px);
    transition: opacity 0.16s, transform 0.16s;
  }
  .album-card:hover .card-play-fab,
  .artist-playlist-card:hover .card-play-fab {
    opacity: 1;
    transform: translateY(0);
  }
</style>
