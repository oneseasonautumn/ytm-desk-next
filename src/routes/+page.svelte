<script lang="ts">
  import FallbackSongs from './FallbackSongs.svelte';
  let fallbackPanel = $state<ReturnType<typeof FallbackSongs>>();
  import Artwork from '../Artwork.svelte';
  import SmoothBackdrop from '../SmoothBackdrop.svelte';
  import TrackJump from './TrackJump.svelte';
  import type { DesktopPreferences, DesktopStatus } from './GeneralSettings.svelte';
  import { applyMobileThemeAttributes, applyPalette, currentPalette, fontFamily, readAppearance, storeAppearance, type Appearance } from '../appearance';
  import { addFont, removeFont, restoreFonts } from '../appearance-fonts';
  import { readLocale, saveLocale, translate, type Locale } from '../i18n';
  import { artworkSources, registerLocalCover, setLocalCoverRegistry, setOfflineArtworkPreferred } from '../artwork';
  import { extractArtworkColor } from '../color-extractor';
  import { initialTheme, storeTheme, themes } from '../themes';
  import { prefetchSong } from './prefetch-song';
  import { artistKey, recommendationAllowed, trackArtist } from './recommendation';
  import { createListeningStats } from './listening-stats';
  import Home from './Home.svelte';
  import type { OfflineBatchProgress } from './CollectionActions.svelte';
  import { restoreEqualizer } from './Equalizer.svelte';
  import type { Hotkey, HotkeyStatus } from './GlobalShortcutSettings.svelte';
  import { discordDefaults, normalizeDiscordOptions, type DiscordOptions } from './DiscordSettings.svelte';
  import type { DiscoveredDevice, RemoteStatus } from './DevicesSettings.svelte';
  import type { LtState, LtTrack } from './ListenTogetherDialog.svelte';
  import type { StorageBreakdown } from './StorageSettings.svelte';
  import ContextMenu from './ContextMenu.svelte';
  import { contextTrigger, registerContextMenuListener, showCollectionContextMenu, showTrackContextMenu, type ContextMenuItem, type ContextMenuRequest } from './context-menu';
  import { matchShortcut } from './shortcuts';
  import { cachedLyrics, clearLyricsCache, invalidateLyrics, enabledOnlineProviders, fetchLyrics, mergeLyrics, freshLyrics, lyricsCacheStats, lyricPreferences, prefetchLyrics, readLyricSettings, saveLyricPreferences, sortLyrics, cleanLyricLines, hasDirtyJapanesePinyin, sanitizeJapaneseRomanization, INTERLUDE_MARK, storeLyricSettings, type LyricLine, type LyricSettings, type LyricVersion, type TimedWord } from './lyrics-store';
  import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getVersion } from '@tauri-apps/api/app';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { open } from '@tauri-apps/plugin-dialog';
  import { ArrowDown, ArrowUp, AudioLines, BarChart3, Captions, CheckCircle2, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Compass, Copy, Download, ExternalLink, EyeOff, Heart, History, House, Info, Languages, Library, Link2, ListMusic, LocateFixed, Maximize2, MessageSquareText, MicVocal, Minus, Minimize2, Music2, PanelTop, Pause, PictureInPicture2, Play, Plus, Radio, Repeat, Repeat1, RotateCw, Search, Shuffle, SkipBack, SkipForward, SlidersHorizontal, Smartphone, Sparkles, Square, ThumbsUp, Timer, Type, UserRound, Users, Video, Volume1, Volume2, VolumeX, Wifi, WifiOff, X } from '@lucide/svelte';
  import { onMount, tick, untrack } from 'svelte';

  type Snapshot = {
    queue: string[];
    queueIds?: (string | null)[];
    queueSongs?: (Song | null)[];
    currentSong?: Song | null;
    nextSong?: Song | null;
    index: number | null;
    position: number;
    duration: number | null;
    playing: boolean;
    ended: boolean;
    hasNext: boolean;
    volume: number;
    repeatOne: boolean; repeatAll:boolean; shuffle:boolean;
    restoreQueue: boolean;
    queuePreferences: QueuePreferences;
    lyrics: { time: number; text: string }[];
    error: string | null;
    transport?: string;
    speed: number;
    audioEffects: AudioEffects;
  };

  type AudioEffects = {
    speed:number;
    pitch:number;
    reverb:'off'|'room'|'hall';
    vocalRemoval?:boolean;
    loudnessNormalization?:boolean;
    crossfadeSeconds?:number;
    silenceTrim?:boolean;
  };
  type QueuePreferences = {preventDuplicates:boolean;keepShuffle:boolean;shuffleEntireQueue:boolean};
  type Action =
    | { type: 'toggle' | 'pause' | 'resume' | 'next' | 'previous' | 'cycle_repeat' | 'shuffle' | 'clear_upcoming' }
    | { type: 'play' | 'seek' | 'volume' | 'remove_queue'; value: number }
    | { type:'restore_queue'; value:boolean }
    | { type:'queue_preferences'; value:QueuePreferences }
    | { type:'audio_effects'; value:AudioEffects }
    | { type: 'move_queue'; value: [number,number] };

  let playback = $state<Snapshot>({
    queue: [], index: null, position: 0, duration: null, playing: false, ended: false, hasNext: false,
    volume: .75, repeatOne: false, repeatAll:false,shuffle:false,restoreQueue:true,
    queuePreferences:{preventDuplicates:false,keepShuffle:false,shuffleEntireQueue:false}, speed:1,audioEffects:{speed:1,pitch:0,reverb:'off'}, lyrics: [], error: null,
  });
  let accountOpened = $state(false);
  let panel = $state<'lyrics' | 'queue' | 'comments'>('lyrics');
  let busy = $state(false);
  let error = $state('');
  let dismissedPlaybackError = $state<string | null>(null);
  const notice = $derived(error || (playback.error === dismissedPlaybackError ? null : playback.error));
  let dragging = $state<number | null>(null);
  let activeLine = $state<HTMLButtonElement>();
  let lyricsContainer = $state<HTMLDivElement>();
  let lyricClock = $state({ position: 0, at: 0, advancing: false, rate: 1 });
  let localLyrics = $state<LyricLine[]>([]);
  const current = $derived(playback.index == null ? '' : playback.queue[playback.index]);
  const currentSongId = $derived(playback.currentSong?.id ?? '');
  const currentlyPlaying = $derived(playback.playing);
  const restoreQueue = $derived(playback.restoreQueue);
  const duration = $derived(playback.duration ?? 0);
  let revision = 0;
  type Song = { id: string; title: string; detail: string; cover: string; localCover?: string; coverAlternatives?: string[]; kind?: string; artistId?: string; album?: string };
  type OfflineSongMeta = {
    id: string;
    title: string;
    artist: string;
    album: string;
    artwork: string;
    localCoverPath?: string | null;
    hasLocalCover: boolean;
    savedAt: number;
    bytes: number;
    hasLrc: boolean;
  };
  type NetworkConnectionInfo = {
    effectiveType?: string;
    rtt?: number;
    downlink?: number;
    addEventListener?: (type: string, listener: () => void) => void;
    removeEventListener?: (type: string, listener: () => void) => void;
  };
  function getBrowserConnection(): NetworkConnectionInfo | undefined {
    if (typeof navigator === 'undefined') return undefined;
    return (navigator as Navigator & { connection?: NetworkConnectionInfo }).connection;
  }
  function readBrowserWeakNetwork(): boolean {
    const conn = getBrowserConnection();
    if (!conn) return false;
    if (conn.effectiveType && ['slow-2g', '2g', '3g'].includes(conn.effectiveType)) return true;
    if (typeof conn.rtt === 'number' && conn.rtt >= 600) return true;
    if (typeof conn.downlink === 'number' && conn.downlink > 0 && conn.downlink <= 1.2) return true;
    return false;
  }
  let isOnline = $state(typeof navigator !== 'undefined' ? navigator.onLine : true);
  let manualOfflineMode = $state(false);
  const isOffline = $derived(!isOnline || manualOfflineMode);
  let browserWeak = $state(readBrowserWeakNetwork());
  let backendQuality = $state<'good' | 'poor' | 'offline'>('good');
  const isWeakNetwork = $derived(!isOffline && (browserWeak || backendQuality === 'poor'));
  let offlineBatch = $state<OfflineBatchProgress | null>(null);
  let lastOfflineAutoSkipKey = '';
  let offlineAssetsBackfilled = false;
  $effect(() => {
    setOfflineArtworkPreferred(isOffline);
  });
  $effect(() => {
    if (isOffline && searchScope === 'online') {
      searchScope = 'offline';
    }
  });
  let query = $state('');
  let results = $state<Song[]>([]);
  let blockedArtists = $state<string[]>([]);
  const blocked = $derived(new Set(blockedArtists.map(artistKey)));
  const allowedResults = $derived(results.filter(song => recommendationAllowed(song.detail, blocked)));
  function setBlockedArtists(names: string[]) {
    const unique = [...new Map(names.map(name => [artistKey(name), name])).values()].slice(0, 100);
    try {
      localStorage.setItem('next-blocked-artists', JSON.stringify(unique));
      blockedArtists = unique;
    } catch { settingsMessage = '无法保存屏蔽的艺人。'; }
  }
  let searching = $state(false);
  let submitted = $state('');
  let searchError = $state('');
  type View = 'home' | 'explore' | 'recap' | 'search' | 'music-library' | 'now' | 'account' | 'artist';
  let view = $state<View>('home');
  let artistStack = $state<{ id?: string; name: string; videoId?: string; returnView: View }[]>([]);
  const activeArtist = $derived(artistStack[artistStack.length - 1] ?? null);
  function cleanArtistLabel(raw: string): string {
    return (raw || '')
      .split(/\s*[•·]\s*/)[0]
      ?.split(/\s*[,、&]\s*/)[0]
      ?.trim() || raw.trim();
  }
  function openArtistPage(idOrName: string, isId = false, videoId?: string) {
    const clean = isId ? idOrName.trim() : cleanArtistLabel(idOrName);
    if (!clean) return;
    if (theater) void setTheater(false);
    settingsOpen = false;
    if (
      view === 'artist' &&
      activeArtist &&
      (isId ? activeArtist.id === clean : !activeArtist.id && activeArtist.name === clean)
    ) {
      return;
    }
    const ret: View = view === 'artist' ? (activeArtist?.returnView ?? 'home') : view;
    artistStack = [
      ...artistStack,
      isId
        ? { id: clean, name: clean, videoId, returnView: ret }
        : { name: clean, videoId, returnView: ret },
    ];
    view = 'artist';
  }
  function goBackFromArtist() {
    if (canGoBack) {
      goBack();
      return;
    }
    if (artistStack.length > 1) {
      artistStack = artistStack.slice(0, -1);
      view = 'artist';
      return;
    }
    const ret = activeArtist?.returnView ?? 'home';
    artistStack = [];
    view = ret === 'artist' ? 'home' : ret;
  }
  function openCollectionFromArtist(col: { id: string; title: string; detail: string; cover: string; coverAlternatives?: string[]; kind?: string }) {
    artistStack = [];
    homeComponent?.showFeed();
    view = 'home';
    homeComponent?.openCollection(col);
  }
  function goBackFromHomeDetail() {
    const prev = navCursor > 0 ? navHistory[navCursor - 1] : undefined;
    if (canGoBack && prev?.view === 'home' && !prev.home.detailId) {
      goBack();
      return;
    }
    homeComponent?.showFeed();
  }
  function goBackFromLibraryDetail() {
    const prev = navCursor > 0 ? navHistory[navCursor - 1] : undefined;
    if (canGoBack && prev?.view === 'music-library' && !prev.libraryLocalId && !prev.librarySelection) {
      goBack();
      return;
    }
    libraryLocalId = '';
    librarySelection = null;
  }

  type HomeNavSnap = {
    mixesViewOpen: boolean;
    releasesViewOpen: boolean;
    activeMood: string;
    expanded: string;
    detailId: string | null;
    detail: Song | null;
  };
  type SearchNavSnap = {
    submitted: string;
    scope: SearchScope;
    tab: SearchTab;
  };
  type NavEntry = {
    view: View;
    libraryTab: typeof libraryTab;
    libraryLocalId: string;
    librarySelection: Song | null;
    artistStack: typeof artistStack;
    home: HomeNavSnap;
    search: SearchNavSnap;
  };
  let navHistory = $state<NavEntry[]>([]);
  let navCursor = $state(-1);
  let navRestoring = false;
  const canGoBack = $derived(navCursor > 0);
  const canGoForward = $derived(navCursor >= 0 && navCursor < navHistory.length - 1);

  function sameNavEntry(a: NavEntry, b: NavEntry): boolean {
    if (a.view !== b.view) return false;
    if (a.view === 'music-library') {
      if (
        a.libraryTab !== b.libraryTab ||
        a.libraryLocalId !== b.libraryLocalId ||
        (a.librarySelection?.id ?? null) !== (b.librarySelection?.id ?? null)
      ) return false;
    }
    if (a.view === 'artist') {
      if (a.artistStack.length !== b.artistStack.length) return false;
      const topA = a.artistStack[a.artistStack.length - 1];
      const topB = b.artistStack[b.artistStack.length - 1];
      if ((topA?.id ?? topA?.name) !== (topB?.id ?? topB?.name)) return false;
    }
    if (a.view === 'home') {
      if (
        a.home.mixesViewOpen !== b.home.mixesViewOpen ||
        a.home.releasesViewOpen !== b.home.releasesViewOpen ||
        a.home.activeMood !== b.home.activeMood ||
        a.home.expanded !== b.home.expanded ||
        a.home.detailId !== b.home.detailId
      ) return false;
    }
    if (a.view === 'search') {
      if (
        a.search.submitted !== b.search.submitted ||
        a.search.scope !== b.search.scope ||
        a.search.tab !== b.search.tab
      ) return false;
    }
    return true;
  }

  function snapshotNav(): NavEntry {
    const h = homeComponent?.getNavSnapshot?.() ?? {
      mixesViewOpen: false,
      releasesViewOpen: false,
      activeMood: 'all',
      expanded: '',
      detailId: null,
      detail: null,
    };
    return {
      view,
      libraryTab,
      libraryLocalId,
      librarySelection: librarySelection ? { ...librarySelection } : null,
      artistStack: [...artistStack],
      home: { ...h },
      search: {
        submitted,
        scope: searchScope,
        tab: searchTab,
      },
    };
  }

  function recordNav() {
    if (navRestoring) return;
    const entry = snapshotNav();
    const cur = navCursor >= 0 ? navHistory[navCursor] : undefined;
    if (cur && sameNavEntry(cur, entry)) return;
    const next = navHistory.slice(0, navCursor + 1);
    next.push(entry);
    if (next.length > 50) next.shift();
    navHistory = next;
    navCursor = next.length - 1;
  }

  function applyNavEntry(entry: NavEntry) {
    navRestoring = true;
    try {
      if (theater) void setTheater(false);
      if (entry.view === 'account') accountOpened = true;
      artistStack = [...entry.artistStack];
      libraryTab = entry.libraryTab;
      libraryLocalId = entry.libraryLocalId;
      librarySelection = entry.librarySelection ? { ...entry.librarySelection } : null;
      view = entry.view;
      if (entry.view === 'home') {
        homeComponent?.restoreNavSnapshot?.(entry.home);
      } else if (entry.view === 'search') {
        const prevSubmitted = submitted;
        const prevScope = searchScope;
        const prevTab = searchTab;
        searchScope = entry.search.scope;
        if (!entry.search.submitted) {
          clearSearchState();
          void loadSearchMoods();
        } else if (entry.search.submitted !== prevSubmitted || (entry.search.scope === 'online' && prevScope !== 'online')) {
          query = entry.search.submitted;
          void search(entry.search.submitted, entry.search.tab, true);
        } else if (entry.search.tab !== prevTab) {
          void selectSearchTab(entry.search.tab);
        }
      }
    } finally {
      void tick().then(() => { navRestoring = false; });
    }
  }

  function goBack() {
    if (!canGoBack) return;
    navCursor -= 1;
    applyNavEntry(navHistory[navCursor]);
  }

  function goForward() {
    if (!canGoForward) return;
    navCursor += 1;
    applyNavEntry(navHistory[navCursor]);
  }

  function isTextInputTarget(target: EventTarget | null): boolean {
    return (
      target instanceof HTMLElement &&
      !!target.closest('textarea, select, [contenteditable], input:not([type="range"]):not([type="checkbox"]):not([type="radio"]):not([type="button"]):not([type="submit"])')
    );
  }

  function hasBlockingModal(): boolean {
    return (
      settingsOpen ||
      effectsModalOpen ||
      lyricsManagerOpen ||
      timingEditorOpen ||
      lyricPosterOpen ||
      playlistToolsOpen ||
      listenTogetherOpen ||
      quickSearchOpen
    );
  }

  function hasAnyOverlay(): boolean {
    return Boolean(contextRequest) || hasBlockingModal() || immersiveOpen || theater;
  }

  function handleMouseNav(event: MouseEvent) {
    if (event.button !== 3 && event.button !== 4) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.type !== 'mouseup') return;
    if (event.button === 3) {
      if (contextRequest) { contextRequest = null; return; }
      if (topMenu) { topMenu = ''; return; }
      if (fontPopupOpen) { fontPopupOpen = false; return; }
      if (homeComponent?.dismissTransientMenu?.()) return;
      if (quickSearchOpen) { quickSearchOpen = false; return; }
      if (timingEditorOpen) { timingEditorOpen = false; return; }
      if (lyricPosterOpen) { lyricPosterOpen = false; return; }
      if (lyricsManagerOpen) { lyricsManagerOpen = false; contextLyricsSong = null; return; }
      if (effectsModalOpen) { effectsModalOpen = false; return; }
      if (playlistToolsOpen) { playlistToolsOpen = false; return; }
      if (listenTogetherOpen) { listenTogetherOpen = false; return; }
      if (settingsOpen) { settingsOpen = false; return; }
      if (immersiveOpen) { immersiveOpen = false; immersiveStartKaraoke = false; return; }
      if (theater) { void setTheater(false); return; }
      goBack();
    } else if (event.button === 4) {
      if (hasAnyOverlay() || topMenu || fontPopupOpen) return;
      goForward();
    }
  }

  $effect(() => {
    void view;
    void libraryTab;
    void libraryLocalId;
    void librarySelection?.id;
    void artistStack.length;
    void activeArtist?.id;
    void activeArtist?.name;
    void submitted;
    void searchScope;
    void searchTab;
    if (!navRestoring) recordNav();
  });
  const libraryTracksForArtist = $derived.by(() => {
    const map = new Map<string, Song>();
    for (const s of favorites) if (s.id) map.set(s.id, s);
    for (const s of downloads) if (s.id && !map.has(s.id)) map.set(s.id, s);
    for (const h of history) if (h.song?.id && !map.has(h.song.id)) map.set(h.song.id, h.song);
    return [...map.values()];
  });
  let settingsOpen = $state(false);
  let settingsSection = $state<'general'|'shortcuts'|'devices'|'discord'|'history'|'appearance'|'playback'|'storage'|'about'>('general');
  let settingsMessage = $state('');
  let desktop = $state<DesktopStatus>();
  let desktopBusy = $state(false);
  let sidebarPlaylists = $state<Song[]>([]);
  let playlistsSyncing = false;
  let lastPlaylistSyncAt = 0;
  function loadSidebarPlaylists() {
    try {
      const remote = JSON.parse(localStorage.getItem('browser-library:lists') ?? '[]');
      if (Array.isArray(remote)) {
        const seen = new Set<string>();
        const list: Song[] = [];
        for (const c of remote) {
          if (typeof c?.id !== 'string' || typeof c?.title !== 'string') continue;
          const id = c.id.startsWith('VL') ? c.id : 'VL' + c.id;
          if (seen.has(id)) continue;
          seen.add(id);
          list.push({ ...c, kind: 'playlist', id });
        }
        sidebarPlaylists = list;
      }
    } catch {}
  }
  async function syncAccountPlaylists(silent = true) {
    if (!isTauri() || playlistsSyncing || isOffline) return;
    playlistsSyncing = true;
    try {
      const remote = await invoke<Song[]>('account_playlists');
      if (Array.isArray(remote) && remote.length > 0) {
        const seen = new Set<string>();
        const list: Song[] = [];
        const stored: Array<{ id: string; title: string; detail: string; cover: string; kind: string }> = [];
        for (const c of remote) {
          if (typeof c?.id !== 'string' || typeof c?.title !== 'string') continue;
          const id = c.id.startsWith('VL') ? c.id : 'VL' + c.id;
          if (seen.has(id)) continue;
          seen.add(id);
          list.push({ ...c, kind: 'playlist', id });
          stored.push({
            id: id.startsWith('VL') ? id.slice(2) : id,
            title: c.title,
            detail: c.detail || '',
            cover: c.cover || '',
            kind: 'playlist',
          });
        }
        if (list.length > 0) {
          sidebarPlaylists = list;
          lastPlaylistSyncAt = Date.now();
          try {
            localStorage.setItem('browser-library:lists', JSON.stringify(stored));
          } catch {}
          window.dispatchEvent(new CustomEvent('ytm-playlists-updated', { detail: list }));
          if (!silent) showToast(`已同步 ${list.length} 个账号歌单`);
        }
      } else if (!silent) {
        showToast('未检测到账号歌单，请先登录 YouTube Music');
      }
    } catch (reason) {
      if (!silent) showToast(String(reason));
    } finally {
      playlistsSyncing = false;
    }
  }
  async function handleContextAddToPlaylist(item: ContextMenuItem, playlist: ContextMenuItem) {
    showToast(`正在将「${item.title}」加入「${playlist.title}」…`);
    try {
      await invoke('account_playlist_add_song', { playlistId: playlist.id, videoId: item.id });
      const bareId = playlist.id.replace(/^(?:VL)+/, '');
      try { localStorage.removeItem('browser-library-v3:' + bareId); } catch {}
      window.dispatchEvent(new CustomEvent('ytm-playlist-mutated', { detail: { id: playlist.id } }));
      showToast(`已将「${item.title}」加入歌单「${playlist.title}」并同步至账号`);
      void syncAccountPlaylists(true);
    } catch (reason) {
      const msg = String(reason);
      error = msg;
      showToast(msg);
    }
  }
  let locale = $state(readLocale());
  const t = $derived.by(() => { const language = locale; return (text:string)=>translate(language,text); });
  function changeLocale(value:Locale) {
    try { saveLocale(value); locale=value; }
    catch { settingsMessage = '无法保存语言设置。'; }
  }

  async function updateDesktop(change?:Partial<DesktopPreferences>, autostart?:boolean) {
    desktopBusy = true;
    settingsMessage = '';
    try {
      const preferences = change && desktop ? {...desktop.preferences,...change} : undefined;
      desktop=await invoke<DesktopStatus>('desktop_settings',{preferences,autostart});
      if (typeof desktop?.preferences?.offlineMode === 'boolean') {
        manualOfflineMode = desktop.preferences.offlineMode;
      }
    } catch (reason) { settingsMessage=String(reason); }
    finally { desktopBusy=false; }
  }
  type DailyBetterLyricsVerifyResult = {
    status: 'verified' | 'already_today' | 'skipped_offline' | 'disabled' | 'cooldown' | 'failed';
    date: string | null;
    message: string | null;
    authorized: boolean;
    expiresAtMs: number;
  };
  let betterLyricsCheckBusy = false;
  async function runDailyBetterLyricsVerify(force = false) {
    if (!isTauri() || isOffline || betterLyricsCheckBusy) return;
    betterLyricsCheckBusy = true;
    try {
      const res = await invoke<DailyBetterLyricsVerifyResult>('ensure_daily_better_lyrics_verify', { force });
      if (res) {
        window.dispatchEvent(new CustomEvent('ytm-better-lyrics-updated', { detail: res }));
        if (res.status === 'verified' && force) {
          window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'));
        }
      }
    } catch {} finally {
      betterLyricsCheckBusy = false;
    }
  }
  async function setOfflineMode(enabled: boolean) {
    manualOfflineMode = enabled;
    if (desktop) {
      desktop = { ...desktop, preferences: { ...desktop.preferences, offlineMode: enabled } };
    }
    if (isTauri()) {
      try {
        const persisted = await invoke<boolean>('set_offline_mode', { enabled });
        manualOfflineMode = persisted;
        if (desktop) {
          desktop = { ...desktop, preferences: { ...desktop.preferences, offlineMode: persisted } };
        }
      } catch (reason) {
        settingsMessage = String(reason);
      }
    }
    showToast(manualOfflineMode ? '已开启离线模式' : '已退出离线模式');
  }
  async function syncOfflineSongs(allowBackfill = false) {
    if (!isTauri()) return;
    try {
      const metas = await invoke<OfflineSongMeta[]>('list_offline_songs');
      if (!Array.isArray(metas)) return;
      const existingById = new Map(downloads.map(s => [s.id, s]));
      const coverEntries: Record<string, string> = {};
      const merged: Song[] = metas.map(meta => {
        const prev = existingById.get(meta.id);
        const localCover = meta.localCoverPath ? convertFileSrc(meta.localCoverPath) : prev?.localCover;
        if (localCover) coverEntries[meta.id] = localCover;
        return {
          id: meta.id,
          title: meta.title || prev?.title || meta.id,
          detail: meta.artist || prev?.detail || '',
          album: meta.album || prev?.album || '',
          cover: meta.artwork || prev?.cover || '',
          ...(localCover ? { localCover } : {}),
        };
      });
      downloads = merged;
      setLocalCoverRegistry(coverEntries);
      try { localStorage.setItem('offline-songs', JSON.stringify(merged)); } catch {}
      // Hydrate data-URL covers for tracks with local cover art (works reliably under strict CSP)
      const toHydrate = metas.filter(m => m.hasLocalCover).slice(0, 60);
      if (toHydrate.length) {
        void (async () => {
          for (const m of toHydrate) {
            try {
              const dataUrl = await invoke<string | null>('get_offline_cover_data_url', { id: m.id });
              if (dataUrl) registerLocalCover(m.id, dataUrl);
            } catch {}
          }
        })();
      }
      if (allowBackfill && !offlineAssetsBackfilled && !isOffline && !isWeakNetwork && metas.some(m => !m.hasLocalCover || !m.hasLrc)) {
        offlineAssetsBackfilled = true;
        void invoke<number>('backfill_offline_assets')
          .then(count => { if (count > 0) void syncOfflineSongs(false); })
          .catch(() => {});
      }
    } catch {}
  }
  function isTrackPlayableOffline(id?: string | null): boolean {
    if (!id) return true; // Local file without 11-char YT id
    if (!/^[\w-]{11}$/.test(id)) return true;
    return downloadedIds.has(id);
  }
  function findNextOfflineQueueIndex(startIndex: number, direction: 1 | -1): number | null {
    const len = playback.queue.length;
    if (len === 0) return null;
    for (let step = 1; step <= len; step++) {
      const raw = startIndex + direction * step;
      if (!playback.repeatAll && (raw < 0 || raw >= len)) break;
      const idx = ((raw % len) + len) % len;
      if (idx === startIndex && step < len) continue;
      const qId = playback.queueIds?.[idx] ?? playback.queueSongs?.[idx]?.id ?? null;
      if (isTrackPlayableOffline(qId)) return idx;
    }
    return null;
  }
  async function chooseIcon(reset:boolean) {
    if (!desktop) return;
    desktopBusy=true;
    settingsMessage='';
    try { desktop.customIcon=await invoke<boolean>('desktop_icon',{reset}); }
    catch (reason) { settingsMessage=String(reason); }
    finally { desktopBusy=false; }
  }
  function windowControl(action:'minimize'|'maximize'|'close') {
    void invoke('window_control',{action}).catch(reason=>error=String(reason));
  }
  let version = $state('');
  type Usage = {tracks:number;bytes:number};
  let storageDetails = $state<StorageBreakdown>();
  let lyricsUsage = $state<Usage>();
  let hotkeys = $state<HotkeyStatus>();
  let hotkeysBusy = $state(false);

  async function updateHotkeys(enabled?:boolean, bindings?:(Hotkey|null)[]) {
    hotkeysBusy = true;
    try { hotkeys = await invoke<HotkeyStatus>('global_hotkeys', {enabled, bindings}); }
    catch (reason) {
      if (hotkeys) hotkeys = {...hotkeys, error:String(reason)};
      else settingsMessage = String(reason);
    }
    finally { hotkeysBusy = false; }
  }
  async function refreshStorage() {
    try {
      const localStats = lyricsCacheStats();
      const diskStats = isTauri()
        ? await invoke<{ tracks: number; bytes: number }>('lyrics_cache_info').catch(() => ({ tracks: 0, bytes: 0 }))
        : { tracks: 0, bytes: 0 };
      lyricsUsage = {
        tracks: Math.max(localStats.tracks, diskStats.tracks),
        bytes: localStats.bytes + diskStats.bytes,
      };
      storageDetails = await invoke<StorageBreakdown>('storage_breakdown');
    } catch (reason) { settingsMessage = String(reason); }
  }
  async function clearCache() {
    try {
      clearLyricsCache();
      if (isTauri()) await invoke('clear_disk_lyrics_cache');
      settingsMessage = '已清空本版本及硬盘中的歌词缓存。';
    }
    catch { settingsMessage = '无法清空歌词缓存。'; }
    await refreshStorage();
  }
  async function settingsAction(action: 'open_offline_folder') {
    settingsMessage = '';
    try { await invoke(action); }
    catch (reason) { settingsMessage = String(reason); }
  }
  function buildDiagnosticsText() {
    const summary = {
      app: 'YTM Desk Next',
      version: version || '1.1.1',
      platform: 'Windows',
      exportedAt: new Date().toISOString(),
      engine: audioEngine?.engine ?? null,
      mpvAvailable: audioEngine?.mpvAvailable ?? false,
      transport: playback.transport ?? 'idle',
      playing: playback.playing,
      queueLength: playback.queue.length,
      restoreQueue: playback.restoreQueue,
      globalHotkeys: hotkeys?.enabled ?? false,
      smartDownloads: smart,
      discordEnabled,
    };
    return `YTM Desk Next Diagnostics\n` + Object.entries(summary).map(([k, v]) => `${k}=${v}`).join('\n') + '\n';
  }
  async function copyDiagnostics() {
    try { await navigator.clipboard.writeText(buildDiagnosticsText()); settingsMessage = '已复制诊断摘要。'; }
    catch { settingsMessage = '无法复制到剪贴板。'; }
  }
  async function exportDiagnostics() {
    settingsMessage = '';
    try {
      const saved = await invoke<boolean>('save_diagnostics_report', {
        content: buildDiagnosticsText(),
        filename: `ytm-desk-next-v${version || '0.9.2'}-diagnostics.txt`,
      });
      if (saved) settingsMessage = '已导出诊断报告档案。';
    } catch (reason) {
      settingsMessage = String(reason);
    }
  }
  let theater = $state(false);
  let theaterTransition = false;
  type AudioEngine = 'windows' | 'libmpv';
  type EngineStatus = {engine:AudioEngine; mpvAvailable:boolean};
  let audioEngine = $state<EngineStatus|null>(null);
  let engineBusy = $state(false);
  let engineError = $state('');
  const audioTransport = $derived(
    playback.transport?.startsWith('libmpv') ? 'libmpv' :
    playback.transport?.startsWith('windows') ? 'Windows 原生' :
    playback.transport === 'compatibility' ? '兼容播放' : '');
  async function getAudioEngine(engine?: AudioEngine) {
    engineBusy = true;
    engineError = '';
    try { audioEngine = await invoke<EngineStatus>('audio_engine',{engine}); }
    catch (reason) { engineError = String(reason); }
    finally { engineBusy = false; }
  }
  function openSettings() {
    settingsSection = 'general';
    settingsMessage = '';
    settingsOpen = true;
    if (isTauri()) {
      if (!desktop) void updateDesktop();
      void getAudioEngine();
      void updateHotkeys();
      void refreshStorage();
      if (!version) void getVersion().then(value => version = value).catch(() => {});
    }
  }
  let backView = $state<Exclude<View, 'now'>>('home');
  let libraryTab = $state<'playlists' | 'favorites' | 'history' | 'recap' | 'offline' | 'local' | 'stats'>('playlists');
  let libraryLocalId = $state('');
  let librarySelection = $state<Song | null>(null);
  let sideQueue = $state(false);
  let sideLyrics = $state(false);
  let sideComments = $state(false);
  let appearance = $state(readAppearance());
  const panelOpen = $derived(view === 'now' && (appearance.tabbedPlayer || theater) || sideQueue || sideLyrics || sideComments);
  const lyricsVisible = $derived(panelOpen && panel === 'lyrics');
  const commentsVisible = $derived(panelOpen && panel === 'comments');
  let effectsModalOpen = $state(false);
  let fontPopupOpen = $state(false);
  let lyricFontScale = $state(100);
  let miniMode = $state(false);
  let topMenu = $state<'' | 'remote' | 'discord'>('');
  let syncConnected = $state(false);
  let toastMessage = $state('');
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let userAliasLabel = $state('');
  const GUEST_MODE_KEY = 'ytm-guest-mode';
  const GUEST_LOGIN_KEY = 'ytm-guest-one-time-login';
  const GUEST_EXPIRES_KEY = 'ytm-guest-expires-at';

  function nextLocalMidnightMs(now = new Date()): number {
    return new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 0, 0).getTime();
  }

  function readGuestExpiresAt(): number | null {
    if (typeof localStorage === 'undefined') return null;
    const raw = Number(localStorage.getItem(GUEST_EXPIRES_KEY));
    return Number.isFinite(raw) && raw > 0 ? raw : null;
  }

  let accountSignedIn = $state(false);
  let accountExpired = $state(false);
  let dismissedExpiredBanner = $state(false);
  let guestMode = $state(
    typeof localStorage !== 'undefined' && localStorage.getItem(GUEST_MODE_KEY) === '1'
  );
  let guestOneTimeLogin = $state(
    typeof localStorage !== 'undefined' && localStorage.getItem(GUEST_LOGIN_KEY) === '1'
  );
  let guestExpiresAt = $state<number | null>(readGuestExpiresAt());
  let guestExpiring = false;

  function persistGuestState(mode: boolean, oneTime: boolean, expiresAt: number | null) {
    try {
      if (mode) localStorage.setItem(GUEST_MODE_KEY, '1');
      else localStorage.removeItem(GUEST_MODE_KEY);
      if (oneTime) localStorage.setItem(GUEST_LOGIN_KEY, '1');
      else localStorage.removeItem(GUEST_LOGIN_KEY);
      if (expiresAt && (mode || oneTime)) localStorage.setItem(GUEST_EXPIRES_KEY, String(expiresAt));
      else localStorage.removeItem(GUEST_EXPIRES_KEY);
    } catch {}
  }

  async function expireGuestSession(reason: 'midnight' | 'manual') {
    if (guestExpiring) return;
    guestExpiring = true;
    const wasOneTimeLogin = guestOneTimeLogin;
    guestMode = false;
    guestOneTimeLogin = false;
    guestExpiresAt = null;
    persistGuestState(false, false, null);
    try {
      if (wasOneTimeLogin) {
        if (isTauri()) {
          await invoke('account_logout').catch(() => {});
        }
        clearAccountLocalCaches();
        clearTimeout(historySaveTimer);
        history = [];
        favorites = [];
        sidebarPlaylists = [];
        accountProfile = { name: '', avatar: '' };
        accountSignedIn = false;
        accountExpired = false;
        homeComponent?.libraryChanged([], false);
        window.dispatchEvent(new CustomEvent('ytm-account-reset'));
        window.dispatchEvent(new CustomEvent('ytm-playlists-updated', { detail: [] }));
        showToast(
          reason === 'midnight'
            ? t('游客单次登录已到午夜 12:00，已自动退出登录')
            : t('已退出游客单次登录')
        );
      } else {
        showToast(
          reason === 'midnight'
            ? t('已到午夜 12:00，游客模式已自动退出')
            : t('已退出游客模式')
        );
      }
    } finally {
      guestExpiring = false;
    }
  }

  function startGuestOneTimeLogin() {
    const expiresAt = nextLocalMidnightMs();
    guestMode = true;
    guestOneTimeLogin = true;
    guestExpiresAt = expiresAt;
    persistGuestState(true, true, expiresAt);
    showToast(t('已进入游客单次登录 · 将于午夜 12:00 自动退出'));
  }

  function setGuestMode(next: boolean, navigateHome = false) {
    if (!next) {
      if (!guestMode && !guestOneTimeLogin) {
        if (navigateHome) goHome();
        return;
      }
      void expireGuestSession('manual');
      if (navigateHome) goHome();
      return;
    }
    const expiresAt = guestExpiresAt && guestExpiresAt > Date.now() ? guestExpiresAt : nextLocalMidnightMs();
    guestMode = true;
    guestExpiresAt = expiresAt;
    persistGuestState(true, guestOneTimeLogin, expiresAt);
    showToast(t('已进入游客模式 · 单次会话将于午夜 12:00 自动退出'));
    if (navigateHome) goHome();
  }

  $effect(() => {
    if (!guestMode && !guestOneTimeLogin) return;
    const deadline = guestExpiresAt ?? nextLocalMidnightMs();
    if (guestExpiresAt !== deadline) {
      guestExpiresAt = deadline;
      persistGuestState(guestMode, guestOneTimeLogin, deadline);
    }
    const checkNow = () => {
      if ((guestMode || guestOneTimeLogin) && Date.now() >= deadline) {
        void expireGuestSession('midnight');
      }
    };
    checkNow();
    const delay = Math.min(2_147_483_000, Math.max(1000, deadline - Date.now() + 250));
    const timer = window.setTimeout(checkNow, delay);
    const interval = window.setInterval(checkNow, 60_000);
    const onResume = () => {
      if (document.visibilityState === 'visible') checkNow();
    };
    window.addEventListener('focus', checkNow);
    document.addEventListener('visibilitychange', onResume);
    return () => {
      window.clearTimeout(timer);
      window.clearInterval(interval);
      window.removeEventListener('focus', checkNow);
      document.removeEventListener('visibilitychange', onResume);
    };
  });
  function clearAccountLocalCaches() {
    try {
      localStorage.removeItem('browser-library:lists');
      localStorage.removeItem('account-home-enabled');
      const toRemove: string[] = [];
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k && (k.startsWith('browser-library:') || k.startsWith('browser-library-v3:'))) {
          toRemove.push(k);
        }
      }
      for (const k of toRemove) localStorage.removeItem(k);
    } catch {}
  }
  let accountProfile = $state<{ name: string; avatar: string }>({ name: '', avatar: '' });
  let lyricRefreshNonce = $state(0);
  let sidebarWidth = $state(390);
  let sidebarDragging = $state(false);
  let contextRequest = $state<ContextMenuRequest | null>(null);
  let contextLyricsSong = $state<Song | null>(null);
  type UpdateBannerInfo = {
    currentVersion: string;
    latestVersion: string;
    hasUpdate: boolean;
    isPrerelease?: boolean;
    releaseUrl: string;
    downloadUrl: string;
    notes: string;
  };
  let availableUpdate = $state<UpdateBannerInfo | null>(null);
  let updateInstalling = $state(false);

  async function checkAppUpdateSilently(ignoreSkip = false) {
    if (!isTauri()) return;
    try {
      const res = await invoke<UpdateBannerInfo>('check_app_update', { includePrerelease: false });
      if (!res?.hasUpdate || !res.latestVersion) return;
      if (!ignoreSkip) {
        let skipped = '';
        try { skipped = localStorage.getItem('ytm-skipped-update-version') ?? ''; } catch {}
        if (skipped === res.latestVersion) return;
      }
      availableUpdate = res;
    } catch {}
  }

  async function installAvailableUpdate() {
    if (!availableUpdate || updateInstalling) return;
    updateInstalling = true;
    try {
      await invoke('open_fallback_builds');
      availableUpdate = null;
    } catch (reason) {
      showToast(String(reason));
    } finally {
      updateInstalling = false;
    }
  }

  function skipAvailableUpdate() {
    if (availableUpdate?.latestVersion) {
      try { localStorage.setItem('ytm-skipped-update-version', availableUpdate.latestVersion); } catch {}
    }
    availableUpdate = null;
  }

  async function resolveCollectionItems(item: ContextMenuItem, preloaded?: ContextMenuItem[]): Promise<Song[]> {
    if (preloaded?.length) return preloaded as Song[];
    try {
      const cached: Song[] = JSON.parse(localStorage.getItem('browser-library:' + item.id.replace(/^VL/, '')) ?? '[]');
      if (cached.length) return cached;
    } catch {}
    try {
      const res = await invoke<{ tracks: Song[] }>('collection_details', { id: item.id });
      if (res?.tracks?.length) return res.tracks;
    } catch {}
    return [];
  }

  function shareUrlFor(item: ContextMenuItem, isCollection: boolean): string {
    if (!isCollection && /^[\w-]{11}$/.test(item.id)) return `https://music.youtube.com/watch?v=${item.id}`;
    if (item.id.startsWith('VL')) return `https://music.youtube.com/playlist?list=${encodeURIComponent(item.id.slice(2))}`;
    return `https://music.youtube.com/browse/${encodeURIComponent(item.id)}`;
  }

  function isCollectionContextItem(item: ContextMenuItem, collectionTracks?: ContextMenuItem[]): boolean {
    if (collectionTracks !== undefined) return true;
    const kind = (item.kind ?? '').toLowerCase();
    if (!kind || kind === 'song' || kind === 'video') return !/^[\w-]{11}$/.test(item.id);
    return true;
  }

  async function handleContextPlay(item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) {
    if (isCollectionContextItem(item, collectionTracks)) {
      const rows = await resolveCollectionItems(item, collectionTracks);
      if (rows.length) void queueSongs(rows, 'play');
      else showToast('未能读取合集曲目');
    } else {
      void playOnline(item as Song);
    }
  }

  async function handleContextQueue(item: ContextMenuItem, mode: 'next' | 'append', collectionTracks?: ContextMenuItem[]) {
    if (isCollectionContextItem(item, collectionTracks)) {
      const rows = await resolveCollectionItems(item, collectionTracks);
      if (rows.length) void queueSongs(rows, mode);
      else showToast('未能读取合集曲目');
    } else {
      void queueSongs([item as Song], mode);
    }
  }

  async function handleContextRadio(item: ContextMenuItem) {
    await playOnline(item as Song, false);
    openRadio();
  }

  async function handleContextDownload(item: ContextMenuItem, collectionTracks?: ContextMenuItem[]) {
    if (isCollectionContextItem(item, collectionTracks)) {
      const rows = await resolveCollectionItems(item, collectionTracks);
      if (rows.length) void downloadCollection(rows);
      else showToast('未能读取合集曲目');
    } else {
      void downloadCollection([item as Song]);
    }
  }

  async function handleContextCopyShare(item: ContextMenuItem, isCollection: boolean) {
    try {
      await navigator.clipboard.writeText(shareUrlFor(item, isCollection));
      showToast('已复制分享链接');
    } catch {
      showToast('无法写入剪贴板');
    }
  }

  function handleContextOpenWeb(item: ContextMenuItem, isCollection: boolean) {
    if (!isTauri()) return;
    if (!isCollection && /^[\w-]{11}$/.test(item.id)) {
      void invoke('open_ytm_web_player', { videoId: item.id });
    } else {
      const url = shareUrlFor(item, isCollection);
      try { navigator.clipboard.writeText(url).catch(() => {}); } catch {}
      showToast(`已复制官网地址：${item.title}`);
    }
  }

  function handleContextBlockArtist(artist: string) {
    const clean = artist.trim();
    if (!clean) return;
    if (!blockedArtists.some(a => a.toLowerCase() === clean.toLowerCase())) {
      setBlockedArtists([...blockedArtists, clean]);
    }
    showToast(`已屏蔽艺人：${clean}`);
  }

  function setSidebarWidth(next: number) {
    sidebarWidth = Math.max(320, Math.min(800, Math.round(next)));
    try { localStorage.setItem('sidebar-width', String(sidebarWidth)); } catch {}
  }

  function onResizerPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    sidebarDragging = true;
    const startX = e.clientX;
    const startW = sidebarWidth;
    const onMove = (ev: PointerEvent) => {
      setSidebarWidth(startW + (startX - ev.clientX));
    };
    const stop = () => {
      sidebarDragging = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', stop);
      window.removeEventListener('pointercancel', stop);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', stop);
    window.addEventListener('pointercancel', stop);
  }

  function onResizerKeyDown(e: KeyboardEvent) {
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      setSidebarWidth(sidebarWidth + 24);
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      setSidebarWidth(sidebarWidth - 24);
    }
  }

  function showToast(msg: string) {
    toastMessage = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toastMessage = ''; }, 2400);
  }

  function changeLyricFontScale(next: number) {
    lyricFontScale = Math.max(80, Math.min(160, next));
    try { localStorage.setItem('lyric-font-scale', String(lyricFontScale)); } catch {}
  }

  async function copyShareLink() {
    const url = currentSongId ? `https://music.youtube.com/watch?v=${currentSongId}` : 'https://music.youtube.com/';
    try {
      await navigator.clipboard.writeText(url);
      showToast(t(currentSongId ? '已复制当前歌曲链接' : '已复制 YouTube Music 链接'));
    } catch {
      showToast('无法写入剪贴板');
    }
  }

  let miniModeTransition = false;
  async function toggleMiniMode() {
    if (miniModeTransition) return;
    miniModeTransition = true;
    const next = !miniMode;
    try {
      if (next && theater) await setTheater(false);
      if (isTauri()) await invoke('window_control', { action: next ? 'mini_enter' : 'mini_exit' });
      miniMode = next;
    } catch (reason) {
      showToast(String(reason));
    } finally {
      miniModeTransition = false;
    }
  }

  type CommentRow = { id: string; author: string; avatar: string; text: string; published: string; likes: string };
  type CommentsPayload = { total: string; comments: CommentRow[] };
  let commentsData = $state<CommentsPayload | null>(null);
  let commentsLoading = $state(false);
  let commentsError = $state('');
  let commentSort = $state<'top' | 'newest'>('top');
  let commentsLoadedKey = '';

  $effect(() => {
    const id = currentSongId;
    const sort = commentSort;
    if (!commentsVisible || !id || !isTauri()) return;
    const key = `${id}:${sort}`;
    if (commentsLoadedKey === key) return;
    commentsLoadedKey = key;
    let active = true;
    commentsLoading = true;
    commentsError = '';
    void invoke<CommentsPayload>('track_comments', { id, sort })
      .then(res => { if (active) commentsData = res; })
      .catch(err => { if (active) commentsError = String(err); })
      .finally(() => { if (active) commentsLoading = false; });
    return () => { active = false; };
  });

  $effect(() => {
    if (!isTauri()) return;
    try {
      const savedScale = Number(localStorage.getItem('lyric-font-scale') ?? '100');
      if (Number.isFinite(savedScale) && savedScale >= 80 && savedScale <= 160) lyricFontScale = savedScale;
      const savedWidth = Number(localStorage.getItem('sidebar-width') ?? '390');
      if (Number.isFinite(savedWidth) && savedWidth >= 320 && savedWidth <= 800) sidebarWidth = Math.round(savedWidth);
      userAliasLabel = localStorage.getItem('next-home-alias') ?? '';
    } catch {}
    void invoke<{ lastfmUsername?: string; listenbrainz?: boolean }>('listening_sync_status')
      .then(s => { syncConnected = !!(s?.lastfmUsername || s?.listenbrainz); })
      .catch(() => {});
    void invoke<{ name: string; avatar: string }>('account_profile')
      .then(p => { if (p) accountProfile = p; })
      .catch(() => {});
    void invoke<{ signedIn: boolean; expired: boolean; profile?: { name: string; avatar: string } }>('account_status', { verify: !isOffline })
      .then(st => {
        if (!st) return;
        accountSignedIn = !!st.signedIn;
        accountExpired = !!st.expired;
        if (st.profile && (st.profile.name || st.profile.avatar)) {
          accountProfile = { name: st.profile.name, avatar: st.profile.avatar };
        }
      })
      .catch(() => {});
    void invoke('migrate_electron_cache').catch(() => {});
    let unlistenProfile: (() => void) | undefined;
    let unlistenAccountChanged: (() => void) | undefined;
    void listen<{ name: string; avatar: string }>('account-profile-updated', ev => {
      if (ev.payload) accountProfile = ev.payload;
    }).then(fn => { unlistenProfile = fn; });
    window.addEventListener('ytm-account-reset', () => {
      clearTimeout(historySaveTimer);
      history = [];
      favorites = [];
      try {
        localStorage.removeItem('listening-history');
        localStorage.removeItem('desktop-favorites');
        localStorage.removeItem('next-home-shortcuts');
        localStorage.removeItem('home-shortcuts-v1');
      } catch {}
      loadSidebarPlaylists();
    });
    void listen<{ signedIn: boolean; expired: boolean; profile?: { name: string; avatar: string } }>('account-changed', ev => {
      const p = ev.payload;
      if (!p) return;
      const wasSignedIn = accountSignedIn;
      accountSignedIn = !!p.signedIn;
      accountExpired = !!p.expired;
      if (p.expired) dismissedExpiredBanner = false;
      accountProfile = {
        name: p.profile?.name ?? '',
        avatar: p.profile?.avatar ?? '',
      };
      if (!p.signedIn) {
        clearAccountLocalCaches();
        sidebarPlaylists = [];
        homeComponent?.libraryChanged([], false);
        window.dispatchEvent(new CustomEvent('ytm-playlists-updated', { detail: [] }));
        if (p.expired) {
          showToast('登录状态已过期，请重新登录');
        } else if (wasSignedIn) {
          showToast('已退出登录');
        }
      } else {
        dismissedExpiredBanner = false;
        loadSidebarPlaylists();
        void syncAccountPlaylists(true);
        if (!wasSignedIn) {
          showToast(`已登录：${accountProfile.name || 'YouTube Music'}`);
        }
      }
    }).then(fn => { unlistenAccountChanged = fn; });
    let unlistenEnrich: (() => void) | undefined;
    void listen<{ key: string; lines: LyricLine[]; sources: string[]; note: string }>('lyrics-enrich-progress', ev => {
      const p = ev.payload;
      if (!p?.key || !Array.isArray(p.lines) || !p.lines.length) return;
      if (p.key !== enrichmentKey) return;
      enrichedMap = {
        ...enrichedMap,
        [p.key]: { lines: sanitizeJapaneseRomanization(p.lines), note: p.note || '', error: '' },
      };
    }).then(fn => { unlistenEnrich = fn; });
    const onLyricsRefresh = () => {
      clearLyricsCache();
      enrichedMap = {};
      enrichmentNonce += 1;
      lyricRefreshNonce += 1;
    };
    const onUpdateChannelChanged = () => {
      void checkAppUpdateSilently(true);
    };
    const unsubContextMenu = registerContextMenuListener(req => { contextRequest = req; });
    window.addEventListener('ytm-lyrics-refresh', onLyricsRefresh);
    window.addEventListener('ytm-update-channel-changed', onUpdateChannelChanged);
    return () => {
      unlistenProfile?.();
      unlistenAccountChanged?.();
      unlistenEnrich?.();
      unsubContextMenu();
      window.removeEventListener('ytm-lyrics-refresh', onLyricsRefresh);
      window.removeEventListener('ytm-update-channel-changed', onUpdateChannelChanged);
    };
  });
  let searchInput: HTMLInputElement;
  let searchMoodShelves = $state<{ title: string; items: Song[] }[]>([]);
  let searchMoodLoaded = false;
  async function loadSearchMoods() {
    if (searchMoodLoaded) return;
    searchMoodLoaded = true;
    try {
      const shelves = await invoke<{ title: string; items: Song[] }[]>('browse_shelves', { explore: true, moods: true });
      if (shelves?.length) searchMoodShelves = shelves;
    } catch {}
  }
  const repeatLabel = $derived(playback.repeatOne ? '单曲循环' : playback.repeatAll ? '列表循环' : '关闭循环');
  function openLibrary(tab: typeof libraryTab) {
    if (tab === 'stats') listeningStats.flush();
    libraryTab = tab;
    libraryLocalId = '';
    librarySelection = null;
    view = 'music-library';
  }
  function openSearch() {
    view = 'search';
    void loadSearchMoods();
    searchInput?.focus();
  }
  function openNow() {
    if (view !== 'now') backView = view;
    view = 'now';
  }
  function closeNow() {
    if (theater) {
      void setTheater(false);
      return;
    }
    if (canGoBack && navHistory[navCursor - 1]?.view !== 'now') {
      goBack();
      return;
    }
    view = backView;
  }
  async function setTheater(enabled:boolean) {
    if (theaterTransition) return;
    theaterTransition = true;
    try {
      if (enabled && miniMode) {
        if (isTauri()) await invoke('window_control', { action: 'mini_exit' });
        miniMode = false;
      }
      if (isTauri()) await getCurrentWindow().setFullscreen(enabled);
      if (enabled) { panel = 'lyrics'; openNow(); }
      theater = enabled;
    } catch (reason) { error = String(reason); }
    finally { theaterTransition = false; }
  }
  function toggleNow() { if (view === 'now') closeNow(); else openNow(); }
  function toggleLyrics() {
    if (!appearance.tabbedPlayer && !theater) {
      sideLyrics = !sideLyrics;
      sideQueue = false;
      sideComments = false;
      panel = 'lyrics';
      return;
    }
    if (view === 'now' && panel === 'lyrics') { closeNow(); return; }
    panel = 'lyrics';
    openNow();
  }
  function toggleQueue() {
    if (!appearance.tabbedPlayer && !theater) {
      sideQueue = !sideQueue;
      sideLyrics = false;
      sideComments = false;
      panel = 'queue';
      return;
    }
    if (view === 'now' && panel === 'queue') { closeNow(); return; }
    panel = 'queue';
    if (view !== 'now') openNow();
  }
  function toggleComments() {
    if (!appearance.tabbedPlayer && !theater) {
      sideComments = !sideComments;
      sideLyrics = false;
      sideQueue = false;
      panel = 'comments';
      return;
    }
    if (view === 'now' && panel === 'comments') { closeNow(); return; }
    panel = 'comments';
    openNow();
  }
  function clickPlayerSpace(event:MouseEvent) {
    if (topMenu && !(event.target as HTMLElement | null)?.closest('.top-utility-wrap')) topMenu = '';
    if (fontPopupOpen && !(event.target as HTMLElement | null)?.closest('.lyric-font-wrap')) fontPopupOpen = false;
    if (!appearance.emptyClick || settingsOpen || !(current || pending) || !(event.target instanceof HTMLElement)) return;
    if (event.target.matches('.transport,.player-center')) toggleNow();
    else if (view==='now' && event.target.matches('.album,.library')) closeNow();
  }
  function keyboard(event: KeyboardEvent) {
    const isTextInput = isTextInputTarget(event.target);

    if (event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey) {
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
        if (event.defaultPrevented || event.isComposing || isTextInput || hasAnyOverlay()) return;
        event.preventDefault();
        if (event.key === 'ArrowLeft') goBack();
        else goForward();
        return;
      }
    }
    if (event.key === 'F11') {
      if (event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      if (immersiveOpen) {
        immersiveOpen = false;
        immersiveStartKaraoke = false;
      }
      void setTheater(!theater);
      return;
    }
    if (event.defaultPrevented || event.isComposing) return;

    if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 'k') {
      if (
        settingsOpen ||
        effectsModalOpen ||
        lyricsManagerOpen ||
        timingEditorOpen ||
        lyricPosterOpen ||
        playlistToolsOpen ||
        listenTogetherOpen
      ) return;
      event.preventDefault();
      quickSearchOpen = !quickSearchOpen;
      if (quickSearchOpen) {
        quickSearchQuery = '';
        quickSearchResults = [];
        void tick().then(() => quickSearchInput?.focus());
      }
      return;
    }

    if (event.key === 'Escape') {
      // Layer 1: topmost context menu & transient popups
      if (contextRequest) { event.preventDefault(); contextRequest = null; return; }
      if (topMenu) { event.preventDefault(); topMenu = ''; return; }
      if (fontPopupOpen) { event.preventDefault(); fontPopupOpen = false; return; }
      if (homeComponent?.dismissTransientMenu?.()) { event.preventDefault(); return; }

      // Layer 2: modals & dialogs (sub-modals like CachedLyricsModal & LyricTimingEditor intercept in capture phase)
      if (quickSearchOpen) { event.preventDefault(); quickSearchOpen = false; return; }
      if (timingEditorOpen) { event.preventDefault(); timingEditorOpen = false; return; }
      if (lyricPosterOpen) { event.preventDefault(); lyricPosterOpen = false; return; }
      if (lyricsManagerOpen) { event.preventDefault(); lyricsManagerOpen = false; contextLyricsSong = null; return; }
      if (effectsModalOpen) { event.preventDefault(); effectsModalOpen = false; return; }
      if (playlistToolsOpen) { event.preventDefault(); playlistToolsOpen = false; return; }
      if (listenTogetherOpen) { event.preventDefault(); listenTogetherOpen = false; return; }
      if (settingsOpen) return; // Handled by native <dialog> oncancel (respecting search clear & shortcut recording)

      // Layer 3: Immersive / Karaoke / Theater overlays
      if (immersiveOpen) return; // Handled by KaraokeStudio (summary) -> ImmersiveView (pitchStudio -> close)
      if (theater) { event.preventDefault(); void setTheater(false); return; }

      // Layer 4: Active text inputs (dismiss top search suggestions; don't swallow Escape for other text inputs)
      if (searchFocused || event.target === searchInput) {
        event.preventDefault();
        searchFocused = false;
        searchInput?.blur();
        return;
      }
      if (isTextInput) return;

      // Layer 5: Side panels -> Now Playing -> Detail / Search state
      if (sideQueue || sideLyrics || sideComments) {
        event.preventDefault();
        sideQueue = false;
        sideLyrics = false;
        sideComments = false;
        return;
      }
      if (view === 'now') { event.preventDefault(); closeNow(); return; }
      if (view === 'artist') { event.preventDefault(); goBackFromArtist(); return; }
      if (view === 'home') {
        const snap = homeComponent?.getNavSnapshot?.();
        if (snap && (snap.detailId || snap.mixesViewOpen || snap.releasesViewOpen || snap.expanded || snap.activeMood !== 'all')) {
          event.preventDefault();
          if (snap.detailId) goBackFromHomeDetail();
          else if (canGoBack) goBack();
          else homeComponent?.showFeed();
          return;
        }
      }
      if (view === 'music-library' && (libraryLocalId || librarySelection)) {
        event.preventDefault();
        goBackFromLibraryDetail();
        return;
      }
      if (view === 'search' && submitted) {
        event.preventDefault();
        if (canGoBack) goBack();
        else clearSearchState();
        return;
      }
      return;
    }

    if (hasBlockingModal() || contextRequest) return;
    const noMod = !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey;

    if (!isTextInput && noMod && !busy) {
      if (event.code === 'Space' || event.key === ' ') {
        if (playback.queue.length || current) {
          event.preventDefault();
          if (!event.repeat) void control({ type: 'toggle' });
        }
        return;
      }
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
        if (current) {
          event.preventDefault();
          const delta = event.key === 'ArrowLeft' ? -5 : 5;
          const elapsed = lyricClock.advancing ? Math.min(2.5, Math.max(0, (performance.now() - lyricClock.at) / 1000)) : 0;
          const livePos = lyricClock.position + elapsed * lyricClock.rate;
          const maxPos = duration > 0 ? duration : Infinity;
          void control({ type: 'seek', value: Math.max(0, Math.min(maxPos, livePos + delta)) });
        }
        return;
      }
      if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
        event.preventDefault();
        nudgeVolume(event.key === 'ArrowUp' ? 0.05 : -0.05, true);
        return;
      }
      if (event.key === 'm' || event.key === 'M') {
        event.preventDefault();
        if (!event.repeat) toggleMute();
        return;
      }
    }
    if (!isTextInput && event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey && !busy) {
      if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
        event.preventDefault();
        nudgeVolume(event.key === 'ArrowUp' ? 0.01 : -0.01, true);
        return;
      }
    }

    const shortcut = matchShortcut(event);
    if (!shortcut) return;
    switch (shortcut.action) {
      case 'help':
        event.preventDefault();
        openSettings();
        settingsSection = 'shortcuts';
        return;
      case 'search':
        event.preventDefault();
        void (async () => {
          if (theater) { await setTheater(false); await tick(); }
          searchInput?.focus();
          searchInput?.select();
        })();
        return;
      case 'theater':
        event.preventDefault();
        void setTheater(!theater);
        return;
    }
    if (isTextInput || busy) return;
    if (shortcut.action === 'play' && (playback.queue.length || current)) {
      event.preventDefault();
      void control({type:'toggle'});
    } else if (shortcut.action === 'next' && (playback.hasNext || nextRadio)) {
      event.preventDefault();
      void control({type:'next'});
    } else if (shortcut.action === 'previous' && current) {
      event.preventDefault();
      void control({type:'previous'});
    } else if ((shortcut.action === 'back' || shortcut.action === 'forward') && current) {
      event.preventDefault();
      const maxPos = duration > 0 ? duration : Infinity;
      void control({type:'seek',value:Math.max(0,Math.min(maxPos,playback.position+(shortcut.action==='back'?-5:5)))});
    }
  }
  type Entry = {song: Song; last:number; count:number; year:number; annual:number};
  let history = $state<Entry[]>([]);
  const recentTopCover = $derived(playback.currentSong?.cover || history[0]?.song?.cover || '');
  let historyEnabled = $state(true);
  const totalListens = $derived(history.reduce((total, entry) => total + entry.count, 0));
  function setHistory(enabled:boolean) {
    try {
      localStorage.setItem('local-history-enabled', enabled ? '1' : '0');
      historyEnabled = enabled;
    } catch { settingsMessage = '无法保存播放历史设置。'; }
  }
  let favorites = $state<Song[]>([]);
  const favoriteIds = $derived(new Set(favorites.map(song => song.id)));
  function toggleFavorite(song: Song) {
    const next = favoriteIds.has(song.id) ? favorites.filter(item => item.id !== song.id) : [song,...favorites];
    try {
      localStorage.setItem('desktop-favorites',JSON.stringify(next));
      favorites = next;
      if (isTauri()) void invoke("publish_favorites",{songs:next}).catch(() => {});
    } catch { error = '无法保存本机收藏。'; }
  }
  let homeComponent: Home;
  function goHome(){homeComponent?.showFeed();view='home';}
  let historySaveTimer: ReturnType<typeof setTimeout> | undefined;
  function record(song:Song){
    if (!historyEnabled || guestMode) return;
    const year=new Date().getFullYear();
    const prev=history.find(h=>h.song.id===song.id);
    history=[{song,last:Date.now(),year,count:(prev?.count??0)+1,annual:(prev?.year===year?prev.annual:0)+1},...history.filter(h=>h.song.id!==song.id)].slice(0,1500);
    clearTimeout(historySaveTimer);
    historySaveTimer = setTimeout(() => {
      try{localStorage.setItem('listening-history',JSON.stringify(history))}catch{/* History remains available for this session. */}
    }, 900);
  }
  const listeningStats = createListeningStats();
  let lastPlaybackCheck = 0;
  let lastPlayed: string | null = null;
  let syncAccountHistory = $state(
    typeof localStorage !== 'undefined' ? localStorage.getItem('ytm-sync-account-history') !== '0' : true
  );
  let ytmReportedTrack = '';

  $effect(() => {
    const onSyncChange = (ev: Event) => {
      const detail = (ev as CustomEvent<boolean>).detail;
      if (typeof detail === 'boolean') syncAccountHistory = detail;
    };
    window.addEventListener('ytm-sync-account-history-changed', onSyncChange);
    return () => window.removeEventListener('ytm-sync-account-history-changed', onSyncChange);
  });

  function updatePlayback(next: Snapshot, restarted = false) {
    const song = next.currentSong;
    const sameTrack = next.index === playback.index && song?.id === playback.currentSong?.id;
    const looped = playback.repeatOne && playback.playing && next.playing && playback.duration != null &&
      playback.position > playback.duration - 1 && next.position < 1;
    const now = performance.now();
    if (!sameTrack || restarted || looped) {
      ytmReportedTrack = '';
    }
    if (
      syncAccountHistory &&
      !guestMode &&
      isTauri() &&
      song &&
      next.playing &&
      next.position >= 15 &&
      ytmReportedTrack !== song.id &&
      /^[A-Za-z0-9_-]{11}$/.test(song.id)
    ) {
      ytmReportedTrack = song.id;
      void invoke<boolean>('report_ytm_playback', { videoId: song.id }).catch(() => {});
    }
    if (historyEnabled && !guestMode) {
      if (song && next.playing && (lastPlayed !== song.id || restarted || looped)) {
        record(song);
        listeningStats.start(song);
      }
      const advance = next.position - playback.position;
      const elapsed = (now - lastPlaybackCheck) / 1000;
      if (sameTrack && !restarted && !looped && playback.playing && next.playing &&
          next.speed === playback.speed && advance > 0 && advance <= (elapsed + .3) * next.speed) {
        listeningStats.listen(Math.min(elapsed, advance / next.speed));
      }
    }
    lastPlaybackCheck = now;
    if (next.playing) { lastPlayed = song?.id ?? null; autoAttempted = ''; lastOfflineAutoSkipKey = ''; }
    if (!sameTrack) {
      onlineLyrics = [];
      onlineLyricsOwner = '';
      legacyLyrics = [];
      legacyLyricsOwner = '';
      manualLyric = null;
      manualLyricOwner = '';
      lyricIndex = -1;
    }
    if (!sameTrack || restarted || next.lyrics.length !== localLyrics.length) localLyrics = next.lyrics;
    if (next.position !== playback.position || next.playing !== playback.playing || next.speed !== playback.speed || !sameTrack || restarted) {
      const old = lyricClock;
      const expected = old.position + Math.min(2.5, Math.max(0, (now - old.at) / 1000)) * old.rate;
      const drift = next.position - expected;
      const steady = sameTrack && !restarted && next.speed === playback.speed && old.advancing && next.playing &&
        next.position >= playback.position && Math.abs(drift) < .35;
      lyricClock = {
        position: steady ? expected : next.position,
        at: now,
        advancing: next.playing,
        rate: steady ? Math.max(next.speed * .75, Math.min(next.speed * 1.25, next.speed + drift / .35)) : next.speed
      };
    }
    playback = next;
    if(song&&next.playing&&!isOffline)void saveFrequentlyPlayed();
    if (isOffline && !next.playing && (next.ended || next.error) && next.index !== null && next.queue.length > 0) {
      const skipKey = `${next.index}:${next.currentSong?.id ?? ''}:${next.ended ? 'end' : 'err'}`;
      if (skipKey !== lastOfflineAutoSkipKey) {
        lastOfflineAutoSkipKey = skipKey;
        const targetIdx = findNextOfflineQueueIndex(next.index, 1);
        if (targetIdx !== null && targetIdx !== next.index) {
          void control({ type: 'play', value: targetIdx });
        } else if (next.error) {
          dismissedPlaybackError = next.error;
          showToast('当前队列中没有已离线的歌曲');
        }
      }
    }
  }
  let selected = $state<Song | null>(null);
  let pending = $state('');
  const shownSong = $derived(selected ?? playback.currentSong);
  const transportSong = $derived(pending ? selected : playback.currentSong);
  let themeId = $state(initialTheme());
  let theaterTime = $state('');
  let systemLight = $state(matchMedia('(prefers-color-scheme: light)').matches);
  let coverAccent = $state('');
  let wallpaper = $state('');
  let localFonts = $state<{id:string;name:string}[]>([]);
  const accentCache = new Map<string,string>();
  const basePalette = $derived(currentPalette(themeId,appearance,systemLight,'',''));
  const baseLight = $derived(basePalette.light);
  const coverAccentEnabled = $derived(appearance.artworkAccent);
  const wallpaperEnabled = $derived(appearance.wallpaper);
  const palette = $derived(currentPalette(themeId,appearance,systemLight,coverAccent,wallpaper));
  const activeCoverItem = $derived(shownSong);
  const accentSource = $derived(artworkSources(activeCoverItem)[0] || (activeCoverItem?.cover ? activeCoverItem.cover : ''));
  $effect(()=>{applyPalette(palette,appearance.radius); applyMobileThemeAttributes(appearance);});
  $effect(()=>{
    const url=accentSource;
    const light=baseLight;
    if (!coverAccentEnabled || !url) { coverAccent=''; return; }
    const key=`${light}:${url}`;
    if (accentCache.has(key)) {coverAccent=accentCache.get(key)??'';return;}
    let active=true;
    void extractArtworkColor(url, light).then(value=>{
      if (accentCache.size>=24) accentCache.delete(accentCache.keys().next().value!);
      accentCache.set(key,value??'');
      if(active)coverAccent=value??'';
    }).catch(()=>{});
    return ()=>{active=false;};
  });
  let kbRgbEnabled = $state(typeof localStorage !== 'undefined' && (localStorage.getItem('ytm-kb-rgb') === '1' || localStorage.getItem('ytm-kg98-rgb') === '1'));
  let kbRhythmEnabled = $state(typeof localStorage !== 'undefined' && localStorage.getItem('ytm-kb-rhythm') === '1');
  let kbRhythmStyle = $state(typeof localStorage !== 'undefined' ? (localStorage.getItem('ytm-kb-rhythm-style') || 'cover_pulse') : 'cover_pulse');
  let kbSyncNonce = $state(0);
  let lastKbSyncKey = '';
  let lastKbRgb = $state<[number, number, number]>([64, 180, 255]);
  $effect(() => {
    if (typeof window === 'undefined') return;
    const onToggle = (e: Event) => { kbRgbEnabled = Boolean((e as CustomEvent).detail); lastKbSyncKey = ''; };
    const onSyncNow = () => { lastKbSyncKey = ''; kbSyncNonce += 1; };
    const onRhythm = () => {
      kbRhythmEnabled = localStorage.getItem('ytm-kb-rhythm') === '1';
      kbRhythmStyle = localStorage.getItem('ytm-kb-rhythm-style') || 'cover_pulse';
      kbSyncNonce += 1;
    };
    window.addEventListener('ytm-kb-rgb-toggle', onToggle);
    window.addEventListener('ytm-kb-rgb-sync-now', onSyncNow);
    window.addEventListener('ytm-kb-rhythm-change', onRhythm);
    return () => {
      window.removeEventListener('ytm-kb-rgb-toggle', onToggle);
      window.removeEventListener('ytm-kb-rgb-sync-now', onSyncNow);
      window.removeEventListener('ytm-kb-rhythm-change', onRhythm);
    };
  });
  $effect(() => {
    const manual = kbSyncNonce;
    const url = accentSource;
    const songId = activeCoverItem?.id ?? '';
    const rhythmOn = kbRhythmEnabled;
    const style = kbRhythmStyle;
    if (!isTauri()) return;
    const provider = localStorage.getItem('ytm-kb-provider') || 'auto';
    const openrgbAddr = localStorage.getItem('ytm-kb-openrgb-addr') || '127.0.0.1:6742';
    if (!rhythmOn) {
      void invoke('keyboard_rgb_rhythm_config', { enabled: false, r: lastKbRgb[0], g: lastKbRgb[1], b: lastKbRgb[2], style, provider, openrgbAddr }).catch(() => {});
    }
    if (!url) return;
    if (!kbRgbEnabled && !rhythmOn && manual === 0) return;
    const syncKey = `${songId}|${url}|${manual}|${rhythmOn}|${style}`;
    if (syncKey === lastKbSyncKey) return;
    lastKbSyncKey = syncKey;
    let active = true;
    const parseHex = (hex: string): [number, number, number] | null => {
      const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
      if (!m) return null;
      const n = parseInt(m[1], 16);
      return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
    };
    const applyHex = (hex: string | null | undefined) => {
      if (!active || !hex) return;
      const rgb = parseHex(hex);
      if (!rgb) return;
      lastKbRgb = rgb;
      if (kbRgbEnabled || manual > 0) {
        void invoke('keyboard_rgb_set_color', { r: rgb[0], g: rgb[1], b: rgb[2], provider, openrgbAddr }).catch(() => {});
      }
      if (rhythmOn) {
        void invoke('keyboard_rgb_rhythm_config', { enabled: true, r: rgb[0], g: rgb[1], b: rgb[2], style, provider, openrgbAddr }).catch(() => {});
      }
    };
    const cacheKey = `false:${url}`;
    if (coverAccent && parseHex(coverAccent)) {
      applyHex(coverAccent);
    } else if (accentCache.has(cacheKey)) {
      applyHex(accentCache.get(cacheKey));
    } else {
      void extractArtworkColor(url, false).then(val => {
        if (val) accentCache.set(cacheKey, val);
        applyHex(val);
      }).catch(() => {});
    }
    return () => { active = false; };
  });
  let windowBackground = $state(false);
  $effect(()=>{
    if (!wallpaperEnabled || !isTauri() || windowBackground) { if (!wallpaperEnabled) wallpaper=''; return; }
    let active=true;
    const refresh=()=>void invoke<string|null>('wallpaper_palette').then(value=>{if(active)wallpaper=value??'';}).catch(()=>{});
    refresh();
    const interval=setInterval(refresh,4000);
    return ()=>{active=false;clearInterval(interval);};
  });
  async function importFonts(files:FileList) {
    const chosen=Array.from(files);
    settingsMessage='';
    for (const file of chosen) {
      try { localFonts=[...localFonts,await addFont(file)]; }
      catch (reason) { settingsMessage=`${file.name} · ${String(reason)}`; }
    }
  }
  async function deleteFont(id:string) {
    try {
      await removeFont(id);
      localFonts=localFonts.filter(font=>font.id!==id);
      changeAppearance({...appearance,bodyFont:appearance.bodyFont===id?'system':appearance.bodyFont,
        headingFont:appearance.headingFont===id?'system':appearance.headingFont});
    } catch (reason) { settingsMessage=String(reason); }
  }
  function changeAppearance(value:Appearance) {
    try { storeAppearance(value); appearance = value; }
    catch { settingsMessage = '无法保存外观设置。'; }
  }
  const look = $derived(themes.find(theme => theme.id === themeId)?.look);
  const artBackground = $derived(!!playback.currentSong?.cover && (
    appearance.coverBackground === 'theme' ? (view==='now' && appearance.classicPlayer) || look === 'artwork' || look === 'motion' || look === 'glass' :
    appearance.coverBackground === 'on' && view === 'now'));
  $effect(() => {
    if (!theater || !appearance.theaterClock || windowBackground) return;
    const option=appearance.clockFormat;
    const format = new Intl.DateTimeFormat(locale,{hour:'2-digit',minute:'2-digit',hour12:option==='system'?undefined:option==='12'});
    const update = () => theaterTime = format.format(new Date());
    update();
    const timer = setInterval(update,1000);
    return () => clearInterval(timer);
  });
  let searchRevision = 0;
  let suggestions=$state<string[]>([]), suggestionItems=$state<Song[]>([]), searchFocused=$state(false);
  let searchHistory=$state<string[]>((() => {
    try { const raw = JSON.parse(localStorage.getItem('next-search-history') ?? '[]'); return Array.isArray(raw) ? raw.filter((s): s is string => typeof s === 'string' && !!s.trim()).slice(0, 20) : []; } catch { return []; }
  })());
  function saveSearchHistory(next: string[]) {
    searchHistory = next.slice(0, 20);
    try { localStorage.setItem('next-search-history', JSON.stringify(searchHistory)); } catch {}
  }
  function removeSearchHistory(term: string) {
    saveSearchHistory(searchHistory.filter(x => x !== term));
  }
  function clearSearchHistory() {
    saveSearchHistory([]);
  }
  const matchedSearchHistory = $derived(
    query.trim()
      ? searchHistory.filter(h => h.toLowerCase().includes(query.trim().toLowerCase())).slice(0, 3)
      : searchHistory.slice(0, 8)
  );
  type SearchTab = 'all' | 'song' | 'video' | 'album' | 'artist' | 'playlist' | 'podcast';
  type SearchScope = 'online' | 'offline' | 'library';
  type UnifiedSearchRes = {
    topResult?: Song | null;
    songs: Song[];
    videos: Song[];
    albums: Song[];
    artists: Song[];
    playlists: Song[];
    podcasts: Song[];
    didYouMean?: string | null;
    continuation?: string | null;
    items: Song[];
  };
  let searchScope = $state<SearchScope>('online');
  let searchTab = $state<SearchTab>('all');
  let searchTopResult = $state<Song | null>(null);
  let searchDidYouMean = $state('');
  let searchLoadingMore = $state(false);
  let searchLoadedTabs = $state<Record<string, boolean>>({});
  let searchContinuations = $state<Record<string, string | null>>({});
  let searchCategories = $state<{ song: Song[]; video: Song[]; album: Song[]; artist: Song[]; playlist: Song[]; podcast: Song[] }>({
    song: [], video: [], album: [], artist: [], playlist: [], podcast: [],
  });
  const localOfflineMatches = $derived.by(() => {
    const q = submitted.trim().toLowerCase();
    if (!q) return [];
    const seen = new Set<string>();
    return downloads.filter(s => {
      if (seen.has(s.id)) return false;
      const hit = s.title.toLowerCase().includes(q) || (s.detail ?? '').toLowerCase().includes(q);
      if (hit) seen.add(s.id);
      return hit;
    });
  });
  const localLibraryMatches = $derived.by(() => {
    const q = submitted.trim().toLowerCase();
    if (!q) return [];
    const seen = new Set<string>();
    const combined: Song[] = [...favorites, ...history.map(h => h.song)];
    return combined.filter(s => {
      if (!s?.id || seen.has(s.id)) return false;
      const hit = s.title.toLowerCase().includes(q) || (s.detail ?? '').toLowerCase().includes(q);
      if (hit) seen.add(s.id);
      return hit;
    });
  });
  let highlightedSuggestion = $state(-1);
  let smart=$state(false), downloads=$state<Song[]>([]);
  let smartMaxTracks = $state<number>(
    typeof localStorage !== 'undefined' ? (Number(localStorage.getItem('smart-downloads-max')) || 100) : 100
  );
  let smartIncludeFavorites = $state<boolean>(
    typeof localStorage !== 'undefined' ? localStorage.getItem('smart-downloads-favorites') !== '0' : true
  );
  let smartRunning = $state(false);
  const downloadedIds = $derived(new Set(downloads.map(s => s.id)));
  let downloadBusy=false;
  let downloading = $state(false);
  let downloadMessage = $state('');
  let cancelBatch = $state(false);
  let queueEditing = $state(false);
  let autoplay = $state(false);
  let discordEnabled = $state(false);
  let discordShowPaused = $state(true);
  let discordOptions = $state<DiscordOptions>({...discordDefaults});
  let discordBusy = $state(false);
  type PhoneStatus = {type?: string; message?: string; code?: string; name?: string; request?: number};
  let phoneStatus = $state<PhoneStatus|null>(null);
  let autoStartPhone = $state(typeof localStorage !== 'undefined' && localStorage.getItem('auto-start-phone-connect') === '1');
  let phoneAutoStarted = false;
  async function startPhoneService() {
    if (!isTauri()) return;
    try { phoneStatus = await invoke<PhoneStatus>('phone_start'); }
    catch (reason) { phoneStatus = {message: String(reason)}; }
  }
  async function setAutoStartPhone(enabled: boolean) {
    autoStartPhone = enabled;
    try { localStorage.setItem('auto-start-phone-connect', enabled ? '1' : '0'); } catch {}
    if (enabled) {
      await startPhoneService();
      showToast('已开启自动手机连接，下次启动也会自动就绪');
    } else {
      showToast('已关闭启动时自动开启手机连接');
    }
  }
  $effect(() => {
    if (phoneAutoStarted || !autoStartPhone || !isTauri()) return;
    phoneAutoStarted = true;
    void startPhoneService();
  });
  async function pairPhone() {
    try { phoneStatus = await invoke<PhoneStatus>('phone_open'); }
    catch (reason) { phoneStatus = {message: String(reason)}; }
  }
  async function decidePhone(request: number, accept: boolean) {
    try { await invoke('phone_decide', {request, accept}); }
    catch (reason) { phoneStatus = {message: String(reason)}; }
  }
  $effect(() => {
    if (windowBackground || (!settingsOpen && topMenu !== 'remote')) return;
    if (!isTauri()) return;
    let active = true;
    const read = () => { void invoke<PhoneStatus|null>('phone_status').then(value => {
      if (active && value) phoneStatus = value;
    }).catch(() => {}); };
    read();
    const timer = setInterval(read, 700);
    return () => { active = false; clearInterval(timer); };
  });

  // Remote controller (PC controls Android phone or another PC)
  let remoteStatus = $state<RemoteStatus | null>(null);
  let discoveredDevices = $state<DiscoveredDevice[]>([]);
  let discoveringDevices = $state(false);
  async function discoverRemote() {
    if (!isTauri() || discoveringDevices) return;
    discoveringDevices = true;
    try {
      discoveredDevices = await invoke<DiscoveredDevice[]>('remote_discover');
    } catch (reason) {
      showToast(String(reason));
    } finally {
      discoveringDevices = false;
    }
  }
  async function connectRemote(dev: DiscoveredDevice) {
    if (!isTauri()) return;
    try {
      await invoke('remote_connect', { host: dev });
      remoteStatus = await invoke<RemoteStatus>('remote_status');
      showToast(`已连接到 ${dev.name}`);
    } catch (reason) {
      remoteStatus = await invoke<RemoteStatus>('remote_status').catch(() => null);
      showToast(String(reason));
    }
  }
  async function disconnectRemote() {
    if (!isTauri()) return;
    try {
      await invoke('remote_disconnect');
      remoteStatus = await invoke<RemoteStatus>('remote_status');
    } catch (reason) {
      showToast(String(reason));
    }
  }
  async function commandRemote(action: string, id?: string, value?: number) {
    if (!isTauri()) return;
    try {
      await invoke('remote_command', { action, id, value });
      remoteStatus = await invoke<RemoteStatus>('remote_status');
    } catch (reason) {
      showToast(String(reason));
    }
  }
  async function transferToRemote() {
    if (!isTauri()) return;
    try {
      await invoke('remote_transfer_to_remote');
      remoteStatus = await invoke<RemoteStatus>('remote_status');
      await run(() => invoke<Snapshot>('playback_state'));
      showToast('已流转到远程设备播放');
    } catch (reason) {
      showToast(String(reason));
    }
  }
  async function transferToPc() {
    if (!isTauri()) return;
    try {
      const next = await invoke<Snapshot>('remote_transfer_to_pc');
      updatePlayback(next, true);
      remoteStatus = await invoke<RemoteStatus>('remote_status');
      showToast('已接力回此电脑续播');
    } catch (reason) {
      showToast(String(reason));
    }
  }
  $effect(() => {
    if (!isTauri() || windowBackground) return;
    const activeWatch = settingsOpen || topMenu === 'remote' || !!remoteStatus?.connectedHost || !!remoteStatus?.busy || !!remoteStatus?.code;
    if (!activeWatch) return;
    let active = true;
    const read = () => {
      void invoke<RemoteStatus>('remote_status').then(val => {
        if (active) remoteStatus = val;
      }).catch(() => {});
    };
    read();
    const timer = setInterval(read, remoteStatus?.connectedHost ? 1200 : 700);
    return () => { active = false; clearInterval(timer); };
  });

  // Listen Together (共同收听)
  let listenTogetherOpen = $state(false);
  let ltState = $state<LtState>({
    connectionState: 'disconnected',
    role: 'none',
    roomCode: '',
    inviteCode: '',
    serverUrl: 'wss://metroserverx.meowery.eu/ws',
    userId: '',
    hostId: '',
    users: [],
    pendingJoins: [],
    pendingSuggestions: [],
    queue: [],
    currentTrack: null,
    isPlaying: false,
    positionMs: 0,
    volume: 1,
    autoApprove: true,
    syncVolume: false,
    waitingApproval: false,
    error: '',
    statusMessage: '',
  });
  async function ltRefresh() {
    if (!isTauri()) return;
    try { ltState = await invoke<LtState>('lt_status'); } catch {}
  }
  async function ltCreateRoom(username: string, serverUrl?: string) {
    if (!isTauri()) return;
    try {
      ltState = await invoke<LtState>('lt_create_room', { username, serverUrl: serverUrl ?? null });
    } catch (e) {
      ltState = { ...ltState, connectionState: 'error', error: String(e) };
    }
  }
  async function ltJoinRoom(inviteCode: string, username: string) {
    if (!isTauri()) return;
    try {
      ltState = await invoke<LtState>('lt_join_room', { inviteCode, username });
    } catch (e) {
      ltState = { ...ltState, connectionState: 'error', error: String(e) };
    }
  }
  async function ltRun(task: () => Promise<void>) {
    try {
      await task();
    } catch (reason) {
      const msg = String(reason);
      ltState = { ...ltState, error: msg };
      showToast(msg);
    }
  }
  async function ltLeaveRoom() {
    if (!isTauri()) return;
    await ltRun(async () => { ltState = await invoke<LtState>('lt_leave_room'); });
  }
  async function ltApproveJoin(userId: string) {
    await ltRun(async () => { await invoke('lt_approve_join', { userId }); await ltRefresh(); });
  }
  async function ltRejectJoin(userId: string) {
    await ltRun(async () => { await invoke('lt_reject_join', { userId, reason: null }); await ltRefresh(); });
  }
  async function ltKickUser(userId: string) {
    await ltRun(async () => { await invoke('lt_kick_user', { userId }); await ltRefresh(); });
  }
  async function ltTransferHost(newHostId: string) {
    await ltRun(async () => { await invoke('lt_transfer_host', { newHostId }); await ltRefresh(); });
  }
  async function ltSuggestCurrent() {
    try {
      await invoke('lt_suggest_current');
      showToast('已向主持人推荐当前歌曲');
      await ltRefresh();
    } catch (reason) {
      showToast(String(reason));
    }
  }
  async function ltApproveSuggestion(suggestionId: string, track: LtTrack) {
    await ltRun(async () => { await invoke('lt_approve_suggestion', { suggestionId, track }); await ltRefresh(); });
  }
  async function ltRejectSuggestion(suggestionId: string) {
    await ltRun(async () => { await invoke('lt_reject_suggestion', { suggestionId }); await ltRefresh(); });
  }
  async function ltRequestSync() {
    await ltRun(async () => { await invoke('lt_request_sync'); await ltRefresh(); });
  }
  async function ltSetOptions(opts: { autoApprove?: boolean; syncVolume?: boolean }) {
    await ltRun(async () => {
      await invoke('lt_set_options', { autoApprove: opts.autoApprove ?? null, syncVolume: opts.syncVolume ?? null });
      await ltRefresh();
    });
  }
  $effect(() => {
    if (!isTauri()) return;
    const inRoom = ltState.role !== 'none' || ltState.waitingApproval || ltState.connectionState === 'connecting';
    if (!listenTogetherOpen && !inRoom) return;
    if (windowBackground && !inRoom) return;
    let active = true;
    const poll = () => {
      void invoke<LtState>('lt_status').then(val => {
        if (active) ltState = val;
      }).catch(() => {});
    };
    poll();
    const timer = setInterval(poll, windowBackground ? 3000 : 750);
    return () => { active = false; clearInterval(timer); };
  });
  let radioTracks = $state<Song[]>([]);
  let radioSeed = $state('');
  let radioLoading = $state(false);
  let radioError = $state('');
  let radioTicket = 0;
  let autoAttempted = '';
  let manuallyOpenedRadio = $state(false);
  const allowedRadioTracks = $derived(radioTracks.filter(song => recommendationAllowed(song.detail, blocked)));
  const nextRadio = $derived(radioSeed === currentSongId
    ? allowedRadioTracks.find(song => !history.slice(0, 16).some(entry => entry.song.id === song.id)) ?? allowedRadioTracks[0]
    : undefined);
  const previewSong = $derived(playback.nextSong ?? (autoplay ? nextRadio : undefined));
  const previewId = $derived(previewSong?.id);

  $effect(() => {
    if (!isTauri() || !previewId || !currentlyPlaying || isOffline || isWeakNetwork) return;
    const song = untrack(() => previewSong);
    const providers = onlineLyricProviders;
    if (!song) return;
    const timer = setTimeout(() => {
      prefetchLyrics(song, providers, isOffline || isWeakNetwork);
      if (!isOffline && !isWeakNetwork) void invoke('prefetch_online_song', {id: song.id}).catch(() => {});
    }, 50);
    return () => clearTimeout(timer);
  });

  const radioCandidateId = $derived(autoplay ? nextRadio?.id : undefined);
  $effect(() => {
    const seed = currentSongId;
    const candidateId = radioCandidateId;
    if (!isTauri() || !seed) return;
    const candidate = candidateId ? untrack(() => nextRadio) : null;
    void invoke('prepare_radio_song', { seed, song: candidate }).catch(() => {});
  });

  function setAutoplay(enabled: boolean) {
    autoplay = enabled;
    try { localStorage.setItem('radio-autoplay', enabled ? '1' : '0'); } catch {}
  }

  async function setDiscord(enabled: boolean, showPaused = discordShowPaused, options = discordOptions) {
    discordBusy = true;
    try {
      await invoke('set_discord_presence', {enabled, showPaused, options});
      discordEnabled = enabled;
      discordShowPaused = showPaused;
      discordOptions = options;
      localStorage.setItem('discord-presence', enabled ? '1' : '0');
      localStorage.setItem('discord-show-paused', showPaused ? '1' : '0');
      localStorage.setItem('discord-options', JSON.stringify(options));
    } catch (reason) { if (settingsOpen) settingsMessage = String(reason); else error = String(reason); }
    finally { discordBusy = false; }
  }

  async function loadRadio(seed: string) {
    const ticket = ++radioTicket;
    radioLoading = true;
    radioSeed = seed;
    radioTracks = [];
    radioError = '';
    try {
      const rows = await invoke<Song[]>('radio_tracks', {id: seed});
      if (ticket === radioTicket) radioTracks = rows;
    } catch {
      if (ticket === radioTicket) radioError = '暂时无法加载相似歌曲。';
    } finally { if (ticket === radioTicket) radioLoading = false; }
  }

  function openRadio() {
    if (!playback.currentSong) return;
    manuallyOpenedRadio = true;
    panel = 'queue';
    if (view !== 'now' || !appearance.tabbedPlayer) { sideQueue = true; sideLyrics = false; }
    if (radioSeed !== playback.currentSong.id || !radioTracks.length)
      void loadRadio(playback.currentSong.id);
  }

  $effect(() => {
    const seed = currentSongId;
    if (!seed || (!autoplay && !manuallyOpenedRadio)) {
      ++radioTicket;
      radioSeed = '';
      radioTracks = [];
      radioLoading = false;
      return;
    }
    if (seed !== radioSeed) void loadRadio(seed);
  });

  $effect(() => {
    const seed = currentSongId;
    if (!autoplay || busy || pending || !playback.ended || !seed || radioSeed !== seed || !nextRadio || autoAttempted === seed) return;
    autoAttempted = seed;
    void playOnline(nextRadio,false);
  });

  let onlineLyrics = $state<LyricVersion[]>([]);
  let onlineLyricsOwner = $state('');
  let legacyLyrics = $state<LyricVersion[]>([]);
  let legacyLyricsOwner = $state('');
  let manualLyric = $state<LyricVersion | null>(null);
  let manualLyricOwner = $state('');
  let lyricSettings = $state(readLyricSettings());
  const onlineLyricProviders = $derived(enabledOnlineProviders(lyricSettings));
  const legacyLyricEnabled = $derived(!lyricSettings.disabled.includes('legacy'));
  function changeLyricSettings(next:LyricSettings) {
    try { storeLyricSettings(next); lyricSettings = next; }
    catch { settingsMessage = '无法保存歌词设置。'; }
  }
  let lyricsLoading = $state(false);
  let lyricsManagerOpen = $state(false);
  let lyricSourceSwitcherOpen = $state(false);
  let timingEditorOpen = $state(false);
  let aiKaraokeActive = $state(false);
  let aiKaraokeBusy = $state(false);
  $effect(() => {
    void currentSongId;
    aiKaraokeActive = false;
  });

  let aiVocalMix = $state(0);
  let lyricPosterOpen = $state(false);
  let immersiveOpen = $state(false);
  let immersiveStartKaraoke = $state(false);
  let playlistToolsOpen = $state(false);
  let sponsorBlockEnabled = $state((() => {
    try { return localStorage.getItem('next-sponsorblock') !== '0'; } catch { return true; }
  })());
  let sponsorSegments = $state<{ category: string; start: number; end: number; uuid: string }[]>([]);
  let sponsorSkipped = new Set<string>();
  let sponsorSongLoaded = '';

  $effect(() => {
    const onChange = () => {
      try { sponsorBlockEnabled = localStorage.getItem('next-sponsorblock') !== '0'; } catch {}
    };
    window.addEventListener('ytm-sponsorblock-changed', onChange);
    return () => window.removeEventListener('ytm-sponsorblock-changed', onChange);
  });

  $effect(() => {
    const id = currentSongId;
    if (!id || !sponsorBlockEnabled || !isTauri()) {
      sponsorSegments = [];
      sponsorSongLoaded = '';
      return;
    }
    if (sponsorSongLoaded === id) return;
    sponsorSongLoaded = id;
    sponsorSkipped.clear();
    void invoke<{ category: string; start: number; end: number; uuid: string }[]>('sponsorblock_segments', { videoId: id })
      .then(rows => {
        if (sponsorSongLoaded === id && Array.isArray(rows)) sponsorSegments = rows;
      })
      .catch(() => {});
  });

  $effect(() => {
    if (!sponsorBlockEnabled || !playback.playing || !sponsorSegments.length) return;
    const pos = playback.position;
    for (const seg of sponsorSegments) {
      if (sponsorSkipped.has(seg.uuid)) continue;
      if (pos >= seg.start && pos < seg.end - 0.5) {
        sponsorSkipped.add(seg.uuid);
        void control({ type: 'seek', value: seg.end });
        showToast(t('SponsorBlock 已跳过非音乐片段'));
        break;
      }
    }
  });

  async function toggleAiKaraoke() {
    if (!currentSongId || aiKaraokeBusy || !isTauri()) return;
    const nextEnable = !aiKaraokeActive;
    aiKaraokeBusy = true;
    if (nextEnable) showToast('正在准备 ONNX AI 人声分离伴奏…');
    try {
      const res = await invoke<{ statusText: string; vocalMix?: number }>('karaoke_prepare_and_play', {
        songId: currentSongId,
        enable: nextEnable,
        position: playback.position,
        vocalMix: aiVocalMix,
      });
      aiKaraokeActive = nextEnable;
      if (typeof res?.vocalMix === 'number') aiVocalMix = res.vocalMix;
      if (res?.statusText) showToast(res.statusText);
    } catch (e) {
      showToast(String(e));
    } finally {
      aiKaraokeBusy = false;
    }
  }

  async function updateAiVocalMix(ratio: number) {
    aiVocalMix = Math.max(0, Math.min(1, ratio));
    if (!currentSongId || !aiKaraokeActive || !isTauri()) return;
    try {
      const res = await invoke<{ statusText: string }>('karaoke_set_vocal_mix', {
        songId: currentSongId,
        vocalMix: aiVocalMix,
        position: playback.position,
      });
      if (res?.statusText) showToast(res.statusText);
    } catch (e) {
      showToast(String(e));
    }
  }

  function readLocalPlaylistsForTools(): { id: string; name: string; tracks: Song[] }[] {
    try {
      const raw = JSON.parse(localStorage.getItem('desktop-local-playlists') ?? '[]');
      return Array.isArray(raw) ? raw : [];
    } catch {
      return [];
    }
  }

  function saveImportedLocalPlaylist(name: string, tracks: Song[]) {
    const existing = readLocalPlaylistsForTools();
    const next = [{ id: `imp-${Date.now()}`, name, tracks }, ...existing];
    try { localStorage.setItem('desktop-local-playlists', JSON.stringify(next)); } catch {}
  }

  function updateLocalPlaylistById(id: string, tracks: Song[]) {
    const existing = readLocalPlaylistsForTools();
    const next = existing.map(pl => (pl.id === id ? { ...pl, tracks } : pl));
    try { localStorage.setItem('desktop-local-playlists', JSON.stringify(next)); } catch {}
  }

  type SyncedPlayback = {
    songId: string;
    title: string;
    artist: string;
    artwork: string;
    positionMs: number;
    durationMs: number;
    updatedAt: number;
    deviceName: string;
    queue?: Array<{ id: string; title: string; artist: string; artwork: string }>;
  };
  let remoteContinuity = $state<SyncedPlayback | null>(null);
  let dismissedContinuityKey = $state('');
  let lastLocalPlaybackEpoch = $state(0);
  let lastPushedSyncKey = '';

  function buildLocalLastPlayback(): SyncedPlayback | null {
    const song = playback.currentSong;
    if (!song || !/^[\w-]{11}$/.test(song.id)) return null;
    const queue = (playback.queueSongs ?? [])
      .filter((s): s is Song => Boolean(s && /^[\w-]{11}$/.test(s.id)))
      .slice(0, 100)
      .map(s => ({ id: s.id, title: s.title, artist: s.detail || '', artwork: s.cover || '' }));
    return {
      songId: song.id,
      title: song.title,
      artist: song.detail || '',
      artwork: song.cover || '',
      positionMs: Math.max(0, Math.round((playback.position || 0) * 1000)),
      durationMs: Math.max(0, Math.round((playback.duration || 0) * 1000)),
      updatedAt: Math.floor(Date.now() / 1000),
      deviceName: 'pc',
      queue,
    };
  }

  async function resumeRemoteContinuity() {
    const lp = remoteContinuity;
    if (!lp) return;
    dismissedContinuityKey = `${lp.songId}:${lp.updatedAt}`;
    remoteContinuity = null;
    const tracks: Song[] = (lp.queue?.length ? lp.queue : [{ id: lp.songId, title: lp.title, artist: lp.artist, artwork: lp.artwork }])
      .filter(x => /^[\w-]{11}$/.test(x.id))
      .map(x => ({
        id: x.id,
        title: x.title || x.id,
        detail: x.artist || '',
        cover: x.artwork || `https://i.ytimg.com/vi/${x.id}/hqdefault.jpg`,
      }));
    const idx = Math.max(0, tracks.findIndex(x => x.id === lp.songId));
    if (!tracks.length) return;
    await queueSongs(tracks, 'play', idx);
    if (lp.positionMs > 1500) {
      setTimeout(() => { void control({ type: 'seek', value: lp.positionMs / 1000 }); }, 900);
    }
    showToast(`已从${lp.deviceName === 'android' ? '手机' : lp.deviceName}接力续播：${lp.title}`);
  }

  $effect(() => {
    void blockedArtists;
    const songId = playback.currentSong?.id ?? '';
    const isPlaying = playback.playing;
    if (!isTauri()) return;
    const pushKey = `${songId}:${isPlaying ? 1 : 0}:${Math.floor((playback.position || 0) / 15)}`;
    const shouldPushPlayback = Boolean(songId) && pushKey !== lastPushedSyncKey;
    if (shouldPushPlayback) {
      lastPushedSyncKey = pushKey;
      lastLocalPlaybackEpoch = Math.floor(Date.now() / 1000);
    }
    try {
      const shortcuts = JSON.parse(localStorage.getItem('next-home-shortcuts') ?? localStorage.getItem('home-shortcuts-v1') ?? '[]');
      const pinnedIds = Array.isArray(shortcuts) ? shortcuts.map((x: { id?: string }) => x?.id).filter(Boolean) : [];
      const offsets: Record<string, number> = {};
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k && k.startsWith('lyric-pref:')) {
          const parsed = JSON.parse(localStorage.getItem(k) ?? 'null');
          if (parsed && typeof parsed.offset === 'number' && parsed.offset !== 0) {
            offsets[k.replace('lyric-pref:', '')] = parsed.offset;
          }
        }
      }
      void invoke('lan_sync_merge', {
        patch: {
          updatedAt: Math.floor(Date.now() / 1000),
          pinnedIds,
          blockedArtists,
          lyricOffsets: offsets,
          customEqPresets: {},
          recapPlayCounts: {},
          ...(shouldPushPlayback ? { lastPlayback: buildLocalLastPlayback() } : {}),
        },
      }).catch(() => {});
    } catch {}
  });

  let cloudContinuityChecked = false;
  $effect(() => {
    if (windowBackground || !isTauri()) return;
    let active = true;
    const checkVault = async () => {
      try {
        const vault = await invoke<{ lastPlayback?: SyncedPlayback | null }>('lan_sync_get');
        if (!active) return;
        const lp = vault?.lastPlayback;
        if (lp && lp.songId && lp.deviceName !== 'pc') {
          const key = `${lp.songId}:${lp.updatedAt}`;
          if (key !== dismissedContinuityKey && lp.updatedAt > lastLocalPlaybackEpoch && !(playback.playing && playback.currentSong?.id === lp.songId)) {
            remoteContinuity = lp;
            return;
          }
        }
        // Cloud fallback once per session when idle and no LAN phone continuity
        if (!cloudContinuityChecked && !remoteContinuity && !playback.playing) {
          cloudContinuityChecked = true;
          try {
            const cloudItems = await invoke<Song[]>('account_history');
            const latest = cloudItems?.[0];
            if (active && latest && /^[\w-]{11}$/.test(latest.id) && latest.id !== playback.currentSong?.id) {
              const cloudKey = `${latest.id}:cloud`;
              if (cloudKey !== dismissedContinuityKey) {
                remoteContinuity = {
                  songId: latest.id,
                  title: latest.title,
                  artist: latest.detail || '',
                  artwork: latest.cover || '',
                  positionMs: 0,
                  durationMs: 0,
                  updatedAt: 0,
                  deviceName: 'cloud',
                  queue: cloudItems.slice(0, 30).map(s => ({ id: s.id, title: s.title, artist: s.detail || '', artwork: s.cover || '' })),
                };
              }
            }
          } catch {}
        }
      } catch {}
    };
    void checkVault();
    const timer = setInterval(() => void checkVault(), 8000);
    return () => { active = false; clearInterval(timer); };
  });

  // Global Ctrl+K Quick Search Spotlight
  let quickSearchOpen = $state(false);
  let quickSearchQuery = $state('');
  let quickSearchLoading = $state(false);
  let quickSearchResults = $state<Song[]>([]);
  let quickSearchInput = $state<HTMLInputElement | null>(null);
  let quickSearchTimer: ReturnType<typeof setTimeout> | undefined;
  let quickSearchSeq = 0;
  function onQuickSearchInput(val: string) {
    quickSearchQuery = val;
    clearTimeout(quickSearchTimer);
    const q = val.trim();
    if (!q) { quickSearchResults = []; quickSearchLoading = false; return; }
    quickSearchLoading = true;
    const seq = ++quickSearchSeq;
    quickSearchTimer = setTimeout(async () => {
      try {
        const res = await invoke<{ songs?: Song[]; items?: Song[] }>('search_unified', { query: q, kind: 'song', hl: 'zh-CN' });
        if (seq !== quickSearchSeq) return;
        const rows = (res.songs?.length ? res.songs : res.items) ?? [];
        quickSearchResults = rows.slice(0, 12);
      } catch {
        if (seq === quickSearchSeq) quickSearchResults = [];
      } finally {
        if (seq === quickSearchSeq) quickSearchLoading = false;
      }
    }, 240);
  }

  // Sleep Timer (minutes or End of Track) with 3s smooth volume fade-out
  let sleepMenuOpen = $state(false);
  let sleepEndsAt = $state<number | null>(null);
  let sleepEndOfTrack = $state(false);
  let sleepTrackGuardId = '';
  let sleepRemainingSec = $state(0);
  let sleepFading = false;

  async function triggerSleepFadePause() {
    if (sleepFading) return;
    sleepFading = true;
    sleepEndsAt = null;
    sleepEndOfTrack = false;
    sleepRemainingSec = 0;
    const origVol = playback.volume > 0.02 ? playback.volume : 0.8;
    try {
      if (playback.playing) {
        const steps = 6;
        for (let i = 1; i <= steps; i++) {
          const nextVol = Math.max(0.01, origVol * (1 - i / steps));
          void setVolumeRealtime(nextVol, false);
          await new Promise(r => setTimeout(r, 450));
        }
        await control({ type: 'pause' });
        await new Promise(r => setTimeout(r, 150));
        void setVolumeRealtime(origVol, true);
        showToast(t('睡眠定时已到，已平滑暂停播放'));
      }
    } finally {
      sleepFading = false;
    }
  }

  function startSleepTimer(minutes: number | 'track' | null) {
    sleepMenuOpen = false;
    if (minutes === null) {
      sleepEndsAt = null;
      sleepEndOfTrack = false;
      sleepRemainingSec = 0;
      showToast(t('已关闭睡眠定时'));
      return;
    }
    if (minutes === 'track') {
      sleepEndsAt = null;
      sleepEndOfTrack = true;
      sleepTrackGuardId = playback.currentSong?.id ?? current;
      sleepRemainingSec = 0;
      showToast(t('将在播完当前歌曲后平滑停止'));
      return;
    }
    sleepEndOfTrack = false;
    sleepEndsAt = Date.now() + minutes * 60_000;
    sleepRemainingSec = minutes * 60;
    showToast(`${t('睡眠定时已开启')} · ${minutes} min`);
  }

  $effect(() => {
    if (!sleepEndsAt) return;
    const id = setInterval(() => {
      if (!sleepEndsAt) return;
      const left = Math.max(0, Math.ceil((sleepEndsAt - Date.now()) / 1000));
      sleepRemainingSec = left;
      if (left <= 0) {
        void triggerSleepFadePause();
      }
    }, 1000);
    return () => clearInterval(id);
  });

  $effect(() => {
    if (!sleepEndOfTrack) return;
    const curId = playback.currentSong?.id ?? current;
    if (sleepTrackGuardId && curId && curId !== sleepTrackGuardId) {
      void triggerSleepFadePause();
    }
  });

  // Lyrics manual-scroll 4s hold before resuming follow
  let lyricManualTimer: ReturnType<typeof setTimeout> | undefined;
  function pauseLyricFollowTemporarily() {
    lyricFollow = false;
    clearTimeout(lyricManualTimer);
    lyricManualTimer = setTimeout(() => {
      lyricFollow = true;
    }, 4000);
  }
  function jumpBackToActiveLyric() {
    clearTimeout(lyricManualTimer);
    lyricFollow = true;
    if (lyricIndex >= 0 && activeLine && lyricsContainer) {
      void tick().then(() => {
        if (!activeLine || !lyricsContainer) return;
        const cr = lyricsContainer.getBoundingClientRect();
        const lr = activeLine.getBoundingClientRect();
        lyricsContainer.scrollTo({
          top: Math.max(0, lyricsContainer.scrollTop + (lr.top - cr.top) - cr.height / 2 + lr.height / 2),
          behavior: 'smooth',
        });
      });
    }
  }
  let lyricSelection = $state('auto');
  let lyricOffset = $state(0);
  const lyricTrack = $derived(currentSongId ? 'online:' + currentSongId : current ? 'local:' + current : '');
  let lyricFrame = $state(0);
  const lyricVersions = $derived.by(() => {
    const seen = new Set<string>();
    const activeLegacy = currentSongId && legacyLyricsOwner === currentSongId ? legacyLyrics : [];
    const activeOnline = currentSongId && onlineLyricsOwner === currentSongId ? onlineLyrics : [];
    const activeManual = currentSongId && manualLyric && manualLyricOwner === currentSongId ? manualLyric : null;
    const combined = [...activeLegacy, ...activeOnline].filter(r => {
      if (!r?.id || seen.has(r.id)) return false;
      seen.add(r.id);
      return true;
    });
    const rows = sortLyrics(combined, lyricSettings, duration);
    const merged = activeManual ? [activeManual, ...rows.filter(r => r.id !== activeManual.id)] : rows;
    return localLyrics.length ? [{id:'local', name:'本地 LRC', synced:true, lines:localLyrics}, ...merged.filter(r => r.id !== 'local')] : merged;
  });
  const rawBaseLyricVersion = $derived(lyricVersions.find(version => version.id === lyricSelection) ?? lyricVersions[0]);
  const baseLyricVersion = $derived(
    rawBaseLyricVersion
      ? {
          ...rawBaseLyricVersion,
          lines: cleanLyricLines(rawBaseLyricVersion.lines, playback.currentSong?.title, playback.currentSong ? trackArtist(playback.currentSong.detail) : undefined, rawBaseLyricVersion.synced),
        }
      : undefined
  );

  const enriching = new Set<string>();
  let enrichmentNonce = $state(0);
  let enrichedMap = $state<Record<string, { lines: LyricLine[]; note: string; error: string }>>({});
  const enrichmentKey = $derived.by(() => {
    if (!baseLyricVersion || !baseLyricVersion.lines.length || (!lyricSettings.translation && !lyricSettings.romanization)) {
      return '';
    }
    // Timing corrections and edits in the middle of a lyric must invalidate old progress.
    let digest = 2166136261;
    for (const line of baseLyricVersion.lines) {
      const text = line.time + ':' + line.text;
      for (let i = 0; i < text.length; i++) digest = Math.imul(digest ^ text.charCodeAt(i), 16777619);
    }
    return [currentSongId || current, baseLyricVersion.id, digest, lyricSettings.translation,
      lyricSettings.romanization, enrichmentNonce].join('::');
  });
  const currentEnrichment = $derived(enrichmentKey ? enrichedMap[enrichmentKey] : undefined);
  const lyricVersion = $derived(
    baseLyricVersion
      ? (currentEnrichment?.lines?.length
          ? {
              ...baseLyricVersion,
              lines: currentEnrichment.lines.map(l =>
                l.text === '♪ ♪ ♪' ? { time: l.time, text: l.text } : l
              ),
            }
          : baseLyricVersion)
      : undefined
  );

  // Load manually bound lyric version per song
  $effect(() => {
    const id = currentSongId;
    manualLyric = null;
    manualLyricOwner = '';
    if (!id) return;
    try {
      const saved = JSON.parse(localStorage.getItem('manual-lyric:' + id) ?? 'null');
      if (saved?.id && Array.isArray(saved.lines)) {
        manualLyric = hasDirtyJapanesePinyin(saved.lines)
          ? { ...saved, lines: sanitizeJapaneseRomanization(saved.lines) }
          : saved;
        manualLyricOwner = id;
      }
    } catch {}
  });

  function bindManualLyric(v: LyricVersion) {
    manualLyric = v;
    manualLyricOwner = currentSongId;
    if (currentSongId) {
      try { localStorage.setItem('manual-lyric:' + currentSongId, JSON.stringify(v)); } catch {}
    }
    setLyricPreferences(v.id, lyricOffset);
    enrichmentNonce += 1;
    showToast(`已绑定歌词：${v.name}`);
  }

  function lyricPrecisionLabel(v: LyricVersion, compact = false) {
    if (!v.synced) return t('文本歌词');
    const hasWords = v.lines.some(line => Boolean(line.words?.length));
    if (hasWords) return compact ? t('逐字渐进') : t('逐字 / 音节');
    return t('逐行同步');
  }

  function refreshLyricsFromSource() {
    if (currentSongId) invalidateLyrics(currentSongId);
    autoRecoveredLyricsFor = '';
    enrichmentNonce += 1;
    lyricRefreshNonce += 1;
  }

  async function copyCurrentLyrics() {
    if (!lyricVersion?.lines?.length) return;
    const text = lyricVersion.lines.map(l => l.text).filter(Boolean).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      showToast(t('已复制歌词'));
    } catch {
      showToast(t('复制失败'));
    }
  }

  function clearManualLyric() {
    manualLyric = null;
    manualLyricOwner = '';
    if (currentSongId) {
      try { localStorage.removeItem('manual-lyric:' + currentSongId); } catch {}
    }
    setLyricPreferences('auto', lyricOffset);
    enrichmentNonce += 1;
    showToast('已恢复自动匹配歌词');
  }

  // Enrich lyrics with NetEase / AI API / Unison / Google translation & romanization
  $effect(() => {
    const key = enrichmentKey;
    const base = untrack(() => baseLyricVersion);
    const cachedEnriched = untrack(() => enrichedMap[key]);
    const cachedDirty = Boolean(cachedEnriched?.lines?.length && hasDirtyJapanesePinyin(cachedEnriched.lines));
    if (!key || !base || !base.lines.length || !isTauri() || (cachedEnriched && !cachedDirty)) return;
    // Avoid buying translations for provisional sources during progressive selection.
    const provisional = lyricsLoading && lyricSelection === 'auto' && base.id !== 'local' && !base.id.startsWith('legacy:');
    const song = untrack(() => playback.currentSong ?? selected);
    const title = song?.title ?? (current || '');
    const artist = (song?.detail ?? '').split(/\s*[•·]\s*/)[0]?.trim() || '';
    const wantT = lyricSettings.translation;
    const wantR = lyricSettings.romanization;
    const videoId = currentSongId;
    const timer = setTimeout(() => {
      const curEnriched = enrichedMap[key];
      const curDirty = Boolean(curEnriched?.lines?.length && hasDirtyJapanesePinyin(curEnriched.lines));
      if (key !== enrichmentKey || enriching.has(key) || (curEnriched && !curDirty)) return;
      enriching.add(key);
      void invoke<{ lines: LyricLine[]; sources: string[]; note: string; error: string }>('enrich_lyrics', {
      videoId,
      versionId: base.id,
      title,
      artist,
      lines: base.lines,
      translation: wantT,
      romanization: wantR,
      progressKey: key,
    })
      .then(res => {
        if (key === enrichmentKey && res?.lines) {
          enrichedMap = { ...Object.fromEntries(Object.entries(enrichedMap).slice(-15)), [key]: { lines: sanitizeJapaneseRomanization(res.lines), note: res.note, error: res.error } };
        }
      })
      .catch(() => {})
      .finally(() => enriching.delete(key));
    }, provisional ? 1200 : 0);
    return () => clearTimeout(timer);
  });

  // Real-time Audio Quality detection
  type AudioQualityInfo = {
    itag: string;
    codec: string;
    container: string;
    bitrate: number;
    averageBitrate?: number;
    sampleRate?: number;
    channels?: number;
    quality: string;
    contentLength?: number;
  };
  let audioQuality = $state<AudioQualityInfo | null>(null);
  let qualityDetailsOpen = $state(false);

  $effect(() => {
    const id = currentSongId;
    audioQuality = null;
    if (!id || !isTauri() || !/^[\w-]{11}$/.test(id)) return;
    let active = true;
    void invoke<AudioQualityInfo | null>('track_quality', { id })
      .then(info => {
        if (active) audioQuality = info;
      })
      .catch(() => {});
    return () => { active = false; };
  });

  // Desktop Floating Lyrics Overlay state & live sync
  let overlayEnabled = $state(false);
  let overlayEditing = $state(false);
  let nowWidgetEnabled = $state(false);

  async function toggleDesktopLyrics() {
    if (!isTauri()) return;
    try {
      const currentCfg = await invoke<{ config: Record<string, unknown>; editing: boolean }>('overlay_config');
      const nextPatch = { ...(currentCfg?.config ?? {}), enabled: !overlayEnabled };
      const res = await invoke<{ config: { enabled: boolean }; editing: boolean }>('overlay_config', { patch: nextPatch });
      overlayEnabled = !!res?.config?.enabled;
      overlayEditing = !!res?.editing;
    } catch {}
  }

  async function toggleNowWidget() {
    if (!isTauri()) return;
    try {
      const res = await invoke<{ enabled: boolean }>('now_widget_toggle');
      nowWidgetEnabled = !!res?.enabled;
    } catch (reason) {
      showToast(`无法开启当前歌曲窗口：${String(reason)}`);
    }
  }

  async function toggleDesktopLyricsEdit() {
    if (!isTauri()) return;
    try {
      const res = await invoke<{ config: { enabled: boolean }; editing: boolean }>(
        overlayEditing ? 'overlay_lock' : 'overlay_edit'
      );
      overlayEnabled = !!res?.config?.enabled;
      overlayEditing = !!res?.editing;
      showToast(overlayEditing ? '桌面歌词已解锁：可直接拖动或调整字号/跨度/透明度' : '桌面歌词已锁定并开启鼠标穿透');
    } catch {}
  }

  async function toggleNowWidgetEdit() {
    if (!isTauri()) return;
    try {
      const status = await invoke<{ enabled: boolean; editing: boolean }>('now_widget_status');
      const res = await invoke<{ enabled: boolean; editing: boolean }>(
        status?.editing ? 'now_widget_lock' : 'now_widget_edit'
      );
      nowWidgetEnabled = !!res?.enabled;
      showToast(res?.editing ? '当前歌曲窗已解锁：可直接拖动或调整尺寸/字体/透明度' : '当前歌曲窗已锁定并开启鼠标穿透');
    } catch (reason) {
      showToast(`无法解锁当前歌曲窗口：${String(reason)}`);
    }
  }

  $effect(() => {
    if (!isTauri()) return;
    let unlistenOverlay: (() => void) | undefined;
    let unlistenWidget: (() => void) | undefined;
    let unlistenOffset: (() => void) | undefined;
    void invoke<{ config: { enabled: boolean }; editing: boolean }>('overlay_config')
      .then(s => {
        overlayEnabled = !!s?.config?.enabled;
        overlayEditing = !!s?.editing;
      })
      .catch(() => {});
    void invoke<{ enabled: boolean }>('now_widget_status')
      .then(s => {
        nowWidgetEnabled = !!s?.enabled;
      })
      .catch(() => {});
    void listen<{ config: { enabled: boolean }; editing: boolean }>('overlay-state-changed', event => {
      overlayEnabled = !!event.payload?.config?.enabled;
      overlayEditing = !!event.payload?.editing;
    }).then(fn => {
      unlistenOverlay = fn;
    });
    void listen<{ enabled: boolean }>('now-widget-state-changed', event => {
      nowWidgetEnabled = !!event.payload?.enabled;
    }).then(fn => {
      unlistenWidget = fn;
    });
    void listen<{ delta: number }>('overlay-lyric-offset', event => {
      const delta = Number(event.payload?.delta ?? 0);
      setLyricPreferences(lyricSelection, delta === 0 ? 0 : lyricOffset + delta);
    }).then(fn => {
      unlistenOffset = fn;
    });
    return () => {
      unlistenOverlay?.();
      unlistenWidget?.();
      unlistenOffset?.();
    };
  });

  $effect(() => {
    if (!isTauri() || !overlayEnabled) return;
    const song = playback.currentSong ?? selected;
    const title = song?.title ?? (current || '');
    const artist = song?.detail ?? '';
    const v = lyricVersion;
    const clock = lyricClock;
    const elapsed = clock.advancing ? Math.min(3.0, Math.max(0, (performance.now() - clock.at) / 1000)) : 0;
    const pos = Math.max(0, clock.position + elapsed * clock.rate - lyricOffset);
    void invoke('overlay_sync', {
      payload: {
        songId: currentSongId || current,
        title,
        artist,
        playing: currentlyPlaying,
        rate: clock.rate,
        position: pos,
        offset: lyricOffset,
        synced: !!v?.synced,
        lines: v?.lines ?? [],
      },
    }).catch(() => {});
  });

  $effect(() => {
    if (!isTauri() || !nowWidgetEnabled) return;
    const song = playback.currentSong ?? selected;
    const title = song?.title ?? (current || '等待播放');
    const artist = song?.detail ?? '';
    const cover = song ? (artworkSources(song)[0] ?? song.cover ?? '') : '';
    const accent = typeof document !== 'undefined' ? getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() : '';
    void themeId;
    void invoke('now_widget_sync', {
      payload: {
        title,
        artist,
        cover,
        playing: currentlyPlaying,
        accent: accent || undefined,
        position: playback.position ?? 0,
        duration: duration ?? 0,
      },
    }).catch(() => {});
  });
  let lyricIndex = $state(-1);
  let lyricFollow = $state(true);

  $effect(() => {
    void currentSongId;
    lyricFollow = true;
  });

  $effect(() => {
    const lines = lyricVersion?.synced ? lyricVersion.lines : null;
    const clock = lyricClock;
    const offset = lyricOffset;
    const visible = lyricsVisible || immersiveOpen || (view==='now' && appearance.coverLyric && !appearance.classicPlayer);
    const animate = visible && clock.advancing && !document.hidden && !windowBackground;
    const maxPosition = duration || Infinity;
    let frame = 0;
    function paint(now: number) {
      const elapsed = animate ? Math.min(2.5, Math.max(0, (now - clock.at) / 1000)) : 0;
      const position = Math.min(maxPosition, clock.position + elapsed * clock.rate) - offset;
      // Synced rows are ordered. Only the active row and its progress change.
      let low = 0;
      let high = lines?.length ?? 0;
      while (low < high) {
        const mid = (low + high) >>> 1;
        if (lines![mid].time <= position + 0.08) low = mid + 1;
        else high = mid;
      }
      lyricIndex = low - 1;
      lyricFrame = position;
      if (animate) frame = requestAnimationFrame(paint);
    }
    if (visible && lines?.length) paint(performance.now());
    else lyricIndex = -1;
    return () => cancelAnimationFrame(frame);
  });

  function setLyricPreferences(source: string, offset: number) {
    lyricSelection = source;
    lyricOffset = Math.max(-15, Math.min(15, offset));
    saveLyricPreferences(lyricTrack, lyricSelection, lyricOffset);
  }

  $effect(() => {
    const preference = lyricPreferences(lyricTrack);
    lyricSelection = preference.source ?? 'auto';
    lyricOffset = preference.offset ?? 0;
  });

  $effect(() => {
    const id = currentSongId;
    legacyLyrics = [];
    legacyLyricsOwner = '';
    if (!id || !legacyLyricEnabled) return;
    let active = true;
    void invoke<LyricVersion[]>('legacy_lyrics', {id}).then(rows => {
      if (active && currentSongId === id) {
        legacyLyrics = rows;
        legacyLyricsOwner = id;
      }
    }).catch(() => {});
    return () => { active = false; };
  });

  let onlineLyricsSongId = '';
  let autoRecoveredLyricsFor = '';
  let lastHandledRefreshNonce = 0;

  $effect(() => {
    const refreshNonce = lyricRefreshNonce;
    const id = currentSongId;
    const providers = onlineLyricProviders;
    const song = untrack(() => playback.currentSong ?? (selected?.id === id ? selected : undefined));
    const cached = id ? cachedLyrics(id) : undefined;
    if (id !== onlineLyricsSongId) {
      onlineLyricsSongId = id;
      onlineLyrics = cached?.rows ?? [];
      onlineLyricsOwner = cached?.rows?.length ? id : '';
      autoRecoveredLyricsFor = '';
    } else if (cached?.rows?.length && untrack(() => !onlineLyrics.length || onlineLyricsOwner !== id)) {
      onlineLyrics = cached.rows;
      onlineLyricsOwner = id;
    }
    const offline = isOffline;
    const force = !offline && refreshNonce !== lastHandledRefreshNonce;
    if (!id || !providers.length || (!force && freshLyrics(cached, providers)) || (offline && cached?.rows?.length)) {
      lyricsLoading = false;
      return;
    }
    if (!song) return;
    lastHandledRefreshNonce = refreshNonce;
    let active = true;
    lyricsLoading = !offline;
    const progress = (rows: LyricVersion[]) => untrack(() => {
      if (!active || currentSongId !== id) return;
      onlineLyrics = mergeLyrics(rows, onlineLyricsOwner === id ? onlineLyrics : []);
      onlineLyricsOwner = id;
    });
    void fetchLyrics(song, untrack(() => duration || null), providers, force, progress, offline).then(rows => {
      if (active && currentSongId === id && rows.length) {
        onlineLyrics = rows;
        onlineLyricsOwner = id;
      }
    }).catch(() => {}).finally(() => { if (active) lyricsLoading = false; });
    return () => { active = false; };
  });

  $effect(() => {
    if (isOffline) return;
    if (!(lyricsVisible || overlayEnabled) || !currentSongId || lyricsLoading || lyricVersions.length || !onlineLyricProviders.length) return;
    if (autoRecoveredLyricsFor === currentSongId) return;
    autoRecoveredLyricsFor = currentSongId;
    lyricRefreshNonce += 1;
  });

  function effectiveWordEnd(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): number {
    if (Number.isFinite(word.end) && word.end > word.start) return word.end;
    const nextStart = words[wi + 1]?.start;
    if (Number.isFinite(nextStart) && nextStart > word.start) return nextStart;
    if (Number.isFinite(lineEnd) && lineEnd! > word.start) return lineEnd!;
    return word.start + 0.45;
  }

  function wordFill(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): string {
    const end = effectiveWordEnd(word, words, wi, lineEnd);
    const ratio = Math.max(0, Math.min(1, (lyricFrame - word.start) / Math.max(0.05, end - word.start)));
    return (ratio * 100).toFixed(1) + '%';
  }

  function wordSinging(word: TimedWord, words: TimedWord[], wi: number, lineEnd?: number): boolean {
    const end = effectiveWordEnd(word, words, wi, lineEnd);
    return lyricFrame >= word.start && lyricFrame <= end;
  }

  function hasValidWords(text: string, words?: TimedWord[]): words is TimedWord[] {
    if (!words || words.length < 2) return false;
    const joined = words.map(w => w.text).join('').replace(/\s+/g, '');
    return joined.length > 0 && joined === text.replace(/\s+/g, '');
  }

  function lyricFill(index: number, words?: TimedWord[]) {
    const lines = lyricVersion?.lines ?? [];
    const line = lines[index];
    if (!line) return '0%';
    const nextLine = lines[index + 1]?.time;
    if (words?.length) {
      let completed = 0, total = 0;
      for (let wi = 0; wi < words.length; wi++) {
        const word = words[wi];
        const end = effectiveWordEnd(word, words, wi, nextLine);
        const width = Math.max(1, word.text.length);
        total += width;
        completed += width * Math.max(0, Math.min(1, (lyricFrame - word.start) / Math.max(0.05, end - word.start)));
      }
      if (total) return (100 * completed / total).toFixed(1) + '%';
    }
    const end = nextLine ?? line.time + 3;
    const fraction = Math.min(1, Math.max(0, (lyricFrame - line.time) / Math.max(.25, end - line.time)));
    return `${fraction * 100}%`;
  }

  const attempted=new Set<string>();
  function setSmart(value:boolean){
    smart=value;
    try{localStorage.setItem('smart-downloads',value?'1':'0')}catch{}
    if(value){attempted.clear();void saveFrequentlyPlayed(false)}
  }
  function setSmartMaxTracks(value: number) {
    const valid = [50, 100, 200, 500].includes(value) ? value : 100;
    smartMaxTracks = valid;
    try { localStorage.setItem('smart-downloads-max', String(valid)); } catch {}
  }
  function setSmartIncludeFavorites(value: boolean) {
    smartIncludeFavorites = value;
    try { localStorage.setItem('smart-downloads-favorites', value ? '1' : '0'); } catch {}
  }
  async function cancelOfflineDownload() {
    cancelBatch = true;
    if (isTauri()) {
      try { await invoke<boolean>('cancel_offline_batch'); } catch {}
    }
  }
  async function downloadCollection(items: Song[]) {
    if (downloadBusy) return;
    if (isOffline) {
      showToast('当前处于离线模式，无法下载新歌曲');
      return;
    }
    const known = new Set(downloads.map(song => song.id));
    const unique = new Map(items.filter(song => /^[\w-]{11}$/.test(song.id) && !known.has(song.id)).map(song => [song.id,song]));
    if (!unique.size) { downloadMessage = '这些歌曲已下载。'; return; }
    downloadBusy = true;
    downloading = true;
    cancelBatch = false;
    const total = unique.size;
    if (isTauri()) {
      const tracks = [...unique.values()].map(song => {
        const lrcText = (song.id === currentSongId && lyricVersion?.synced && lyricVersion.lines.length)
          ? lyricVersion.lines.map(l => {
              const m = Math.floor(l.time / 60);
              const s = (l.time % 60).toFixed(2).padStart(5, '0');
              return `[${String(m).padStart(2, '0')}:${s}]${l.text}`;
            }).join('\n')
          : undefined;
        return {
          id: song.id,
          title: song.title,
          artist: song.detail ?? '',
          album: song.album ?? '',
          artwork: song.cover ?? '',
          lrc: lrcText,
        };
      });
      offlineBatch = { done: 0, total, skipped: 0, failed: 0, currentId: '', currentTitle: '', active: true, cancelled: false };
      downloadMessage = `正在离线下载 0 / ${total}`;
      try {
        const result = await invoke<OfflineBatchProgress>('download_tracks_offline', { tracks });
        offlineBatch = result;
        await syncOfflineSongs(false);
        const saved = Math.max(0, result.done - result.failed);
        downloadMessage = `${result.cancelled ? '下载已停止' : '下载结束'} · 已保存 ${saved} 首${result.failed ? ' · 失败 ' + result.failed + ' 首' : ''}`;
      } catch (reason) {
        downloadMessage = String(reason);
      } finally {
        downloading = false;
        downloadBusy = false;
        offlineBatch = null;
      }
      return;
    }
    let processed = 0, saved = 0, failed = 0;
    try {
      for (const song of unique.values()) {
        if (cancelBatch) break;
        downloadMessage = `下载 ${processed + 1}/${total} · ${song.title}`;
        try {
          const lrcText = (song.id === currentSongId && lyricVersion?.synced && lyricVersion.lines.length)
            ? lyricVersion.lines.map(l => {
                const m = Math.floor(l.time / 60);
                const s = (l.time % 60).toFixed(2).padStart(5, '0');
                return `[${String(m).padStart(2, '0')}:${s}]${l.text}`;
              }).join('\n')
            : undefined;
          await invoke('save_offline_song', {
            id: song.id,
            title: song.title,
            artist: song.detail ?? '',
            album: song.album ?? '',
            artwork: song.cover ?? '',
            lrc: lrcText,
          });
          downloads = [...downloads, song];
          localStorage.setItem('offline-songs', JSON.stringify(downloads));
          saved++;
        } catch { failed++; }
        processed++;
      }
      downloadMessage = `${processed < total ? '下载已停止' : '下载结束'} · 已保存 ${saved} 首${failed ? ' · 失败 ' + failed + ' 首' : ''}`;
    } finally { downloading = false; downloadBusy = false; }
  }
  function downloadCurrent() { if (playback.currentSong) void downloadCollection([playback.currentSong]); }

  async function saveFrequentlyPlayed(manual = false){
    if ((!smart && !manual) || downloadBusy || smartRunning) return;
    if (isOffline) {
      if (manual) showToast(t('当前处于离线模式，无法执行智能下载'));
      return;
    }
    if (isWeakNetwork && !manual) return;
    if (guestMode && !manual) return;
    if (manual) attempted.clear();
    const maxCap = Math.max(25, Math.min(500, smartMaxTracks || 100));
    if (downloads.length >= maxCap) {
      if (manual) showToast(t('已达到智能下载上限（%s 首）').replace('%s', String(maxCap)));
      return;
    }
    try {
      const stats = await invoke<StorageBreakdown>('storage_breakdown');
      if (stats.offlineBytes >= 2 * 1024 * 1024 * 1024) {
        if (manual) showToast(t('离线缓存已达到 2 GiB 上限'));
        return;
      }
    } catch {}
    const existing = new Set(downloads.map(s => s.id));
    const candidates: Song[] = [];
    const seen = new Set<string>();
    const pushCandidate = (song: Song) => {
      if (!song?.id || existing.has(song.id) || attempted.has(song.id) || seen.has(song.id)) return;
      seen.add(song.id);
      candidates.push(song);
    };
    if (smartIncludeFavorites) {
      for (const fav of favorites) pushCandidate(fav);
    }
    const weekAgo = Date.now() - 7 * 86_400_000;
    const rankedHistory = [...history].sort((a, b) => {
      const scoreA = a.count * 2 + (a.last >= weekAgo ? 3 : 0);
      const scoreB = b.count * 2 + (b.last >= weekAgo ? 3 : 0);
      return scoreB - scoreA;
    });
    for (const entry of rankedHistory) {
      if (entry.count >= 2 || manual) pushCandidate(entry.song);
    }
    const batchLimit = Math.min(manual ? 12 : 4, Math.max(0, maxCap - downloads.length));
    const batch = candidates.slice(0, batchLimit);
    if (!batch.length) {
      if (manual) showToast(t('当前常听与收藏歌曲均已离线缓存'));
      return;
    }
    downloadBusy = true;
    smartRunning = true;
    let saved = 0;
    try {
      for (const song of batch) {
        if ((!smart && !manual) || isOffline || (isWeakNetwork && !manual)) break;
        attempted.add(song.id);
        try {
          await invoke('save_offline_song', { id: song.id });
          downloads = [...downloads, song];
          try { localStorage.setItem('offline-songs', JSON.stringify(downloads)); } catch {}
          saved++;
        } catch {/* Retry in a future session. */}
      }
      if (manual) {
        showToast(
          saved > 0
            ? t('智能下载完成：新增 %s 首离线歌曲').replace('%s', String(saved))
            : t('本次未新增离线歌曲，请稍后重试')
        );
      }
    } finally {
      downloadBusy = false;
      smartRunning = false;
    }
  }

  $effect(() => {
    if (!smart || !isTauri()) return;
    const bootTimer = window.setTimeout(() => { void saveFrequentlyPlayed(false); }, 45_000);
    const periodic = window.setInterval(() => { void saveFrequentlyPlayed(false); }, 6 * 3600_000);
    return () => {
      window.clearTimeout(bootTimer);
      window.clearInterval(periodic);
    };
  });
  $effect(() => {
    let lastDay = '';
    const checkAlarm = () => {
      try {
        const raw = localStorage.getItem('next-music-alarm');
        if (!raw) return;
        const cfg = JSON.parse(raw) as { enabled?: boolean; time?: string; daily?: boolean; source?: string };
        if (!cfg.enabled || !cfg.time) return;
        const now = new Date();
        const hhmm = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
        const today = `${now.getFullYear()}-${now.getMonth() + 1}-${now.getDate()}`;
        if (hhmm !== cfg.time || lastDay === today) return;
        lastDay = today;
        let tracks: Song[] = [];
        if (cfg.source === 'favorites') {
          tracks = favorites;
        } else if (cfg.source === 'history') {
          tracks = history.map(h => h.song);
        } else if (cfg.source) {
          const lists = JSON.parse(localStorage.getItem('desktop-local-playlists') ?? '[]') as { id: string; tracks: Song[] }[];
          tracks = lists.find(l => l.id === cfg.source)?.tracks ?? [];
        }
        if (!tracks.length) tracks = favorites.length ? favorites : history.map(h => h.song);
        if (tracks.length) {
          void queueSongs(tracks, 'play');
          showToast(`音乐闹钟唤醒（${cfg.time}）`);
        }
        if (cfg.daily === false) {
          localStorage.setItem('next-music-alarm', JSON.stringify({ ...cfg, enabled: false }));
        }
      } catch {}
    };
    const timer = setInterval(checkAlarm, 15000);
    return () => clearInterval(timer);
  });
  $effect(()=>{
    const term=query.trim();
    suggestions=[];
    suggestionItems=[];
    highlightedSuggestion = -1;
    if(!searchFocused||!term||term.length>160)return;
    let current=true;
    const timer=setTimeout(()=>{
      void invoke<{ queries: string[]; items: Song[] }>('search_suggestions_rich',{query:term}).then(res=>{
        if(current){
          suggestions=res.queries ?? [];
          suggestionItems=res.items ?? [];
        }
      }).catch(()=>{});
    },220);
    return ()=>{current=false;clearTimeout(timer)};
  });
  function openAccount(){accountOpened=true;view='account';}
  function pickSuggestion(term:string){query=term;void search();}
  function handleSuggestionItem(item: Song) {
    searchFocused = false;
    if (item.kind === 'artist' || item.id.startsWith('UC')) {
      openArtistPage(item.artistId || item.id, true);
      return;
    }
    if (item.id.startsWith('VL') || item.id.startsWith('MPRE') || item.kind === 'album' || item.kind === 'playlist') {
      goHome();
      homeComponent?.openCollection(item);
      return;
    }
    void playOnline(item);
  }
  function navigateSuggestions(event: KeyboardEvent) {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    if (!searchFocused || !suggestions.length) return;
    event.preventDefault();
    const total = Math.min(suggestions.length, 7);
    highlightedSuggestion = event.key === 'ArrowDown'
      ? (highlightedSuggestion + 1) % total
      : highlightedSuggestion <= 0 ? total - 1 : highlightedSuggestion - 1;
  }
  function autoLoadMore(node: HTMLElement) {
    if (typeof IntersectionObserver === 'undefined') return;
    const obs = new IntersectionObserver(entries => {
      if (entries.some(e => e.isIntersecting) && !searchLoadingMore && searchContinuations[searchTab]) {
        void loadMoreSearch();
      }
    }, { rootMargin: '220px' });
    obs.observe(node);
    return { destroy() { obs.disconnect(); } };
  }

  function currentSearchHl(): string {
    const lang = (locale || '').toLowerCase();
    if (lang.startsWith('zh-tw') || lang.startsWith('zh-hk')) return 'zh-TW';
    if (lang.startsWith('zh')) return 'zh-CN';
    if (lang.startsWith('ja')) return 'ja';
    if (lang.startsWith('ko')) return 'ko';
    return 'en';
  }

  function enrichSearchSongTitles(ticket: number, songs: Song[], kind: 'song' | 'video' = 'song') {
    if (!isTauri() || !songs.length) return;
    void invoke<Record<string, string>>('resolve_original_titles', { songs: songs.slice(0, 16) })
      .then(map => {
        if (ticket !== searchRevision || !map || !Object.keys(map).length) return;
        const patchList = (list: Song[]) => list.map(s => (map[s.id] ? { ...s, title: map[s.id] } : s));
        if (kind === 'song') {
          results = patchList(results);
          searchCategories = { ...searchCategories, song: patchList(searchCategories.song) };
          if (searchTopResult && map[searchTopResult.id]) {
            searchTopResult = { ...searchTopResult, title: map[searchTopResult.id] };
          }
        } else {
          searchCategories = { ...searchCategories, video: patchList(searchCategories.video) };
        }
      })
      .catch(() => {});
  }

  async function selectSearchTab(nextTab: SearchTab) {
    searchTab = nextTab;
    if (searchScope !== 'online' || !submitted || nextTab === 'all' || searchLoadedTabs[nextTab]) return;
    const ticket = searchRevision;
    searchLoadingMore = true;
    try {
      const res = await invoke<UnifiedSearchRes>('search_unified', {
        query: submitted,
        kind: nextTab,
        hl: currentSearchHl(),
      });
      if (ticket !== searchRevision) return;
      const rows = res.items ?? [];
      searchLoadedTabs = { ...searchLoadedTabs, [nextTab]: true };
      searchContinuations = { ...searchContinuations, [nextTab]: res.continuation ?? null };
      if (nextTab === 'song') {
        results = rows;
        searchCategories = { ...searchCategories, song: rows };
        enrichSearchSongTitles(ticket, rows, 'song');
      } else {
        searchCategories = { ...searchCategories, [nextTab]: rows };
        if (nextTab === 'video') enrichSearchSongTitles(ticket, rows, 'video');
      }
      if (!searchDidYouMean && res.didYouMean) searchDidYouMean = res.didYouMean;
    } catch {}
    finally {
      if (ticket === searchRevision) searchLoadingMore = false;
    }
  }

  async function loadMoreSearch() {
    if (searchScope !== 'online' || searchLoadingMore || searchTab === 'all') return;
    const cont = searchContinuations[searchTab];
    if (!cont) return;
    const ticket = searchRevision;
    const activeTab = searchTab;
    searchLoadingMore = true;
    try {
      const res = await invoke<UnifiedSearchRes>('search_unified', {
        query: submitted,
        kind: activeTab,
        continuation: cont,
        hl: currentSearchHl(),
      });
      if (ticket !== searchRevision) return;
      const incoming = res.items ?? [];
      searchContinuations = { ...searchContinuations, [activeTab]: res.continuation ?? null };
      if (activeTab === 'song') {
        const seen = new Set(results.map(s => s.id));
        const merged = [...results, ...incoming.filter(s => !seen.has(s.id))];
        results = merged;
        searchCategories = { ...searchCategories, song: merged };
        enrichSearchSongTitles(ticket, incoming, 'song');
      } else {
        const prev = searchCategories[activeTab];
        const seen = new Set(prev.map(s => s.id));
        const merged = [...prev, ...incoming.filter(s => !seen.has(s.id))];
        searchCategories = { ...searchCategories, [activeTab]: merged };
        if (activeTab === 'video') enrichSearchSongTitles(ticket, incoming, 'video');
      }
    } catch {}
    finally {
      if (ticket === searchRevision) searchLoadingMore = false;
    }
  }

  function clearSearchState() {
    searchRevision++;
    searching = false;
    searchLoadingMore = false;
    submitted = '';
    query = '';
    searchTab = 'all';
    searchError = '';
    searchTopResult = null;
    searchDidYouMean = '';
    searchLoadedTabs = {};
    searchContinuations = {};
    results = [];
    searchCategories = { song: [], video: [], album: [], artist: [], playlist: [], podcast: [] };
  }

  async function search(overrideTerm?: string, targetTab: SearchTab = 'all', fromNavRestore = false) {
    const term = (overrideTerm ?? query).trim();
    if (!term) return;
    const ticket = ++searchRevision;
    searchFocused = false;
    if (!fromNavRestore) view = 'search';
    submitted = term;
    searchTab = targetTab;
    searchError = '';
    searchTopResult = null;
    searchDidYouMean = '';
    searchLoadedTabs = {};
    searchContinuations = {};
    results = [];
    searchCategories = { song: [], video: [], album: [], artist: [], playlist: [], podcast: [] };
    if (!fromNavRestore && !guestMode) {
      saveSearchHistory([term, ...searchHistory.filter(x => x.toLowerCase() !== term.toLowerCase())]);
    }
    if (searchScope !== 'online') {
      searching = false;
      return;
    }
    searching = true;
    try {
      const res = await invoke<UnifiedSearchRes>('search_unified', {
        query: term,
        kind: 'all',
        hl: currentSearchHl(),
      });
      if (ticket !== searchRevision) return;
      const songs = res.songs ?? [];
      results = songs;
      searchTopResult = res.topResult ?? null;
      searchDidYouMean = res.didYouMean ?? '';
      searchCategories = {
        song: songs,
        video: res.videos ?? [],
        album: res.albums ?? [],
        artist: res.artists ?? [],
        playlist: res.playlists ?? [],
        podcast: res.podcasts ?? [],
      };
      enrichSearchSongTitles(ticket, songs, 'song');
      if (targetTab !== 'all') {
        void selectSearchTab(targetTab);
      }
    } catch (reason) {
      if (ticket === searchRevision) searchError = String(reason);
    } finally {
      if (ticket === searchRevision) searching = false;
    }
  }

  let selectionRevision = 0;
  async function selectOnline(song: Song, task: () => Promise<Snapshot>, expand: boolean) {
    if (busy) return;
    const request = ++selectionRevision;
    revision++;
    selected = song;
    pending = song.title;
    error = '';
    dismissedPlaybackError = null;
    try {
      const state = await task();
      if (request !== selectionRevision) return;
      lastPlayed = null;
      revision++;
      updatePlayback(state, false);
      if (expand && appearance.expandOnPlay) { panel = 'lyrics'; openNow(); }
    } catch (reason) {
      if (request === selectionRevision && String(reason) !== '已切换至其他歌曲') error = String(reason);
    } finally {
      if (request === selectionRevision) { pending = ''; selected = null; }
    }
  }

  function playOnline(song: Song, expand = true) {
    if (remoteStatus?.connectedHost && isTauri()) {
      void commandRemote('play-track', song.id);
      showToast(`已在「${remoteStatus.connectedHost.name}」点播 ${song.title}`);
      return Promise.resolve();
    }
    if (isOffline && /^[\w-]{11}$/.test(song.id) && !downloadedIds.has(song.id)) {
      showToast('当前处于离线模式，该歌曲尚未下载');
      return Promise.resolve();
    }
    downloadMessage = '';
    return selectOnline(song, () => invoke<Snapshot>('play_online_song', { song }), expand);
  }

  function queueSongs(songs: Song[], mode: 'play'|'next'|'append', index = 0, shuffle = false) {
    const clean = songs
      .filter(s => s && typeof s.id === 'string' && /^[\w-]{11}$/.test(s.id))
      .map(s => ({ id: s.id, title: (s.title || s.id).trim(), detail: s.detail ?? '', cover: s.cover ?? '' }));
    if (!clean.length) {
      showToast('没有可加入队列的有效歌曲');
      return;
    }
    const safeIndex = Math.max(0, Math.min(index, clean.length - 1));
    const start = shuffle ? Math.floor(Math.random() * clean.length) : safeIndex;
    if (mode !== 'play') {
      const prevLen = playback.queue.length;
      return invoke<Snapshot>('queue_collection', { songs: clean, mode, index: start, shuffle })
        .then(next => {
          revision += 1;
          playback = next;
          const added = Math.max(0, next.queue.length - prevLen);
          if (added === 0) {
            showToast('已在待播队列中，未重复添加');
          } else {
            showToast(mode === 'next' ? `已设为下一首播放（${added} 首）` : `已加入待播队列（${added} 首）`);
          }
          return next;
        })
        .catch(reason => {
          showToast(String(reason));
          return null;
        });
    }
    return selectOnline(clean[start], () =>
      invoke<Snapshot>('queue_collection', { songs: clean, mode, index: start, shuffle }), true);
  }

  onMount(() => {
    document.documentElement.lang=locale;
    loadSidebarPlaylists();
    const query=matchMedia('(prefers-color-scheme: light)');
    const scheme=(event:MediaQueryListEvent)=>systemLight=event.matches;
    query.addEventListener('change',scheme);
    const onNetOnline = () => {
      isOnline = true;
      if (!manualOfflineMode) {
        showToast('网络已恢复连接');
        void runDailyBetterLyricsVerify(false);
      }
    };
    const onNetOffline = () => {
      isOnline = false;
      showToast('网络已断开，已切换至离线模式');
    };
    const onConnChange = () => {
      browserWeak = readBrowserWeakNetwork();
    };
    const conn = getBrowserConnection();
    conn?.addEventListener?.('change', onConnChange);
    window.addEventListener('online', onNetOnline);
    window.addEventListener('offline', onNetOffline);
    void restoreFonts().then(files=>localFonts=files).catch(()=>{});
    if (!isTauri()) return ()=>{query.removeEventListener('change',scheme);conn?.removeEventListener?.('change', onConnChange);window.removeEventListener('online', onNetOnline);window.removeEventListener('offline', onNetOffline);};
    void (async ()=>{
      await Promise.all([updateDesktop(),restoreEqualizer().catch(reason=>{error=String(reason)})]);
      if (desktop?.preferences.playOnStart) {
        const saved=await invoke<Snapshot>('playback_state');
        if (saved.restoreQueue && saved.index!==null && !saved.playing) await control({type:'resume'});
      }
    })().catch(reason=>error=String(reason));
    let polling = false;
    let refreshQueued = false;
    let closed = false;
    async function refresh(force = false) {
      const hidden = document.hidden || windowBackground;
      const needsBgPoll = overlayEnabled || nowWidgetEnabled || autoplay || discordEnabled;
      if (busy || (!force && hidden && !needsBgPoll)) return;
      if (polling) {
        if (force) refreshQueued = true;
        return;
      }
      const started = revision;
      polling = true;
      try {
        const state = await invoke<Snapshot>('playback_state');
        if (!closed && started === revision) updatePlayback(state);
      } catch (reason) {
        if (!closed) error = String(reason);
      } finally {
        polling = false;
        if (refreshQueued && !closed) {
          refreshQueued = false;
          void refresh(true);
        }
      }
    }
    try {
      historyEnabled = localStorage.getItem('local-history-enabled') !== '0';
      const savedArtists: unknown = JSON.parse(localStorage.getItem('next-blocked-artists') ?? '[]');
      if (Array.isArray(savedArtists)) blockedArtists = [...new Set(savedArtists.filter((name): name is string => typeof name === 'string' && !!name.trim()))].slice(0, 100);
      const stored=JSON.parse(localStorage.getItem('listening-history')??'[]');
      if(Array.isArray(stored)) {
        history=stored.filter(h=>h?.song?.id && Number.isFinite(h.count));
        const brokenIds = history.slice(0, 20).filter(h => !h.song.title || h.song.title === h.song.id).map(h => h.song.id);
        if (brokenIds.length > 0) {
          void (async () => {
            let changed = false;
            for (const bid of brokenIds) {
              try {
                const meta = await invoke<Song>('resolve_song_meta', { id: bid });
                if (meta?.title && meta.title !== bid) {
                  history = history.map(h => h.song.id === bid ? { ...h, song: { ...h.song, title: meta.title, detail: h.song.detail || meta.detail, cover: h.song.cover || meta.cover } } : h);
                  changed = true;
                }
              } catch {}
            }
            if (changed) {
              try { localStorage.setItem('listening-history', JSON.stringify(history)); } catch {}
            }
          })();
        }
      }
    }catch{/* A new profile starts with empty history. */}
    try {
      const stored=JSON.parse(localStorage.getItem('desktop-favorites')??'[]');
      if(Array.isArray(stored))favorites=stored.filter(song=>typeof song?.id==='string'&&typeof song?.title==='string');
    }catch{}
    try{
      smart=localStorage.getItem('smart-downloads')==='1';
      autoplay=localStorage.getItem('radio-autoplay')==='1';
      discordShowPaused = localStorage.getItem('discord-show-paused') !== '0';
      const discordSaved = JSON.parse(localStorage.getItem('discord-options') ?? '{}') ?? {};
      discordOptions = normalizeDiscordOptions(discordSaved);
      if (localStorage.getItem('discord-presence')==='1') void setDiscord(true);
      const stored=JSON.parse(localStorage.getItem('offline-songs')??'[]');
      if(Array.isArray(stored))downloads=stored;
    }catch{}
    void syncOfflineSongs(true);
    void invoke<'good' | 'poor' | 'offline'>('network_quality')
      .then(q => {
        if (q === 'good' || q === 'poor' || q === 'offline') backendQuality = q;
      })
      .catch(() => {});
    void invoke<OfflineBatchProgress>('offline_batch_status')
      .then(st => {
        if (st?.active) {
          offlineBatch = st;
          downloading = true;
          downloadBusy = true;
          downloadMessage = `正在离线下载 ${st.done} / ${st.total}`;
        }
      })
      .catch(() => {});
    void saveFrequentlyPlayed();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const scheduleRefresh = () => {
      if (closed) return;
      const hidden = document.hidden || windowBackground;
      const needsFloating = overlayEnabled || nowWidgetEnabled;
      const needsBg = needsFloating || autoplay || discordEnabled;
      if (hidden && !needsBg) {
        // Fully idle when minimized/hidden — Rust playback.rs handles audio, queue & SMTC natively
        timer = undefined;
        return;
      }
      const delayMs = hidden
        ? (needsFloating ? 400 : 5000)
        : (playback.playing ? (needsFloating ? 250 : 300) : 1000);
      timer = window.setTimeout(async () => {
        await refresh();
        scheduleRefresh();
      }, delayMs);
    };
    const wakeIfActive = () => {
      if (closed) return;
      window.clearTimeout(timer);
      timer = undefined;
      const hidden = document.hidden || windowBackground;
      if (!hidden) {
        void refresh().then(scheduleRefresh);
      } else {
        scheduleRefresh();
      }
    };
    const syncListeners = isTauri() ? [
      listen<Song[]>('favorites-synced', ({payload}) => {
        const merged = [...favorites, ...payload.filter(s => !favoriteIds.has(s.id))];
        try {
          localStorage.setItem('desktop-favorites', JSON.stringify(merged));
          favorites = merged;
        } catch { error = '无法保存本机收藏。'; }
      }),
      listen<{id:string;key:string}>('desktop-lyric-selected', ({payload}) => {
        if (payload.id === currentSongId) setLyricPreferences(payload.key || 'auto', lyricOffset);
      }),
      listen<'good' | 'poor' | 'offline'>('network-quality-changed', ({ payload }) => {
        if (payload === 'good' || payload === 'poor' || payload === 'offline') {
          backendQuality = payload;
        }
      }),
      listen<OfflineBatchProgress>('offline-batch-progress', ({ payload }) => {
        if (!payload) return;
        offlineBatch = payload.active ? payload : null;
        downloading = payload.active;
        downloadBusy = payload.active;
        if (payload.active) {
          downloadMessage = `正在离线下载 ${payload.done} / ${payload.total}${payload.currentTitle ? ' · ' + payload.currentTitle : ''}`;
        }
        if (payload.done > 0) {
          void syncOfflineSongs(false);
        }
      })
    ] : [];
    if (isTauri()) void invoke('publish_favorites', {songs:favorites}).catch(() => {});
    let unlistenBgOverlay: Promise<() => void> | null = isTauri()
      ? listen('overlay-bg-refresh', () => {
          void refresh(true);
        })
      : null;
    const onVis = () => {
      if (!document.hidden && windowBackground) windowBackground = false;
      wakeIfActive();
      if (!document.hidden && !closed && !isOffline) {
        void runDailyBetterLyricsVerify(false);
      }
    };
    document.addEventListener('visibilitychange', onVis);
    let unlistenPower: (() => void) | undefined;
    let unlistenLtSync: (() => void) | undefined;
    if (isTauri()) {
      void listen<{ background?: boolean }>('window-power-mode', event => {
        const bg = !!event.payload?.background;
        if (windowBackground !== bg) {
          windowBackground = bg;
          wakeIfActive();
        }
      }).then(fn => { unlistenPower = fn; });
      void listen('lt-playback-synced', () => {
        if (closed) return;
        void refresh(true).then(() => {
          if (!timer && !closed) scheduleRefresh();
        });
      }).then(fn => { unlistenLtSync = fn; });
    }
    void refresh().then(scheduleRefresh);
    const updateInitTimer = window.setTimeout(() => {
      if (!closed) void checkAppUpdateSilently();
    }, 4000);
    const betterLyricsInitTimer = window.setTimeout(() => {
      if (!closed && !isOffline) void runDailyBetterLyricsVerify(false);
    }, 3500);
    const betterLyricsDailyTimer = window.setInterval(() => {
      if (!closed && !isOffline) void runDailyBetterLyricsVerify(false);
    }, 60 * 60 * 1000);
    const updatePollTimer = window.setInterval(() => {
      if (!closed && !document.hidden) void checkAppUpdateSilently();
    }, 4 * 60 * 60 * 1000);
    const playlistInitTimer = window.setTimeout(() => {
      if (!closed) void syncAccountPlaylists(true);
    }, 1500);
    const playlistPollTimer = window.setInterval(() => {
      if (!closed && !document.hidden) void syncAccountPlaylists(true);
    }, 2 * 60 * 1000);
    const onFocusPlaylistSync = () => {
      if (!closed && Date.now() - lastPlaylistSyncAt > 30_000) {
        void syncAccountPlaylists(true);
      }
    };
    const onRequestPlaylistSync = () => {
      if (!closed && Date.now() - lastPlaylistSyncAt > 15_000) {
        void syncAccountPlaylists(true);
      }
    };
    window.addEventListener('focus', onFocusPlaylistSync);
    window.addEventListener('ytm-request-playlist-sync', onRequestPlaylistSync);
    return () => {
      closed = true;
      window.clearTimeout(timer);
      window.clearTimeout(updateInitTimer);
      window.clearTimeout(betterLyricsInitTimer);
      window.clearInterval(betterLyricsDailyTimer);
      window.clearInterval(updatePollTimer);
      window.clearTimeout(playlistInitTimer);
      window.clearInterval(playlistPollTimer);
      window.removeEventListener('focus', onFocusPlaylistSync);
      window.removeEventListener('ytm-request-playlist-sync', onRequestPlaylistSync);
      for (const f of syncListeners) void f.then(off => off());
      void unlistenBgOverlay?.then(off => off());
      document.removeEventListener('visibilitychange', onVis);
      unlistenPower?.();
      unlistenLtSync?.();
      query.removeEventListener('change',scheme);
      conn?.removeEventListener?.('change', onConnChange);
      window.removeEventListener('online', onNetOnline);
      window.removeEventListener('offline', onNetOffline);
    };
  });

  $effect(() => {
    void currentSongId;
    if (lyricsContainer) lyricsContainer.scrollTop = 0;
  });

  $effect(() => {
    if (lyricFollow && lyricIndex >= 0 && lyricsVisible)
      void tick().then(() => {
        if (!activeLine || !lyricsContainer) return;
        const containerRect = lyricsContainer.getBoundingClientRect();
        const lineRect = activeLine.getBoundingClientRect();
        const targetTop = Math.max(
          0,
          lyricsContainer.scrollTop + (lineRect.top - containerRect.top) - containerRect.height / 2 + lineRect.height / 2
        );
        lyricsContainer.scrollTo({ top: targetTop, behavior: 'smooth' });
      });
  });

  async function run(task: () => Promise<Snapshot | null>, restarted = false) {
    if (busy) return;
    busy = true;
    revision++;
    error = '';
    dismissedPlaybackError = null;
    try {
      const state = await task();
      if (state) updatePlayback(state, restarted);
    } catch (reason) {
      error = String(reason);
    } finally {
      busy = false;
    }
  }

  let volumeDraft = $state<number | null>(null);
  let liveVol = $derived(volumeDraft ?? playback.volume);
  let liveVolPct = $derived(Math.round(liveVol * 100));
  let lastNonZeroVolume = $state(0.75);
  let volumeSyncTimer: number | undefined;
  let volumePending: number | null = null;
  let volumeSending = false;
  let volumeWheelAccum = 0;
  let volumeWheelResetTimer: number | undefined;

  async function flushVolume(value: number) {
    const clamped = Math.max(0, Math.min(1, Number.isFinite(value) ? value : 0.75));
    if (!isTauri()) {
      playback = { ...playback, volume: clamped };
      return;
    }
    if (volumeSending) {
      volumePending = clamped;
      return;
    }
    volumeSending = true;
    try {
      if (remoteStatus?.connectedHost) {
        await commandRemote('volume-set', undefined, Math.max(0, Math.min(100, Math.round(clamped * 100))));
      } else {
        revision++;
        const next = await invoke<Snapshot>('control_playback', {
          command: { type: 'volume', value: clamped },
        });
        if (next) {
          playback = { ...next, volume: volumeDraft ?? next.volume };
        }
      }
    } catch {
    } finally {
      volumeSending = false;
      if (volumePending !== null) {
        const queued = volumePending;
        volumePending = null;
        void flushVolume(queued);
      }
    }
  }

  function setVolumeRealtime(value: number, final = false) {
    const clamped = Math.max(0, Math.min(1, Number.isFinite(value) ? value : 0.75));
    const rounded = Math.round(clamped * 200) / 200;
    if (rounded > 0.005) lastNonZeroVolume = rounded;
    volumeDraft = final ? null : rounded;
    playback = { ...playback, volume: rounded };
    if (final) {
      if (volumeSyncTimer !== undefined) {
        window.clearTimeout(volumeSyncTimer);
        volumeSyncTimer = undefined;
      }
      void flushVolume(rounded);
      return;
    }
    if (volumeSyncTimer === undefined) {
      void flushVolume(rounded);
      volumeSyncTimer = window.setTimeout(() => {
        volumeSyncTimer = undefined;
        if (volumeDraft !== null) void flushVolume(volumeDraft);
      }, 32);
    }
  }

  function toggleMute() {
    const cur = volumeDraft ?? playback.volume;
    if (cur > 0.005) {
      lastNonZeroVolume = cur;
      setVolumeRealtime(0, true);
      showToast(t('已静音'));
    } else {
      const restored = lastNonZeroVolume > 0.005 ? lastNonZeroVolume : 0.75;
      setVolumeRealtime(restored, true);
      showToast(t('音量 %s%').replace('%s', String(Math.round(restored * 100))));
    }
  }

  function nudgeVolume(delta: number, announce = false) {
    const cur = volumeDraft ?? playback.volume;
    const next = Math.max(0, Math.min(1, Math.round((cur + delta) * 100) / 100));
    setVolumeRealtime(next, true);
    if (announce) {
      showToast(next <= 0.001 ? t('已静音') : t('音量 %s%').replace('%s', String(Math.round(next * 100))));
    }
  }

  function onVolumeWheel(event: WheelEvent) {
    event.preventDefault();
    const fine = event.shiftKey || event.altKey;
    const step = fine ? 0.01 : 0.02;
    const raw = Math.abs(event.deltaY) >= Math.abs(event.deltaX) ? -event.deltaY : event.deltaX;
    if (!Number.isFinite(raw) || raw === 0) return;
    // Normalize macOS trackpad pixel-level wheel ticks vs discrete mouse wheel notches
    const unit = event.deltaMode === 1 ? raw * 16 : raw;
    volumeWheelAccum += unit;
    if (volumeWheelResetTimer !== undefined) window.clearTimeout(volumeWheelResetTimer);
    volumeWheelResetTimer = window.setTimeout(() => { volumeWheelAccum = 0; }, 180);
    const threshold = fine ? 24 : 36;
    if (Math.abs(volumeWheelAccum) >= threshold) {
      const ticks = Math.trunc(volumeWheelAccum / threshold);
      volumeWheelAccum -= ticks * threshold;
      nudgeVolume(Math.max(-5, Math.min(5, ticks)) * step, false);
    }
  }

  function control(command: Action) {
    if (remoteStatus?.connectedHost && isTauri()) {
      let mapped: { action: string; id?: string; value?: number } | undefined;
      switch (command.type) {
        case 'toggle': mapped = { action: remoteStatus.snapshot?.playing ? 'pause' : 'resume' }; break;
        case 'pause': mapped = { action: 'pause' }; break;
        case 'resume': mapped = { action: 'resume' }; break;
        case 'next': mapped = { action: 'next' }; break;
        case 'previous': mapped = { action: 'previous' }; break;
        case 'shuffle': mapped = { action: 'queue-shuffle' }; break;
        case 'cycle_repeat': mapped = { action: 'queue-repeat' }; break;
        case 'seek': mapped = { action: 'seek', value: Math.max(0, Math.round(command.value * 1000)) }; break;
        case 'volume': mapped = { action: 'volume-set', value: Math.max(0, Math.min(100, Math.round(command.value * 100))) }; break;
      }
      if (mapped) {
        return commandRemote(mapped.action, mapped.id, mapped.value);
      }
    }
    if (isOffline && (command.type === 'next' || command.type === 'previous')) {
      const curIdx = playback.index ?? 0;
      const dir = command.type === 'next' ? 1 : -1;
      const targetIdx = findNextOfflineQueueIndex(curIdx, dir);
      if (targetIdx === null) {
        showToast('当前队列中没有已离线的歌曲');
        return Promise.resolve(null);
      }
      return run(() => invoke<Snapshot>('control_playback', { command: { type: 'play', value: targetIdx } }), true);
    }
    if (command.type === 'next' && !playback.hasNext && nextRadio && !isOffline) return playOnline(nextRadio);
    if (!busy && pending && ['next', 'previous', 'play', 'pause'].includes(command.type)) {
      selectionRevision++;
      pending = '';
      selected = null;
    }
    const upcoming = command.type === 'next' ? playback.nextSong : undefined;
    return run(async () => {
      if (upcoming) { selected = upcoming; pending = upcoming.title; }
      try {
        return await invoke<Snapshot>('control_playback', { command });
      } finally {
        if (upcoming) { pending = ''; selected = null; }
      }
    }, command.type === 'play' || command.type === 'previous');
  }

  function playLocal(paths: string[], index: number, shuffle: boolean) {
    return run(() => invoke<Snapshot>('play_local_tracks', { paths, index, shuffle }), true);
  }

  function addFiles() {
    return run(async () => {
      const results = await open({
        multiple: true,
        filters: [{ name: '音频', extensions: ['mp3', 'm4a', 'mp4', 'flac', 'wav', 'ogg'] }],
      });
      return results?.length ? invoke<Snapshot>('add_audio', { paths: results }) : null;
    });
  }

  function time(seconds: number) {
    const value = Math.max(0, Math.floor(seconds));
    return Math.floor(value / 60) + ':' + String(value % 60).padStart(2, '0');
  }
</script>

{#snippet lyricContent(line: LyricLine, index: number, active: boolean)}
  {@const nextTime = lyricVersion?.lines?.[index + 1]?.time}
  {@const wordTimed = hasValidWords(line.text, line.words)}
  {#if active && wordTimed}
    <span class="lyric-words-line">
      {#each line.words! as word, wi (`${wi}:${word.start}`)}
        <span
          class="lyric-word"
          class:enhanced={lyricSettings.enhancedLyrics}
          data-singing={lyricSettings.enhancedLyrics && wordSinging(word, line.words!, wi, nextTime)}
          style:--wfill={wordFill(word, line.words!, wi, nextTime)}
        >{word.text}</span>
      {/each}
    </span>
  {:else}
    <span class="lyric-plain-wrap">{line.text}</span>
  {/if}
  {#if lyricSettings.romanization && line.romanization}
    {#if active && line.romanizationWords && line.romanizationWords.length >= 2}
      <small class="lyric-secondary lyric-words-line">
        {#each line.romanizationWords as rword, ri (`r:${ri}:${rword.start}`)}
          {#if ri > 0}{' '}{/if}<span
            class="lyric-word"
            class:enhanced={lyricSettings.enhancedLyrics}
            data-singing={lyricSettings.enhancedLyrics && wordSinging(rword, line.romanizationWords, ri, nextTime)}
            style:--wfill={wordFill(rword, line.romanizationWords, ri, nextTime)}
          >{rword.text}</span>
        {/each}
      </small>
    {:else}
      <small class="lyric-secondary lyric-plain-wrap">{line.romanization}</small>
    {/if}
  {/if}
  {#if lyricSettings.translation && line.translation}<small class="lyric-secondary lyric-plain-wrap">{line.translation}</small>{/if}
{/snippet}

<svelte:head><title>YTM Desk Next</title></svelte:head>
<svelte:window onpagehide={() => listeningStats.flush()} onkeydown={keyboard} onclick={clickPlayerSpace} onmousedown={handleMouseNav} onmouseup={handleMouseNav} onauxclick={handleMouseNav} />

{#if desktop?.preferences.systemTitlebar !== true && !theater && !miniMode}
  <header class="app-titlebar" data-tauri-drag-region>
    <span data-tauri-drag-region><AudioLines size={16}/> YTM Desk Next</span>
    <div class="window-actions">
      <button aria-label={t('最小化')} onclick={()=>windowControl('minimize')}><Minus size={15}/></button>
      <button aria-label={t('最大化或还原')} onclick={()=>windowControl('maximize')}><Square size={13}/></button>
      <button class="window-close" aria-label={t('关闭窗口')} onclick={()=>windowControl('close')}><X size={16}/></button>
    </div>
  </header>
{/if}
<main class="desk" class:theater class:mini-mode={miniMode} class:custom-titlebar={desktop?.preferences.systemTitlebar !== true && !theater && !miniMode}
  class:cover-backdrop={!appearance.performanceMode && !windowBackground && artBackground && view === 'now'} class:blur-playlists={!appearance.performanceMode && !windowBackground && appearance.blurPlaylist} class:perf-mode={appearance.performanceMode} class:bg-idle={windowBackground}
  style:--desk-font={fontFamily(appearance.bodyFont,appearance.bodyFontName)} style:--desk-heading-font={fontFamily(appearance.headingFont,appearance.headingFontName)}>
  {#if !appearance.performanceMode && artBackground}
    <div class="theme-art" class:drifting={(look === 'motion' || appearance.coverBackground === 'on') && playback.playing} aria-hidden="true">
      <SmoothBackdrop item={playback.currentSong} />
    </div>
  {/if}
  {#if !appearance.performanceMode && appearance.ambientGlow && shownSong}
    <div class="desk-ambilight" class:breathing={playback.playing} aria-hidden="true">
      <SmoothBackdrop item={shownSong} />
    </div>
  {/if}
  <aside class="navigation" aria-label="主导航">
    <button class="brand" onclick={goHome} aria-label="YTM Desk · 首页"><span><AudioLines size={21} /></span><strong>YTM Desk</strong></button>
    <nav>
      <button aria-current={view === 'home' ? 'page' : undefined} onclick={goHome}><House size={20}/><span>{t('首页')}</span></button>
      <button aria-current={view === 'explore' ? 'page' : undefined} onclick={() => (view = 'explore')}><Compass size={20}/><span>{t('探索与榜单')}</span></button>
      <button aria-current={view === 'search' ? 'page' : undefined} onclick={openSearch}><Search size={20}/><span>{t('搜索')}</span></button>
      <button aria-current={view === 'music-library' ? 'page' : undefined} onclick={() => openLibrary('playlists')}><Library size={20}/><span>{t('音乐库')}</span></button>
      <button aria-current={view === 'recap' ? 'page' : undefined} onclick={() => (view = 'recap')}><BarChart3 size={20}/><span>{t('听歌统计')}</span></button>
      <button onclick={() => (playlistToolsOpen = true)}><Link2 size={20}/><span>{t('歌单导入与体检')}</span></button>
    </nav>
    {#if sidebarPlaylists.length && (!guestMode || guestOneTimeLogin)}
      <div class="nav-playlists" aria-label={t('我的歌单')}>
        <small class="nav-playlists-title">{t('我的歌单')}</small>
        <div class="nav-playlists-list">
          {#each sidebarPlaylists as pl (pl.id)}
            <button
              class="nav-playlist-item"
              title={pl.title}
              use:contextTrigger={() => coords => showCollectionContextMenu(coords, pl, { onOpen: () => { goHome(); homeComponent?.openCollection(pl); } })}
              onclick={() => {
                goHome();
                homeComponent?.openCollection(pl);
              }}
            >
              <span class="nav-pl-art"><Artwork item={pl} /></span>
              <span class="nav-pl-meta">
                <strong>{t(pl.title)}</strong>
                {#if pl.detail}<small>{t(pl.detail)}</small>{/if}
              </span>
            </button>
          {/each}
        </div>
      </div>
    {/if}
    <button class="settings-link" aria-haspopup="dialog" onclick={openSettings}><SlidersHorizontal size={20}/><span>{t('设置')}</span></button>
  </aside>

  <section class="content">
    <header class="topbar">
      <div class="nav-history-btns" role="group" aria-label={t('页面导航')}>
        <button class="icon nav-hist-btn" type="button" disabled={!canGoBack} onclick={goBack} title={t('后退')} aria-label={t('后退')}>
          <ChevronLeft size={18} />
        </button>
        <button class="icon nav-hist-btn" type="button" disabled={!canGoForward} onclick={goForward} title={t('前进')} aria-label={t('前进')}>
          <ChevronRight size={18} />
        </button>
      </div>
      <form class="search" aria-label="搜索音乐" onsubmit={(event) => {
        event.preventDefault();
        if (searchFocused && highlightedSuggestion >= 0 && suggestions[highlightedSuggestion])
          pickSuggestion(suggestions[highlightedSuggestion]);
        else void search();
      }}>
        <button class="search-icon icon" type="submit" aria-label="搜索" title={t('搜索')}><Search size={20}/></button>
        <input bind:this={searchInput} aria-label={t('搜索歌曲、艺人或歌单')} placeholder={t('搜索歌曲、艺人或歌单')} bind:value={query} maxlength="160"
          onfocus={() => searchFocused = true} onblur={() => searchFocused = false} oninput={() => searchFocused = true} onkeydown={navigateSuggestions} />
        {#if query}
          <button class="icon clear" type="button" aria-label="清空搜索" title={t('清空搜索')} onclick={() => { query = ''; searchInput?.focus(); }}><X size={17} /></button>
        {:else}<kbd>Ctrl K</kbd>{/if}
        {#if searchFocused && (suggestionItems.length || suggestions.length || matchedSearchHistory.length)}
          <ul class="suggestions rich-suggestions" aria-label="搜索联想">
            {#each suggestionItems.slice(0, 5) as item (`sug-${item.id}`)}
              <li>
                <button class="sug-entity" class:is-artist={item.kind === 'artist' || item.id.startsWith('UC')} type="button" onpointerdown={e => e.preventDefault()} onclick={() => handleSuggestionItem(item)}>
                  <span class="sug-art"><Artwork {item} /></span>
                  <span class="sug-meta">
                    <strong>{item.title}</strong>
                    <small>{item.detail}</small>
                  </span>
                </button>
              </li>
            {/each}
            {#if suggestionItems.length && (suggestions.length || matchedSearchHistory.length)}
              <li class="sug-divider" aria-hidden="true"></li>
            {/if}
            {#if query.trim()}
              {#each matchedSearchHistory as h (h)}
                <li class="sug-history-row">
                  <button class="sug-history-main" type="button" onpointerdown={e => e.preventDefault()} onclick={() => pickSuggestion(h)}><History size={15}/><span>{h}</span></button>
                  <button class="sug-del" type="button" aria-label={t('删除')} title={t('删除')} onpointerdown={e => e.preventDefault()} onclick={() => removeSearchHistory(h)}><X size={13}/></button>
                </li>
              {/each}
              {#each suggestions.slice(0, 6) as term, index}
                <li><button class:highlighted={highlightedSuggestion === index} type="button" onpointerdown={e => e.preventDefault()} onclick={() => pickSuggestion(term)}><Search size={15}/><span>{term}</span></button></li>
              {/each}
              <li class="sug-footer">
                <button type="button" onpointerdown={e => e.preventDefault()} onclick={() => void search()}>
                  <Search size={15}/><span>{t('所有符合')}「{query.trim()}」{t('的结果')}</span>
                </button>
              </li>
            {:else}
              <li class="sug-history-head">
                <span>{t('搜索历史')}</span>
                <button type="button" onpointerdown={e => e.preventDefault()} onclick={clearSearchHistory}>{t('清空')}</button>
              </li>
              {#each matchedSearchHistory as h (h)}
                <li class="sug-history-row">
                  <button class="sug-history-main" type="button" onpointerdown={e => e.preventDefault()} onclick={() => pickSuggestion(h)}><History size={15}/><span>{h}</span></button>
                  <button class="sug-del" type="button" aria-label={t('删除')} title={t('删除')} onpointerdown={e => e.preventDefault()} onclick={() => removeSearchHistory(h)}><X size={13}/></button>
                </li>
              {/each}
            {/if}
          </ul>
        {/if}
      </form>
      <div class="top-actions">
        {#if isOffline}
          <div class="offline-status-pill" role="status" aria-live="polite">
            <WifiOff size={14} />
            <span>{t(manualOfflineMode ? '离线模式' : '网络已断开')}</span>
            <button type="button" class="offline-pill-btn" onclick={() => openLibrary('offline')}>
              {t('已下载曲库')}
            </button>
            {#if manualOfflineMode}
              <button type="button" class="offline-pill-btn ghost" onclick={() => void setOfflineMode(false)}>
                {t('退出离线')}
              </button>
            {/if}
          </div>
        {:else if isWeakNetwork}
          <div class="weak-network-pill" role="status" aria-live="polite" title={t('当前网络较弱，已自动降低码率并暂停后台预加载以优先保障播放')}>
            <Wifi size={14} />
            <span>{t('弱网 · 已自动省流')}</span>
            <button type="button" class="offline-pill-btn" onclick={() => void setOfflineMode(true)}>
              {t('切离线模式')}
            </button>
            <button type="button" class="offline-pill-btn ghost" onclick={() => openLibrary('offline')}>
              {t('已下载曲库')}
            </button>
          </div>
        {/if}
        {#if guestMode || guestOneTimeLogin}
          <div class="guest-status-pill" role="status" aria-live="polite" title={t(guestOneTimeLogin ? '游客单次登录：将于午夜 12:00 自动退出登录并清理临时缓存' : '游客模式已开启：单次会话将于午夜 12:00 自动退出')}>
            <EyeOff size={14} />
            <span>{t(guestOneTimeLogin ? '游客单次登录 · 00:00 退出' : '游客模式 · 00:00 退出')}</span>
            <button type="button" class="offline-pill-btn ghost" onclick={() => setGuestMode(false)}>
              {t(guestOneTimeLogin ? '立即退出' : '退出游客')}
            </button>
          </div>
        {/if}
        <button class="account-button profile-pill" onclick={openAccount} title={t(guestOneTimeLogin ? '当前为游客单次登录（午夜 12:00 自动退出）' : guestMode ? '当前处于游客模式（点击管理账号或退出游客）' : 'YouTube Music 账号与同步')}>
          {#if guestMode && !guestOneTimeLogin}
            <EyeOff size={16}/>
          {:else if accountProfile.avatar}
            <span class="profile-mini-art"><img src={accountProfile.avatar} alt="" referrerpolicy="no-referrer" /></span>
          {:else}
            <UserRound size={16}/>
          {/if}
          <span>{guestMode && !guestOneTimeLogin ? t('游客模式') : (userAliasLabel || (/(?:打开头像菜单|開啟頭像選單|account menu|open avatar)/i.test(accountProfile.name) ? '' : accountProfile.name) || t(guestOneTimeLogin ? '游客账号' : '账号'))}</span>
          <ChevronDown size={14} />
        </button>

        <span class="top-divider" aria-hidden="true"></span>

        <div class="top-utility-wrap">
          <button
            class="icon util-btn"
            class:has-dot={guestMode}
            aria-pressed={guestMode}
            title={t(guestMode ? '退出游客模式' : '切换游客模式（不记录听歌与搜索历史）')}
            aria-label={t('游客模式')}
            onclick={() => setGuestMode(!guestMode)}
          >
            <EyeOff size={17} />
            {#if guestMode}<i class="util-dot active" aria-hidden="true"></i>{/if}
          </button>
          <button
            class="icon util-btn"
            class:has-dot={isOffline}
            aria-pressed={manualOfflineMode}
            title={t(manualOfflineMode ? '退出手动离线模式' : isOffline ? '当前网络已断开（点击切换手动离线模式）' : '切换离线模式')}
            aria-label={t('离线模式')}
            onclick={() => void setOfflineMode(!manualOfflineMode)}
          >
            {#if isOffline}<WifiOff size={17} />{:else}<Wifi size={17} />{/if}
            {#if isOffline}<i class="util-dot active" aria-hidden="true"></i>{/if}
          </button>

          <button class="icon util-btn" title={t('复制歌曲分享链接')} aria-label="复制歌曲分享链接" onclick={() => void copyShareLink()}>
            <Link2 size={17} />
          </button>

          <button
            class="icon util-btn"
            class:has-dot={ltState.role !== 'none'}
            aria-pressed={listenTogetherOpen}
            title={t(ltState.role === 'host' ? '共同收听（主持中）' : ltState.role === 'guest' ? '共同收听（已加入房间）' : '共同收听（与好友实时同步听歌）')}
            aria-label={t('共同收听')}
            onclick={() => { topMenu = ''; listenTogetherOpen = true; void ltRefresh(); }}
          >
            <Users size={17} />
            <i class="util-dot" class:active={ltState.role !== 'none'} aria-hidden="true"></i>
          </button>

          <div class="util-pop-anchor">
            <button
              class="icon util-btn"
              class:has-dot={!!phoneStatus?.name || !!remoteStatus?.connectedHost}
              aria-pressed={topMenu === 'remote'}
              title={t('设备连接与双向远程遥控')}
              aria-label="设备连接与远程遥控"
              onclick={() => {
                topMenu = topMenu === 'remote' ? '' : 'remote';
                if (topMenu === 'remote' && isTauri()) {
                  void discoverRemote();
                }
              }}
            >
              <Smartphone size={17} />
              {#if phoneStatus?.name || remoteStatus?.connectedHost}<i class="util-dot active" aria-hidden="true"></i>{/if}
            </button>
            {#if topMenu === 'remote'}
              <div class="top-popover" role="dialog" aria-label={t('设备遥控')}>
                <strong>{t('设备遥控 / 手机与电脑互联')}</strong>
                {#if remoteStatus?.connectedHost}
                  <small>{t('正在遥控：')}{remoteStatus.connectedHost.name} · {remoteStatus.snapshot?.title || t('空闲')}</small>
                  <div class="top-popover-actions">
                    <button class="pill" onclick={() => void transferToRemote()}>{t('电脑歌转手机')}</button>
                    <button class="pill" onclick={() => void transferToPc()}>{t('手机接力电脑')}</button>
                    <button class="pill" onclick={() => void disconnectRemote()}>{t('断开')}</button>
                  </div>
                {:else}
                  <small>{phoneStatus?.type === 'confirm' ? `${t('收到配对请求')}：${phoneStatus.name || t('远程设备')}（${t('请前往「设备页」输入 6 位数字验证')}）` : phoneStatus?.name ? `${t('已连接')}: ${phoneStatus.name}` : remoteStatus?.code ? `${t('请核对配对码')}: ${remoteStatus.code}` : phoneStatus?.code ? `${t('本机配对码')}: ${phoneStatus.code}` : t(phoneStatus?.message || '扫描附近手机或生成配对码让手机控制')}</small>
                  {#if discoveredDevices.length > 0}
                    <div class="top-popover-devices">
                      {#each discoveredDevices.slice(0, 4) as dev (dev.id)}
                        <button
                          class="pill"
                          disabled={remoteStatus?.busy || (!dev.paired && !dev.pairing)}
                          onclick={() => void connectRemote(dev)}
                        >
                          {dev.kind === 'phone' ? '📱' : '💻'} {dev.name} {t(dev.paired ? '连接' : dev.pairing ? '配对' : '(待授权)')}
                        </button>
                      {/each}
                    </div>
                  {/if}
                  <label style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding:6px 2px;font-size:12.5px;cursor:pointer">
                    <span>{t('启动时自动开启手机连接')}</span>
                    <input type="checkbox" role="switch" checked={autoStartPhone} onchange={e => void setAutoStartPhone(e.currentTarget.checked)} />
                  </label>
                  <div class="top-popover-actions">
                    <button class="pill" disabled={discoveringDevices} onclick={() => void discoverRemote()}>{t(discoveringDevices ? '扫描中…' : '扫描设备')}</button>
                    <button class="pill" onclick={() => void pairPhone()}>{t('生成配对码')}</button>
                    <button class="pill" onclick={() => { topMenu = ''; openSettings(); settingsSection = 'devices'; }}>{t('设备页')}</button>
                  </div>
                {/if}
              </div>
            {/if}
          </div>

          <div class="util-pop-anchor">
            <button
              class="icon util-btn"
              aria-pressed={topMenu === 'discord'}
              title={t(discordEnabled ? 'Discord 状态显示：已启用' : 'Discord 状态显示：未启用')}
              aria-label="Discord Rich Presence"
              onclick={() => (topMenu = topMenu === 'discord' ? '' : 'discord')}
            >
              <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <path d="M19.27 5.33C17.94 4.71 16.5 4.26 15 4a.09.09 0 0 0-.07.03c-.18.33-.39.76-.53 1.09a16.09 16.09 0 0 0-4.8 0c-.14-.34-.35-.76-.54-1.09-.01-.02-.04-.03-.07-.03-1.5.26-2.93.71-4.27 1.33-.01 0-.02.01-.03.02-2.72 4.07-3.47 8.03-3.1 11.95 0 .02.01.04.03.05 1.8 1.32 3.53 2.12 5.24 2.65.03.01.06 0 .07-.02.4-.55.76-1.13 1.07-1.74.02-.04 0-.08-.04-.09-.57-.22-1.11-.48-1.64-.78-.04-.02-.04-.08-.01-.11.11-.08.22-.17.33-.25.02-.02.05-.02.07-.01 3.44 1.57 7.15 1.57 10.55 0 .02-.01.05-.01.07.01.11.09.22.17.33.26.04.03.04.09-.01.11-.52.31-1.07.56-1.64.78-.04.01-.05.06-.04.09.32.61.68 1.19 1.07 1.74.03.01.06.02.09.01 1.72-.53 3.45-1.33 5.25-2.65.02-.01.03-.03.03-.05.44-4.53-.73-8.46-3.1-11.95-.01-.01-.02-.02-.04-.02ZM8.52 14.91c-1.03 0-1.89-.95-1.89-2.12s.84-2.12 1.89-2.12c1.06 0 1.9.96 1.89 2.12 0 1.17-.84 2.12-1.89 2.12Zm6.97 0c-1.03 0-1.89-.95-1.89-2.12s.84-2.12 1.89-2.12c1.06 0 1.9.96 1.89 2.12 0 1.17-.83 2.12-1.89 2.12Z"/>
              </svg>
              <i class="util-dot" class:active={discordEnabled} aria-hidden="true"></i>
            </button>
            {#if topMenu === 'discord'}
              <div class="top-popover" role="dialog" aria-label="Discord Rich Presence">
                <strong>{t('Discord 状态同步')}</strong>
                <small>{t(discordEnabled ? '正在向 Discord 广播当前播放曲目' : '当前已关闭 Discord 状态广播')}</small>
                <div class="top-popover-actions">
                  <button class="pill" disabled={discordBusy} onclick={() => void setDiscord(!discordEnabled)}>
                    {t(discordEnabled ? '关闭广播' : '立即开启')}
                  </button>
                  <button class="pill" onclick={() => { topMenu = ''; openSettings(); settingsSection = 'discord'; }}>{t('详细设置')}</button>
                </div>
              </div>
            {/if}
          </div>

          <button
            class="icon util-btn"
            class:has-dot={syncConnected}
            title={t(syncConnected ? 'Last.fm / ListenBrainz 听歌记录已连接' : '连接 Last.fm / ListenBrainz 听歌同步')}
            aria-label={t('听歌记录同步')}
            onclick={() => { openSettings(); settingsSection = 'history'; }}
          >
            <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
              <path d="M18.178 8c5.096 0 5.096 8 0 8-5.095 0-7.133-8-12.739-8-4.585 0-4.585 8 0 8 5.606 0 7.644-8 12.74-8z"/>
            </svg>
            {#if syncConnected}<i class="util-dot active" aria-hidden="true"></i>{/if}
          </button>

          <button
            class="icon util-btn"
            class:has-dot={overlayEnabled}
            aria-pressed={overlayEnabled}
            title={t(overlayEnabled ? '关闭桌面悬浮歌词 (Ctrl+Alt+L) · 右键解锁调节样式' : '开启桌面悬浮歌词 (Ctrl+Alt+L) · 右键解锁调节样式')}
            aria-label={t('桌面悬浮歌词')}
            onclick={() => void toggleDesktopLyrics()}
            oncontextmenu={e => { e.preventDefault(); void toggleDesktopLyricsEdit(); }}
          >
            <Captions size={17} />
            <i class="util-dot" class:active={overlayEnabled} aria-hidden="true"></i>
          </button>

          <button
            class="icon util-btn"
            class:has-dot={nowWidgetEnabled}
            aria-pressed={nowWidgetEnabled}
            title={t(nowWidgetEnabled ? '关闭悬浮当前页面 (Ctrl+Alt+W) · 右键或 Ctrl+Alt+Shift+W 开启设置' : '点击即启动悬浮当前页面 (Ctrl+Alt+W) · 右键或 Ctrl+Alt+Shift+W 开启设置')}
            aria-label={t('悬浮当前页面')}
            onclick={() => void toggleNowWidget()}
            oncontextmenu={e => { e.preventDefault(); void toggleNowWidgetEdit(); }}
          >
            <PanelTop size={17} />
            <i class="util-dot" class:active={nowWidgetEnabled} aria-hidden="true"></i>
          </button>

          <button
            class="icon util-btn"
            aria-pressed={view === 'now'}
            disabled={!current && !pending}
            title={t('正在播放 / 封面沉浸视图')}
            aria-label="正在播放视图"
            onclick={toggleNow}
          >
            <Video size={17} />
          </button>

          <button
            class="icon util-btn"
            aria-pressed={miniMode}
            title={t(miniMode ? '退出迷你置顶播放器' : '迷你置顶播放器 (PiP)')}
            aria-label={t('迷你置顶播放器')}
            onclick={() => void toggleMiniMode()}
          >
            <PictureInPicture2 size={17} />
          </button>
        </div>

        <button class="icon" title={t('设置')} aria-label={t('设置')} aria-haspopup="dialog" onclick={openSettings}><SlidersHorizontal size={20}/></button>
      </div>
    </header>

    <div
      class="workspace"
      class:has-panel={panelOpen}
      class:is-now={view === 'now'}
      class:classic-player={view==='now' && appearance.classicPlayer}
      style:--panel-width={panelOpen ? `${sidebarWidth}px` : null}
    >
      <section class="library" aria-label="音乐浏览">
        {#if accountOpened}<div class="home-pane" hidden={view !== 'account'}>{#await import('./Account.svelte') then { default: Account }}<Account {accountProfile} {isOffline} {accountSignedIn} {accountExpired} {guestMode} {guestOneTimeLogin} onToggleGuest={(next, goHomeAfter) => setGuestMode(next, Boolean(goHomeAfter))} onGuestLogin={startGuestOneTimeLogin} translate={t} onprofile={p => (accountProfile = p)} onlibrary={(rows,embedded) => { if (embedded) goHome(); homeComponent?.libraryChanged(rows,embedded); loadSidebarPlaylists(); }} onplay={playOnline} onqueue={queueSongs}/>{/await}</div>{/if}
        <div class="home-pane" hidden={view !== 'home'}><Home bind:this={homeComponent} guestMode={guestMode && !guestOneTimeLogin} {accountProfile} {blocked} history={guestMode ? [] : history} favorites={guestMode ? [] : favorites} {downloads} {busy} {downloading} {isOffline} {isWeakNetwork} {downloadedIds} batchProgress={offlineBatch} onCancelDownload={cancelOfflineDownload} onOpenOfflineLibrary={() => openLibrary('offline')} current={currentSongId} jump={appearance.jumpToPlaying} translate={t} onplay={playOnline} onqueue={queueSongs} ondownload={downloadCollection} onfavorite={toggleFavorite} onhistory={() => openLibrary('history')} onopenartist={openArtistPage} onnavchange={recordNav} onback={goBackFromHomeDetail}/></div>
        {#if view === 'explore'}
          {#await import('./ExploreView.svelte') then { default: ExploreView }}
          <ExploreView
            {busy}
            translate={t}
            onplay={playOnline}
            onopenartist={openArtistPage}
            onopencollection={item => { goHome(); homeComponent?.openCollection(item); }}
          />
          {/await}
        {:else if view === 'recap'}
          {#await import('./RecapView.svelte') then { default: RecapView }}
          <RecapView
            translate={t}
            onplay={playOnline}
            onqueue={queueSongs}
          />
          {/await}
        {:else if view === 'music-library'}
          {#await import('./MusicLibrary.svelte') then { default: MusicLibrary }}
          <MusicLibrary {history} {favorites} {downloads} {busy} {downloading} {smart} {smartMaxTracks} {smartRunning} onRunSmartNow={() => void saveFrequentlyPlayed(true)} {isOffline} {isWeakNetwork} {downloadedIds} batchProgress={offlineBatch} onCancelDownload={cancelOfflineDownload} currentSong={playback.currentSong} jump={appearance.jumpToPlaying} bind:tab={libraryTab} bind:localId={libraryLocalId} bind:selection={librarySelection} translate={t}
            onsmart={setSmart} onplay={playOnline} onlocal={playLocal} onaccount={openAccount} onqueue={queueSongs} ondownload={downloadCollection} onfavorite={toggleFavorite} onopenartist={openArtistPage} onback={goBackFromLibraryDetail}/>
          {/await}
        {:else if view === 'artist' && activeArtist}
          {#await import('./ArtistView.svelte') then { default: ArtistView }}
          <ArtistView
            artistTarget={activeArtist}
            currentSongId={currentSongId}
            {busy}
            {favoriteIds}
            {downloadedIds}
            libraryTracks={libraryTracksForArtist}
            onBack={goBackFromArtist}
            onOpenArtist={openArtistPage}
            onOpenCollection={openCollectionFromArtist}
            onPlaySong={song => playOnline(song)}
            onQueueSongs={queueSongs}
            onToggleFavorite={song => toggleFavorite(song)}
            onBlockArtist={artist => { handleContextBlockArtist(artist); goBackFromArtist(); }}
          />
          {/await}
        {:else if view === 'now'}
          <div class="heading">
            <button class="back-button" onclick={closeNow}>{#if theater}<Minimize2 size={17}/>{:else}<ChevronLeft size={20}/>{/if} {t(theater ? '退出剧院' : '返回')}</button>
            {#if theater && appearance.theaterClock && appearance.clockSide==='left'}<time class="theater-clock left">{theaterTime}</time>{/if}
            <h1>{t('正在播放')}</h1>
            <div class="now-head-actions">
              {#if currentSongId}
                <button class="pill" onclick={() => { immersiveStartKaraoke = true; immersiveOpen = true; }} disabled={!current} title={t('打开原唱音高图 + 麦克风降噪实时打分')}><MicVocal size={15}/> {t('K歌音准评分')}</button>
              {/if}
              <button class="pill" onclick={() => { immersiveStartKaraoke = false; immersiveOpen = true; }} disabled={!current} title={t('全屏流体频谱沉浸模式')}><Sparkles size={15}/> {t('流体频谱')}</button>
              {#if !theater}
                <button class="pill" onclick={() => setTheater(true)} title={t('剧院模式 · F11')}><Maximize2 size={16}/> {t('剧院模式')}</button>
              {/if}
            </div>
            {#if theater && appearance.theaterClock && appearance.clockSide==='right'}<time class="theater-clock">{theaterTime}</time>{/if}
          </div>
          <div class="album">
            <div class="album-art-wrap">
              {#if appearance.ambientGlow && shownSong}
                {#key shownSong.id}
                  <div class="album-ambient" class:breathing={playback.playing} aria-hidden="true">
                    <Artwork item={shownSong} />
                  </div>
                {/key}
              {/if}
              {#key shownSong?.id ?? current}
                <div class="album-art track-enter-art" use:contextTrigger={() => shownSong ? (coords => showTrackContextMenu(coords, shownSong)) : null}><Artwork item={shownSong} alt="当前歌曲封面" eager /></div>
              {/key}
            </div>
            {#if !appearance.classicPlayer}
              {#if appearance.coverLyric && lyricIndex>=0 && lyricVersion?.synced && lyricVersion.lines[lyricIndex]}
                {@const line=lyricVersion.lines[lyricIndex]}
                {@const coverHasWords = hasValidWords(line.text, line.words)}
                <button class="cover-lyric" onclick={()=>{panel='lyrics';if(!appearance.tabbedPlayer&&!theater){sideLyrics=true;sideQueue=false;}}}>
                  <span class:lyric-sweep={coverHasWords} style:--sweep={coverHasWords ? lyricFill(lyricIndex, line.words) : undefined}>{line.text}</span>
                  {#if (lyricSettings.romanization || appearance.coverLyricRomanized) && line.romanization}
                    {@const romHasWords = Boolean(line.romanizationWords && line.romanizationWords.length >= 2)}
                    <small class="lyric-secondary" class:lyric-sweep={romHasWords} style:--sweep={romHasWords ? lyricFill(lyricIndex, line.romanizationWords) : undefined}>{line.romanization}</small>
                  {/if}
                </button>
              {/if}
              {#key shownSong?.id ?? current}
                <div class="track-enter-meta">
                  <h2>{shownSong?.title ?? (current || t('未在播放'))}</h2>
                  {#if shownSong?.detail}
                    <p>
                      <button
                        class="artist-link-inline"
                        title={t('打开歌手页面')}
                        onclick={() => openArtistPage(shownSong.detail, false, /^[\w-]{11}$/.test(shownSong.id) ? shownSong.id : undefined)}
                      >{shownSong.detail}</button>
                    </p>
                  {:else}
                    <p></p>
                  {/if}
                </div>
              {/key}
            {/if}
            {#if playback.currentSong && !pending}
              {@const song = playback.currentSong}
              <div class="song-actions">
                <button class="pill" onclick={openRadio}><Radio size={16}/> {t('相似歌曲')}</button>
                <button class="pill" aria-pressed={favoriteIds.has(song.id)} onclick={() => toggleFavorite(song)}><Heart size={16} fill={favoriteIds.has(song.id) ? 'currentColor' : 'none'}/> {t('收藏')}</button>
                <button class="pill" onclick={downloadCurrent} disabled={downloading || downloads.some(song => song.id === playback.currentSong?.id)}>
                  <Download size={16}/> {t(downloading ? '正在下载' : downloads.some(song => song.id === playback.currentSong?.id) ? '已下载' : '下载歌曲')}
                </button>
                <button class="pill" onclick={() => (lyricsManagerOpen = true)}><Search size={15}/> {t('管理歌词')}</button>
                {#if currentSongId}
                  <button
                    class="pill"
                    aria-pressed={aiKaraokeActive}
                    disabled={busy || aiKaraokeBusy}
                    onclick={() => void toggleAiKaraoke()}
                    title={t('使用本地 ONNX 模型离线分离人声并切换为 AI 伴奏')}
                  >
                    {aiKaraokeBusy ? t('分离中…') : t('AI 伴奏')}
                  </button>
                {/if}
                {#if /^[\w-]{11}$/.test(song.id) && isTauri()}
                  <button class="pill" onclick={() => void invoke('open_ytm_web_player', { videoId: song.id })} title={t('打开已登录的 YouTube Music 官网观看 MV 或点赞')}>
                    <ExternalLink size={15}/> {t('官网 MV / 点赞')}
                  </button>
                {/if}
              </div>
            {/if}
            {#if current && !pending}
              <div class="quality-wrap">
                <button
                  class="quality-pill"
                  aria-expanded={qualityDetailsOpen}
                  onclick={() => (qualityDetailsOpen = !qualityDetailsOpen)}
                >
                  <i class="quality-dot" class:hq={(audioQuality?.bitrate ?? 0) >= 128000}></i>
                  <strong>
                    {#if audioQuality}
                      {audioQuality.codec} · {audioQuality.bitrate ? `${Math.round(audioQuality.bitrate / 1000)} kbps` : t('未知码率')}{audioQuality.sampleRate ? ` · ${(audioQuality.sampleRate / 1000).toFixed(1)} kHz` : ''}
                    {:else}
                      {t(audioTransport || '音频参数识别中')}
                    {/if}
                  </strong>
                  <Info size={14} />
                </button>
                {#if qualityDetailsOpen}
                  <div class="quality-card" role="region" aria-label={t('音轨详细参数')}>
                    <dl class="quality-dl">
                      {#if audioQuality}
                        <div><dt>{t('编码格式')}</dt><dd>{audioQuality.codec}</dd></div>
                        <div><dt>{t('容器封装')}</dt><dd>{audioQuality.container}</dd></div>
                        <div><dt>{t(audioQuality.averageBitrate ? '平均码率' : '标称码率')}</dt><dd>{audioQuality.bitrate ? `${Math.round(audioQuality.bitrate / 1000)} kbps` : t('未知')}</dd></div>
                        <div><dt>{t('采样率')}</dt><dd>{audioQuality.sampleRate ? `${audioQuality.sampleRate} Hz` : t('未知')}</dd></div>
                        <div><dt>{t('声道 / 档位')}</dt><dd>{audioQuality.channels ? t(`${audioQuality.channels} 声道`) : t('立体声')} · {audioQuality.quality}</dd></div>
                        <div><dt>{t('流标识 (itag)')}</dt><dd>{audioQuality.itag || '—'}</dd></div>
                      {/if}
                      <div><dt>{t('传输引擎')}</dt><dd>{t(audioTransport || '默认引擎')}</dd></div>
                    </dl>
                  </div>
                {/if}
              </div>
            {/if}
            {#if pending}<p role="status">{t('正在准备音频…')}</p>
            {:else if selected}<button class="primary" onclick={() => selected && playOnline(selected)}>{t('重新播放')}</button>{/if}
          </div>
        {:else if view === 'search'}
          <div class="search-pane">
          <div class="heading search-head">
            <h1>{submitted || t('搜索')}</h1>
            {#if submitted}
              <div class="search-scope-row" role="tablist" aria-label="搜索范围">
                {#each [
                  ['online', 'YouTube Music'],
                  ['offline', '离线与本地'],
                  ['library', '收藏与历史'],
                ] as [scopeId, scopeLabel] (scopeId)}
                  <button
                    role="tab"
                    aria-selected={searchScope === scopeId}
                    class="pill scope-pill"
                    class:active={searchScope === scopeId}
                    onclick={() => {
                      searchScope = scopeId as SearchScope;
                      if (scopeId === 'online' && !results.length && !searchCategories.artist.length && !searchCategories.album.length && !searching) {
                        void search();
                      }
                    }}
                  >
                    {t(scopeLabel)}
                  </button>
                {/each}
              </div>
              {#if searchScope === 'online'}
                <div class="search-filter-pills" role="tablist" aria-label="搜索分类">
                  {#each [
                    ['all', '全部'],
                    ['song', '歌曲'],
                    ['video', '影片'],
                    ['album', '专辑'],
                    ['artist', '演出者'],
                    ['playlist', '播放清单'],
                    ['podcast', '播客'],
                  ] as [tabId, tabLabel] (tabId)}
                    <button
                      role="tab"
                      aria-selected={searchTab === tabId}
                      class="pill"
                      class:active={searchTab === tabId}
                      onclick={() => void selectSearchTab(tabId as SearchTab)}
                    >
                      {t(tabLabel)}
                    </button>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>
          {#if submitted && searchScope === 'online' && searchDidYouMean && searchDidYouMean.toLowerCase() !== submitted.toLowerCase()}
            <div class="search-dym-bar">
              <span>{t('你是不是要找：')}</span>
              <button class="link-btn" onclick={() => { query = searchDidYouMean; void search(); }}>「{searchDidYouMean}」</button>
            </div>
          {/if}
          {#if submitted && searchScope !== 'online'}
            {@const localList = searchScope === 'offline' ? localOfflineMatches : localLibraryMatches}
            {#if !localList.length}
              <p class="hint">{t(searchScope === 'offline' ? '离线下载中没有匹配的歌曲。' : '收藏与播放历史中没有匹配的歌曲。')}</p>
            {:else}
              <ol class="tracks">
                {#each localList as song, idx (`local-${searchScope}-${song.id}-${idx}`)}
                  {@const isDownloaded = downloadedIds.has(song.id)}
                  <li class="search-track" class:offline-unavailable={isOffline && !isDownloaded}>
                    <button use:contextTrigger={() => coords => showTrackContextMenu(coords, song)} disabled={busy} onclick={() => playOnline(song)}><span class="thumb"><Artwork item={song}/></span><span class="track-name"><strong>{song.title}{#if isDownloaded}<span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>{/if}</strong><small>{song.detail}</small></span><Play size={16} /></button>
                    <button class="icon" title={t('接下来播放')} disabled={busy} onclick={() => queueSongs([song],'next')}><ListMusic size={17}/></button>
                    <button class="icon" title={t('收藏')} aria-pressed={favoriteIds.has(song.id)} onclick={() => toggleFavorite(song)}><Heart size={17} fill={favoriteIds.has(song.id) ? 'currentColor' : 'none'}/></button>
                  </li>
                {/each}
              </ol>
            {/if}
          {:else if searching}<p class="hint" role="status">{t('正在搜索…')}</p>
          {:else if searchError}<div class="hint" role="alert">{searchError} <button class="pill" onclick={() => void search()}>{t('重试')}</button></div>
          {:else if !submitted}
            <div class="search-browse">
              {#if searchMoodShelves.length}
                {#each searchMoodShelves as shelf, sIdx (`sm-${sIdx}-${shelf.title}`)}
                  <section class="search-browse-sec">
                    <h3>{t(shelf.title)}</h3>
                    {#if sIdx === 0}
                      <div class="search-featured-grid">
                        {#each shelf.items.slice(0, 6) as card (card.id)}
                          <button class="search-feat-card has-art" onclick={() => { query = card.title; void search(); }}>
                            <span class="feat-art"><Artwork item={card} /></span>
                            <span class="feat-scrim"></span>
                            <strong>{card.title}</strong>
                          </button>
                        {/each}
                      </div>
                    {:else}
                      <div class="search-chip-grid">
                        {#each shelf.items as chip (chip.id)}
                          <button class="search-cat-pill" onclick={() => { query = chip.title; void search(); }}>
                            <span class="cat-art"><Artwork item={chip} /></span>
                            <span>{chip.title}</span>
                          </button>
                        {/each}
                      </div>
                    {/if}
                  </section>
                {/each}
              {:else}
              <section class="search-browse-sec">
                <h3>{t('为你推荐')}</h3>
                <div class="search-featured-grid">
                  {#each [
                    { label: '日本流行音乐', q: 'J-Pop hits', color: '#e95789' },
                    { label: '动漫与游戏音乐', q: 'anime ost game music', color: '#8b5cf6' },
                    { label: '忧郁', q: 'sad emotional ballads', color: '#3b82f6' },
                    { label: 'Blues', q: 'blues instrumental chill', color: '#0ea5e9' },
                    { label: '舒眠', q: 'sleep peaceful ambient', color: '#14b8a6' },
                    { label: '浪漫爱情', q: 'romantic love songs', color: '#ec4899' },
                  ] as card (card.label)}
                    <button class="search-feat-card" style:--card-accent={card.color} onclick={() => { query = card.q; void search(); }}>
                      <span class="feat-badge"></span>
                      <strong>{t(card.label)}</strong>
                    </button>
                  {/each}
                </div>
              </section>

              <section class="search-browse-sec">
                <h3>{t('情境和场景')}</h3>
                <div class="search-chip-grid">
                  {#each [
                    { label: '放松心情', q: 'chill relaxing acoustic', color: '#38bdf8' },
                    { label: '派对', q: 'party dance club hits', color: '#f43f5e' },
                    { label: '浪漫爱情', q: 'romantic love songs', color: '#ec4899' },
                    { label: '健身', q: 'workout gym motivation', color: '#f97316' },
                    { label: '专注', q: 'focus study instrumental lofi', color: '#22c55e' },
                    { label: '通勤', q: 'commute driving pop mix', color: '#eab308' },
                    { label: '悲伤', q: 'sad acoustic ballads', color: '#6366f1' },
                    { label: '提神醒脑', q: 'energize upbeat hits', color: '#ef4444' },
                    { label: '好眠', q: 'sleep ambient piano', color: '#14b8a6' },
                    { label: '轻松愉快', q: 'feel good happy pop', color: '#84cc16' },
                    { label: 'Gaming', q: 'gaming electronic synthwave', color: '#a855f7' },
                  ] as chip (chip.label)}
                    <button class="search-cat-pill" style:--pill-accent={chip.color} onclick={() => { query = chip.q; void search(); }}>
                      <span class="cat-swatch"></span>
                      <span>{t(chip.label)}</span>
                    </button>
                  {/each}
                </div>
              </section>

              <section class="search-browse-sec">
                <h3>{t('类型')}</h3>
                <div class="search-chip-grid">
                  {#each [
                    { label: '日本流行音乐', q: 'J-Pop', color: '#e95789' },
                    { label: '古典音乐', q: 'classical orchestra piano', color: '#d97706' },
                    { label: '动漫与游戏音乐', q: 'anime game soundtrack', color: '#7c3aed' },
                    { label: '华语流行', q: 'Mandopop C-Pop hits', color: '#ef4444' },
                    { label: '韩语流行 / K-Pop', q: 'K-Pop hits', color: '#ec4899' },
                    { label: '摇滚与金属', q: 'rock alternative metal', color: '#dc2626' },
                    { label: '民谣与原声', q: 'folk acoustic indie', color: '#16a34a' },
                    { label: '电子舞曲', q: 'EDM electronic dance', color: '#06b6d4' },
                    { label: '爵士乐', q: 'jazz lounge instrumental', color: '#ca8a04' },
                    { label: '独立与另类音乐', q: 'indie alternative', color: '#4f46e5' },
                    { label: '节奏蓝调 / R&B', q: 'R&B soul chill', color: '#9333ea' },
                    { label: 'Malaysian', q: 'Malaysian pop hits', color: '#0d9488' },
                  ] as genre (genre.label)}
                    <button class="search-cat-pill" style:--pill-accent={genre.color} onclick={() => { query = genre.q; void search(); }}>
                      <span class="cat-swatch"></span>
                      <span>{t(genre.label)}</span>
                    </button>
                  {/each}
                </div>
              </section>
              {/if}
            </div>
          {:else if searchTab === 'all'}
            {@const topEntity = searchTopResult ?? allowedResults[0] ?? searchCategories.artist[0] ?? searchCategories.album[0]}
            {#if !topEntity && !allowedResults.length && !searchCategories.album.length && !searchCategories.artist.length && !searchCategories.video.length && !searchCategories.playlist.length && !searchCategories.podcast.length}
              <p class="hint">{t('找不到匹配的内容。')}</p>
            {:else}
              <div class="search-all-layout">
                {#if topEntity}
                  <div class="search-top-grid">
                    <section class="search-top-result">
                      <h3>{t('最佳结果')}</h3>
                      <button class="top-result-card" onclick={() => handleSuggestionItem(topEntity)}>
                        <div class="top-result-art" class:round={topEntity.kind === 'artist' || topEntity.id.startsWith('UC')}><Artwork item={topEntity} /></div>
                        <div class="top-result-meta">
                          <strong>{topEntity.title}</strong>
                          <small>{topEntity.detail}</small>
                        </div>
                        <span class="top-result-play"><Play size={18} fill="currentColor" /></span>
                      </button>
                    </section>
                    {#if allowedResults.length}
                      <section class="search-top-songs">
                        <div class="search-sec-head">
                          <h3>{t('歌曲')}</h3>
                          <button class="link-btn" onclick={() => void selectSearchTab('song')}>{t('查看全部')} ›</button>
                        </div>
                        <ol class="tracks">
                          {#each allowedResults.slice(0, 4) as song (song.id)}
                            <li class="search-track">
                              <button use:prefetchSong={song.id} use:contextTrigger={() => coords => showTrackContextMenu(coords, song)} disabled={busy} onclick={() => playOnline(song)}><span class="thumb"><Artwork item={song}/></span><span class="track-name"><strong>{song.title}</strong><small>{song.detail}</small></span><Play size={15} /></button>
                              <button class="icon" title={t('收藏')} aria-pressed={favoriteIds.has(song.id)} onclick={() => toggleFavorite(song)}><Heart size={16} fill={favoriteIds.has(song.id) ? 'currentColor' : 'none'}/></button>
                            </li>
                          {/each}
                        </ol>
                      </section>
                    {/if}
                  </div>
                {/if}

                {#if searchCategories.album.length}
                  <section class="search-sec">
                    <div class="search-sec-head"><h3>{t('专辑')}</h3><button class="link-btn" onclick={() => void selectSearchTab('album')}>{t('查看全部')} ›</button></div>
                    <div class="search-card-grid">
                      {#each searchCategories.album.slice(0, 6) as item, i (`alb-${item.id}-${i}`)}
                        <button class="search-grid-card" onclick={() => handleSuggestionItem(item)}>
                          <div class="search-grid-art"><Artwork {item} /></div>
                          <strong>{item.title}</strong>
                          <small>{item.detail}</small>
                        </button>
                      {/each}
                    </div>
                  </section>
                {/if}

                {#if searchCategories.artist.length}
                  <section class="search-sec">
                    <div class="search-sec-head"><h3>{t('演出者')}</h3><button class="link-btn" onclick={() => void selectSearchTab('artist')}>{t('查看全部')} ›</button></div>
                    <div class="search-card-grid">
                      {#each searchCategories.artist.slice(0, 6) as item, i (`art-${item.id}-${i}`)}
                        <button class="search-grid-card is-artist" onclick={() => handleSuggestionItem(item)}>
                          <div class="search-grid-art round"><Artwork {item} /></div>
                          <strong>{item.title}</strong>
                          <small>{item.detail}</small>
                        </button>
                      {/each}
                    </div>
                  </section>
                {/if}

                {#if searchCategories.video.length}
                  <section class="search-sec">
                    <div class="search-sec-head"><h3>{t('影片')}</h3><button class="link-btn" onclick={() => void selectSearchTab('video')}>{t('查看全部')} ›</button></div>
                    <ol class="tracks">
                      {#each searchCategories.video.slice(0, 4) as song, i (`vid-${song.id}-${i}`)}
                        <li class="search-track">
                          <button use:prefetchSong={song.id} disabled={busy} onclick={() => playOnline(song)}><span class="thumb"><Artwork item={song}/></span><span class="track-name"><strong>{song.title}</strong><small>{song.detail}</small></span><Play size={15} /></button>
                        </li>
                      {/each}
                    </ol>
                  </section>
                {/if}

                {#if searchCategories.playlist.length}
                  <section class="search-sec">
                    <div class="search-sec-head"><h3>{t('播放清单')}</h3><button class="link-btn" onclick={() => void selectSearchTab('playlist')}>{t('查看全部')} ›</button></div>
                    <div class="search-card-grid">
                      {#each searchCategories.playlist.slice(0, 6) as item, i (`pl-${item.id}-${i}`)}
                        <button class="search-grid-card" onclick={() => handleSuggestionItem(item)}>
                          <div class="search-grid-art"><Artwork {item} /></div>
                          <strong>{item.title}</strong>
                          <small>{item.detail}</small>
                        </button>
                      {/each}
                    </div>
                  </section>
                {/if}

                {#if searchCategories.podcast.length}
                  <section class="search-sec">
                    <div class="search-sec-head"><h3>{t('播客')}</h3><button class="link-btn" onclick={() => void selectSearchTab('podcast')}>{t('查看全部')} ›</button></div>
                    <div class="search-card-grid">
                      {#each searchCategories.podcast.slice(0, 6) as item, i (`pod-${item.id}-${i}`)}
                        <button class="search-grid-card" onclick={() => handleSuggestionItem(item)}>
                          <div class="search-grid-art"><Artwork {item} /></div>
                          <strong>{item.title}</strong>
                          <small>{item.detail}</small>
                        </button>
                      {/each}
                    </div>
                  </section>
                {/if}
              </div>
            {/if}
          {:else if searchTab === 'song' || searchTab === 'video'}
            {@const listRows = searchTab === 'song' ? allowedResults : searchCategories.video}
            {#if !listRows.length && searchLoadingMore}
              <p class="hint" role="status">{t('正在加载…')}</p>
            {:else if !listRows.length}
              <p class="hint">{t(searchTab === 'song' ? '找不到匹配的歌曲。' : '找不到匹配的影片。')}</p>
            {:else}
              <ol class="tracks">{#each listRows as song, idx (`${searchTab}-${song.id}-${idx}`)}
                {@const isDownloaded = downloadedIds.has(song.id)}
                <li class="search-track" class:offline-unavailable={isOffline && !isDownloaded}>
                  <button use:prefetchSong={isOffline || isWeakNetwork ? null : song.id} use:contextTrigger={() => coords => showTrackContextMenu(coords, song)} disabled={busy} onclick={() => playOnline(song)}><span class="thumb"><Artwork item={song}/></span><span class="track-name"><strong>{song.title}{#if isDownloaded}<span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>{/if}</strong>{#if song.detail}<small class="artist-link" role="button" tabindex="0" onclick={e => { e.stopPropagation(); openArtistPage(song.detail, false, /^[\w-]{11}$/.test(song.id) ? song.id : undefined); }} onkeydown={e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); openArtistPage(song.detail, false, /^[\w-]{11}$/.test(song.id) ? song.id : undefined); } }}>{song.detail}</small>{:else}<small></small>{/if}</span><Play size={16} /></button>
                  <button class="icon" title={t('接下来播放')} aria-label={'接下来播放 ' + song.title} disabled={busy} onclick={() => queueSongs([song],'next')}><ListMusic size={17}/></button>
                  <button class="icon" title={t('收藏')} aria-label={'收藏 ' + song.title} aria-pressed={favoriteIds.has(song.id)} onclick={() => toggleFavorite(song)}><Heart size={17} fill={favoriteIds.has(song.id) ? 'currentColor' : 'none'}/></button>
                </li>
              {/each}</ol>
              {#if searchContinuations[searchTab]}
                <div class="search-more-row" use:autoLoadMore>
                  <button class="pill" disabled={searchLoadingMore} onclick={() => void loadMoreSearch()}>{searchLoadingMore ? t('正在加载…') : t('加载更多结果')}</button>
                </div>
              {/if}
            {/if}
          {:else}
            {@const gridRows = searchCategories[searchTab]}
            {#if !gridRows.length && searchLoadingMore}
              <p class="hint" role="status">{t('正在加载…')}</p>
            {:else if !gridRows.length}
              <p class="hint">{t('找不到匹配的结果。')}</p>
            {:else}
              <div class="search-card-grid">
                {#each gridRows as item, i (`${searchTab}-${item.id}-${i}`)}
                  <button class="search-grid-card" class:is-artist={searchTab === 'artist'} onclick={() => handleSuggestionItem(item)}>
                    <div class="search-grid-art" class:round={searchTab === 'artist'}><Artwork {item} /></div>
                    <strong>{item.title}</strong>
                    <small>{item.detail}</small>
                  </button>
                {/each}
              </div>
              {#if searchContinuations[searchTab]}
                <div class="search-more-row" use:autoLoadMore>
                  <button class="pill" disabled={searchLoadingMore} onclick={() => void loadMoreSearch()}>{searchLoadingMore ? t('正在加载…') : t('加载更多结果')}</button>
                </div>
              {/if}
            {/if}
          {/if}
          </div>
        {/if}
      </section>

      {#if panelOpen}
        <button
          id="sidebar-resizer"
          type="button"
          class="sidebar-resizer"
          class:dragging={sidebarDragging}
          role="slider"
          aria-orientation="vertical"
          aria-label="拖拽调整右侧栏宽度（可用左右方向键微调）"
          aria-valuemin={320}
          aria-valuemax={800}
          aria-valuenow={sidebarWidth}
          onpointerdown={onResizerPointerDown}
          onkeydown={onResizerKeyDown}
        ></button>
        <section class="details" aria-label="播放详情">
          <div class="detail-header">
            <div class="segments" role="group" aria-label="播放详情">
              {#if (view==='now' && (appearance.tabbedPlayer || theater)) || panel==='queue'}<button aria-pressed={panel === 'queue'} onclick={() => panel = 'queue'}><ListMusic size={17} /> {t('队列')}</button>{/if}
              {#if (view==='now' && (appearance.tabbedPlayer || theater)) || panel==='lyrics'}<button aria-pressed={panel === 'lyrics'} onclick={() => panel = 'lyrics'}><Music2 size={16} /> {t('歌词')}</button>{/if}
              {#if (view==='now' && (appearance.tabbedPlayer || theater)) || panel==='comments'}<button aria-pressed={panel === 'comments'} onclick={() => panel = 'comments'}><MessageSquareText size={16} /> {t('留言')}</button>{/if}
            </div>
            {#if panel === 'queue' && playback.queue.length && !(ltState.role === 'guest' && ltState.connectionState === 'connected' && ltState.queue.length)}
              <button class="pill" aria-pressed={queueEditing} onclick={() => queueEditing = !queueEditing}>{queueEditing ? t('完成') : t('整理')}</button>
            {/if}
            {#if panel === 'comments' && currentSongId}
              <div class="comment-sort">
                <button class="pill" class:active-sort={commentSort==='top'} onclick={() => commentSort='top'}>{t('最相关')}</button>
                <button class="pill" class:active-sort={commentSort==='newest'} onclick={() => commentSort='newest'}>{t('最新')}</button>
              </div>
            {/if}
            {#if view !== 'now' || (!appearance.tabbedPlayer && !theater)}<button class="icon" aria-label="关闭侧栏" title={t('关闭侧栏')} onclick={() => {sideQueue=false;sideLyrics=false;sideComments=false;}}><X size={18}/></button>{/if}
          </div>
          {#if lyricsVisible}
            {#if lyricVersion}
              <div class="lyric-quick-bar">
                <span class="lyric-quick-label" title={`${lyricVersion.name} · ${lyricPrecisionLabel(lyricVersion, true)}`}>
                  {lyricVersion.name} · {lyricPrecisionLabel(lyricVersion, true)}
                </span>
                <div class="lyric-quick-actions">
                  <button
                    type="button"
                    class="lyric-quick-btn icon-only"
                    title={t('生成歌词海报')}
                    aria-label={t('生成歌词海报')}
                    onclick={() => (lyricPosterOpen = true)}
                  >
                    <Sparkles size={13} />
                  </button>
                  <button
                    type="button"
                    class="lyric-quick-btn icon-only"
                    title={t('复制歌词')}
                    aria-label={t('复制歌词')}
                    onclick={() => void copyCurrentLyrics()}
                  >
                    <Copy size={13} />
                  </button>
                  <button
                    type="button"
                    class="lyric-quick-btn"
                    aria-expanded={lyricSourceSwitcherOpen}
                    onclick={() => (lyricSourceSwitcherOpen = !lyricSourceSwitcherOpen)}
                  >
                    {t('切换')} ▾
                  </button>
                </div>
              </div>
              {#if lyricSourceSwitcherOpen}
                <div class="lyric-switcher-card">
                  <div class="lyric-switcher-title">{t('选择本曲的原歌词来源')}</div>
                  <select
                    class="lyric-switcher-select"
                    aria-label={t('选择本曲的原歌词来源')}
                    value={lyricVersions.some(version => version.id === lyricSelection) ? lyricSelection : 'auto'}
                    onchange={e => {
                      setLyricPreferences(e.currentTarget.value, lyricOffset);
                      lyricSourceSwitcherOpen = false;
                    }}
                  >
                    <option value="auto">{t('自动选择')}</option>
                    {#each lyricVersions as version (version.id)}
                      <option value={version.id}>
                        {version.name} · {lyricPrecisionLabel(version, false)} · {version.lines.length} {t('行')}
                      </option>
                    {/each}
                  </select>
                  <div class="lyric-switcher-links">
                    <button
                      type="button"
                      class="lyric-switcher-link"
                      disabled={lyricsLoading || !currentSongId}
                      onclick={refreshLyricsFromSource}
                    >
                      {t('刷新来源')}
                    </button>
                    <button
                      type="button"
                      class="lyric-switcher-link"
                      onclick={() => (lyricsManagerOpen = true)}
                    >
                      {t('更多歌词管理')}
                    </button>
                  </div>
                </div>
              {/if}
              {#if lyricVersion.synced}
                <div class="lyric-offset" role="group" aria-label="歌词时间偏移">
                  <button aria-label="歌词提前 0.5 秒" onclick={() => setLyricPreferences(lyricSelection, lyricOffset - .5)}>−0.5 s</button>
                  <button title={t('重置歌词偏移')} onclick={() => setLyricPreferences(lyricSelection, 0)}>{lyricOffset > 0 ? '+' : ''}{lyricOffset.toFixed(1)} s</button>
                  <button aria-label="歌词延后 0.5 秒" onclick={() => setLyricPreferences(lyricSelection, lyricOffset + .5)}>+0.5 s</button>
                </div>
              {/if}
              <div
                class="lyrics"
                bind:this={lyricsContainer}
                style:--lyric-scale={lyricFontScale / 100}
                onwheel={pauseLyricFollowTemporarily}
              >
                {#if lyricVersion.synced && !lyricFollow && lyricIndex >= 0}
                  <button class="pill lyric-return-pill" onclick={jumpBackToActiveLyric}>
                    <LocateFixed size={13}/> {t('回到当前歌词')}
                  </button>
                {/if}
                {#key `${currentSongId}:${lyricVersion.id}`}
                <div class="track-enter-lyrics">
                {#each lyricVersion.lines as line, index}
                  {#if !lyricVersion.synced}
                    <div class="plain-lyric" class:is-background={Boolean(line.background)}>{@render lyricContent(line,index,false)}</div>
                  {:else if index === lyricIndex}
                    <button
                      bind:this={activeLine}
                      class="active"
                      class:is-duet-b={line.voice === 'v2'}
                      class:is-background={Boolean(line.background)}
                      onclick={() => control({type: 'seek', value: Math.max(0, line.time + lyricOffset)})}
                      disabled={busy}
                    >
                      {@render lyricContent(line,index,true)}
                      <span class="lyric-ts">{time(Math.max(0, line.time + lyricOffset))} ▶</span>
                    </button>
                  {:else}
                    <button
                      class:is-duet-b={line.voice === 'v2'}
                      class:is-background={Boolean(line.background)}
                      onclick={() => control({type: 'seek', value: Math.max(0, line.time + lyricOffset)})}
                      disabled={busy}
                    >{@render lyricContent(line,index,false)}<span class="lyric-ts">{time(Math.max(0, line.time + lyricOffset))} ▶</span></button>
                  {/if}
                {/each}
                </div>
                {/key}
              </div>
            {:else}
              <div class="empty-state">
                <Music2 size={34}/>
                <p>{pending || lyricsLoading ? t('正在加载歌词…') : t('暂无歌词')}</p>
                {#if currentSongId && !lyricsLoading}
                  <button class="pill lyric-pill" onclick={refreshLyricsFromSource}>
                    <RotateCw size={13}/> {t('重新获取歌词')}
                  </button>
                {/if}
                {#if !shownSong && current}<small>{t('将同名 LRC 文件放在音频旁即可显示。')}</small>{/if}
              </div>
            {/if}
            {#if currentEnrichment?.note || currentEnrichment?.error}
              <div class="enrichment-bar" title={t(currentEnrichment.error || currentEnrichment.note || '')}>
                <span>{t(currentEnrichment.error ? currentEnrichment.error : (currentEnrichment.note ?? ''))}</span>
              </div>
            {/if}
            <div class="lyrics-toolbar">
              <div class="lyrics-toolbar-right">
                {#if lyricVersion?.synced}
                  <button
                    class="pill lyric-pill"
                    aria-pressed={lyricFollow}
                    onclick={() => {
                      lyricFollow = !lyricFollow;
                      if (lyricFollow && lyricIndex >= 0 && activeLine && lyricsContainer) {
                        void tick().then(() => {
                          if (!activeLine || !lyricsContainer) return;
                          const cr = lyricsContainer.getBoundingClientRect();
                          const lr = activeLine.getBoundingClientRect();
                          lyricsContainer.scrollTo({
                            top: Math.max(0, lyricsContainer.scrollTop + (lr.top - cr.top) - cr.height / 2 + lr.height / 2),
                            behavior: 'smooth',
                          });
                        });
                      }
                    }}
                    title={t('开启/暂停歌词自动跟随当前播放行')}
                    aria-label={t('跟随')}
                  >
                    <LocateFixed size={15}/>
                  </button>
                {/if}
                <button
                  class="icon lyric-icon-btn"
                  aria-pressed={lyricSettings.translation}
                  onclick={() => changeLyricSettings({...lyricSettings, translation: !lyricSettings.translation})}
                  title={t('自动翻译 / 网易云中文译文')}
                  aria-label={t('译')}
                >
                  <Languages size={15}/>
                </button>
                <button
                  class="icon lyric-icon-btn"
                  aria-pressed={lyricSettings.romanization}
                  onclick={() => changeLyricSettings({...lyricSettings, romanization: !lyricSettings.romanization})}
                  title={t('显示/隐藏罗马拼音')}
                  aria-label={t('音')}
                >
                  <Captions size={15}/>
                </button>
                <button
                  class="icon lyric-icon-btn"
                  aria-pressed={Boolean(playback.audioEffects?.vocalRemoval)}
                  disabled={busy || audioEngine?.engine !== 'libmpv'}
                  onclick={() => {
                    const fx = playback.audioEffects ?? { speed: 1, pitch: 0, reverb: 'off' as const };
                    void control({ type: 'audio_effects', value: { ...fx, vocalRemoval: !fx.vocalRemoval } });
                  }}
                  title={t(audioEngine?.engine === 'libmpv' ? '卡拉 OK 人声消除模式' : '切换为 libmpv 引擎后可启用人声消除')}
                  aria-label={t('消人声')}
                >
                  <MicVocal size={15}/>
                </button>
                {#if currentSongId}
                  <button
                    class="icon lyric-icon-btn"
                    aria-pressed={aiKaraokeActive}
                    disabled={busy || aiKaraokeBusy}
                    onclick={() => void toggleAiKaraoke()}
                    title={t(aiKaraokeBusy ? '分离中…' : '使用本地 ONNX 模型离线分离人声并切换为 AI 伴奏')}
                    aria-label={t('AI 伴奏')}
                  >
                    <Sparkles size={15} class={aiKaraokeBusy ? 'spin' : ''}/>
                  </button>
                {/if}
                {#if playback.currentSong || selected}
                  <button
                    class="icon lyric-icon-btn"
                    onclick={() => (lyricsManagerOpen = true)}
                    title={t('手动搜词绑定与网易云关联')}
                    aria-label={t('搜词')}
                  >
                    <Search size={15}/>
                  </button>
                  <button
                    class="icon lyric-icon-btn"
                    onclick={() => (timingEditorOpen = true)}
                    title={t('打开可视化时间轴打轴编辑器')}
                    aria-label={t('打轴')}
                  >
                    <Timer size={15}/>
                  </button>
                {/if}
                {#if currentSongId}
                  <button
                    class="icon lyric-icon-btn"
                    disabled={lyricsLoading}
                    onclick={refreshLyricsFromSource}
                    title={t('重新获取当前歌曲歌词与翻译')}
                    aria-label={t('重新获取歌词')}
                  >
                    <RotateCw size={15}/>
                  </button>
                {/if}
                <div class="lyric-font-wrap">
                  <button
                    class="icon lyric-icon-btn"
                    aria-pressed={fontPopupOpen}
                    title={t('调整歌词字体大小')}
                    aria-label={t('调整歌词字体大小')}
                    onclick={() => (fontPopupOpen = !fontPopupOpen)}
                  >
                    <Type size={15}/>
                  </button>
                  {#if fontPopupOpen}
                    <div class="lyric-font-pop" role="dialog" aria-label={t('歌词字体大小')}>
                      <div class="font-pop-text">
                        <strong>{t('字体大小')}</strong>
                        <small>{t('放大或缩小歌词显示尺寸')}</small>
                      </div>
                      <div class="font-pop-ctrl">
                        <button onclick={() => changeLyricFontScale(lyricFontScale - 10)} aria-label={t('缩小字体')}>−</button>
                        <span>{lyricFontScale}%</span>
                        <button onclick={() => changeLyricFontScale(lyricFontScale + 10)} aria-label={t('放大字体')}>+</button>
                      </div>
                    </div>
                  {/if}
                </div>
              </div>
            </div>
          {:else if commentsVisible}
            <div class="comments-pane">
              {#if commentsLoading}
                <div class="empty-state"><MessageSquareText size={30}/><p>{t('正在加载曲目留言…')}</p></div>
              {:else if commentsError}
                <div class="empty-state"><MessageSquareText size={30}/><p>{commentsError}</p></div>
              {:else if !commentsData?.comments?.length}
                <div class="empty-state"><MessageSquareText size={30}/><p>{t(currentSongId ? '暂无留言内容' : '请先播放一首在线歌曲')}</p></div>
              {:else}
                {#if commentsData.total}<div class="comments-total">{t(`${commentsData.total} 则留言`)}</div>{/if}
                <ul class="comments-list">
                  {#each commentsData.comments as c (c.id)}
                    <li class="comment-row">
                      {#if c.avatar}<img class="comment-avatar" src={c.avatar} alt="" />{:else}<span class="comment-avatar fallback">{c.author.slice(0,1)}</span>{/if}
                      <div class="comment-body">
                        <div class="comment-head">
                          <strong>{c.author}</strong>
                          {#if c.published}<small>{c.published}</small>{/if}
                        </div>
                        <p>{c.text}</p>
                        {#if c.likes}<span class="comment-likes"><ThumbsUp size={12}/> {c.likes}</span>{/if}
                      </div>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {:else}
            {#if ltState.role === 'guest' && ltState.connectionState === 'connected' && ltState.queue.length}
              <div class="queue-subhead">
                <span>{t('房主待播清单')} · {ltState.queue.length}</span>
                <button class="pill" onclick={() => void ltRequestSync()}>{t('同步')}</button>
              </div>
              <ol class="queue">
                {#each ltState.queue as ltTrack, index (`${index}:${ltTrack.id}`)}
                  {@const isCur = ltState.currentTrack?.id === ltTrack.id || currentSongId === ltTrack.id}
                  {@const qSong = { id: ltTrack.id, title: ltTrack.title || ltTrack.id, detail: ltTrack.artist || '', cover: ltTrack.thumbnail || `https://i.ytimg.com/vi/${ltTrack.id}/hqdefault.jpg` }}
                  <li class="queue-track" data-playing-row={isCur}>
                    <button class:current={isCur} aria-current={isCur ? 'true' : undefined} disabled>
                      <span>{index + 1}</span>
                      <span class="radio-cover"><Artwork item={qSong}/></span>
                      <span class="queue-text"><strong>{qSong.title}</strong>{#if qSong.detail}<small>{qSong.detail}</small>{/if}</span>
                      {#if isCur}<AudioLines size={17}/>{/if}
                    </button>
                  </li>
                {/each}
              </ol>
            {:else}
              <div class="queue-subhead">
                <span>{playback.queue.length ? `${t('待播清单')} · ${playback.queue.length}` : t('待播清单')}</span>
                <label class="queue-autoplay">
                  <span>{t('自动播放')}</span>
                  <input type="checkbox" role="switch" checked={autoplay} onchange={e => setAutoplay(e.currentTarget.checked)} />
                </label>
              </div>
              <ol class="queue">
                {#if appearance.jumpToPlaying}<li class="jump-slot"><TrackJump label={t('返回当前歌曲')}/></li>{/if}
                {#if queueEditing && playback.queue.length > (playback.index ?? -1) + 1}
                  <li class="queue-tools"><button class="pill" disabled={busy} onclick={() => control({type:'clear_upcoming'})}>{t('清除待播')}</button></li>
                {/if}
                {#each playback.queue as name, index}
                  {@const qId = playback.queueIds?.[index]}
                  {@const qSong = playback.queueSongs?.[index] ?? (qId ? { id: qId, title: name, detail: '', cover: '' } : undefined)}
                  {@const qDownloaded = !!qId && downloadedIds.has(qId)}
                  {@const qUnavailable = isOffline && !!qId && /^[\w-]{11}$/.test(qId) && !qDownloaded}
                  <li class="queue-track" class:offline-unavailable={qUnavailable} data-playing-row={playback.index===index}><button class:current={playback.index === index} aria-current={playback.index === index ? 'true' : undefined}
                    use:contextTrigger={() => qSong ? (coords => showTrackContextMenu(coords, qSong, { queueIndex: index, total: playback.queue.length, isCurrent: playback.index === index })) : null}
                    onclick={() => control({type: 'play', value: index})} disabled={busy}><span>{index + 1}</span><span class="radio-cover"><Artwork item={qSong}/></span><span class="queue-text"><strong>{name}{#if qDownloaded}<span class="offline-badge"><CheckCircle2 size={10} /> {t('已离线')}</span>{/if}</strong>{#if qSong?.detail}<small>{qSong.detail}</small>{/if}</span>{#if playback.index === index}<AudioLines size={17}/>{/if}</button>
                    {#if queueEditing}
                      <div class="queue-row-actions">
                        <button class="icon" aria-label={'上移 ' + name} disabled={busy||index===0} onclick={() => control({type:'move_queue',value:[index,index-1]})}><ArrowUp size={15}/></button>
                        <button class="icon" aria-label={'下移 ' + name} disabled={busy||index===playback.queue.length-1} onclick={() => control({type:'move_queue',value:[index,index+1]})}><ArrowDown size={15}/></button>
                        <button class="icon" aria-label={'移除 ' + name} disabled={busy||playback.index===index} onclick={() => control({type:'remove_queue',value:index})}><X size={15}/></button>
                      </div>
                    {/if}
                  </li>
                {:else}<li class="empty-state"><ListMusic size={30}/>{t('队列为空')}</li>{/each}
              {#if (autoplay || manuallyOpenedRadio) && playback.currentSong}
                <li class="radio-heading"><strong>{t('相似歌曲')}</strong>
                  {#if radioError}<button class="pill" onclick={openRadio}>{t('重试')}</button>{/if}
                </li>
                {#if radioLoading}<li class="radio-hint" role="status">{t('正在获取相似歌曲…')}</li>
                {:else if radioError}<li class="radio-hint">{t(radioError)}</li>
                {:else}
                  {#each allowedRadioTracks as song (song.id)}
                    <li><button disabled={busy} use:contextTrigger={() => coords => showTrackContextMenu(coords, song)} onclick={() => playOnline(song)}>
                      <span class="radio-cover"><Artwork item={song}/></span><strong>{song.title}</strong><Play size={15}/>
                    </button></li>
                  {:else}<li class="radio-hint">{t('暂时没有相似歌曲。')}</li>{/each}
                {/if}
              {/if}
            </ol>
            {/if}
          {/if}
        </section>
      {/if}
    </div>
  </section>

  {#if isTauri()}
    <FallbackSongs failures={[error, playback.error]} mini={miniMode} bind:this={fallbackPanel} current={playback.currentSong} queue={playback.queueSongs} playing={playback.playing}/>
  {/if}
  {#if notice}
    <div class="notice" role="alert"><span>{notice.replace(/ \[manual-fallback:[\w-]{11}:\d+\]$/, '')}</span><button class="icon" aria-label="关闭提示" onclick={() => { error = ''; dismissedPlaybackError = playback.error; }}><X size={17}/></button></div>
  {/if}
  {#if remoteContinuity && !remoteStatus?.connectedHost}
    <div class="transfer-status" role="status">
      <span>
        <strong>{t('跨端同步')} · {remoteContinuity.deviceName === 'android' ? t('来自手机') : remoteContinuity.deviceName === 'cloud' ? t('云端最近播放') : remoteContinuity.deviceName}</strong>
        · {remoteContinuity.title}{remoteContinuity.artist ? ` — ${remoteContinuity.artist}` : ''}
        {#if remoteContinuity.positionMs > 0} ({Math.floor(remoteContinuity.positionMs / 60000)}:{String(Math.floor((remoteContinuity.positionMs / 1000) % 60)).padStart(2, '0')}){/if}
      </span>
      <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center">
        <button class="pill" onclick={() => void resumeRemoteContinuity()}>{t('接力续播')}</button>
        <button class="pill" onclick={() => { if (remoteContinuity) dismissedContinuityKey = remoteContinuity.deviceName === 'cloud' ? `${remoteContinuity.songId}:cloud` : `${remoteContinuity.songId}:${remoteContinuity.updatedAt}`; remoteContinuity = null; }}>{t('忽略')}</button>
      </div>
    </div>
  {/if}
  {#if remoteStatus?.connectedHost}
    {@const rSnap = remoteStatus.snapshot}
    <div class="transfer-status" role="status">
      <span>
        <strong>{t('正在遥控')} · {remoteStatus.connectedHost.name}</strong>
        {#if rSnap?.title} · {rSnap.title}{rSnap.artist ? ` — ${rSnap.artist}` : ''}{/if}
        {#if remoteStatus.warning} ({remoteStatus.warning}){/if}
      </span>
      <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center">
        <button class="pill" onclick={() => void commandRemote(rSnap?.playing ? 'pause' : 'resume')}>
          {t(rSnap?.playing ? '暂停远程' : '继续远程')}
        </button>
        <button class="pill" onclick={() => void transferToRemote()}>{t('电脑歌转到此设备')}</button>
        <button class="pill" onclick={() => void transferToPc()}>{t('在本电脑续播')}</button>
        <button class="pill" onclick={() => void disconnectRemote()}>{t('断开')}</button>
      </div>
    </div>
  {/if}
  {#if accountExpired && !dismissedExpiredBanner && !isOffline && !guestMode}
    <div class="transfer-status" role="alert">
      <span>{t('登录状态已过期，请重新登录')}</span>
      <div style="display:flex;gap:6px;align-items:center">
        <button class="pill" onclick={() => { dismissedExpiredBanner = true; openAccount(); }}>{t('重新登录')}</button>
        <button class="icon" aria-label={t('关闭')} onclick={() => (dismissedExpiredBanner = true)}><X size={16}/></button>
      </div>
    </div>
  {/if}
  {#if downloadMessage}
    <div class="transfer-status" role="status"><span>{t(downloadMessage)}</span>
      {#if downloading}<button class="pill" disabled={cancelBatch} onclick={() => void cancelOfflineDownload()}>{t(cancelBatch ? '将停止' : '停止下载')}</button>
      {:else}<button class="icon" aria-label={t('关闭下载提示')} onclick={() => downloadMessage = ''}><X size={16}/></button>{/if}
    </div>
  {/if}

  <footer class="transport" aria-label="播放控制">
    <div class="track-progress" style:--fill={(duration ? 100 * Math.min(dragging ?? playback.position, duration) / duration : 0) + '%'}>
      <input aria-label="播放进度" type="range" min={0} max={duration || 1} step={0.05}
        value={Math.min(dragging ?? playback.position, duration)} disabled={busy || !duration}
        oninput={event => dragging = event.currentTarget.valueAsNumber}
        onchange={event => { const value = event.currentTarget.valueAsNumber; dragging = null; void control({type: 'seek', value}); }} />
    </div>
    <button class="now" disabled={!current && !pending} use:contextTrigger={() => transportSong ? (coords => showTrackContextMenu(coords, transportSong)) : null} onclick={toggleNow} aria-label="打开正在播放">
      <span class="cover"><Artwork item={transportSong} eager /></span>
      <span class="metadata">
        <strong>{transportSong?.title ?? (current || t('未在播放'))}</strong>
        {#if pending}
          <small>{t('正在准备音频…')}</small>
        {:else if transportSong?.detail}
          <small
            class="artist-link"
            role="button"
            tabindex="0"
            title={t('打开歌手页面')}
            onclick={e => {
              e.stopPropagation();
              openArtistPage(transportSong.detail, false, /^[\w-]{11}$/.test(transportSong.id) ? transportSong.id : undefined);
            }}
            onkeydown={e => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                e.stopPropagation();
                openArtistPage(transportSong.detail, false, /^[\w-]{11}$/.test(transportSong.id) ? transportSong.id : undefined);
              }
            }}
          >{transportSong.detail}</small>
        {:else}
          <small></small>
        {/if}
      </span>
    </button>
    <div class="player-center">
      <div class="buttons">
        <button class="icon optional" aria-label="随机播放" title={t('随机播放')} aria-pressed={playback.shuffle} onclick={() => control({type: 'shuffle'})} disabled={busy || !current}><Shuffle size={18}/></button>
        <button class="icon" aria-label="上一首" title={t('上一首')} onclick={() => control({type: 'previous'})} disabled={busy || !current}><SkipBack size={19} /></button>
        <button class="play" aria-label={t(playback.playing ? '暂停' : '播放')} onclick={() => control({type: 'toggle'})} disabled={busy || !playback.queue.length}>
          {#if playback.playing}<Pause size={21} fill="currentColor" />{:else}<Play size={21} fill="currentColor" />{/if}
        </button>
        <button class="icon" aria-label="下一首" title={t('下一首')} onclick={() => control({type: 'next'})} disabled={busy || (!playback.hasNext && !nextRadio)}><SkipForward size={19} /></button>
        <button class="icon optional" aria-label={repeatLabel} title={repeatLabel} aria-pressed={playback.repeatAll || playback.repeatOne} onclick={() => control({type: 'cycle_repeat'})} disabled={busy || !current}>{#if playback.repeatOne}<Repeat1 size={18}/>{:else}<Repeat size={18}/>{/if}</button>
      </div>
      <span class="elapsed">{time(dragging ?? playback.position)} <span>/</span> {time(duration)}</span>
    </div>
    <div class="player-end">
      <div class="volume" onwheel={onVolumeWheel} title={t('滚轮微调 · 按住 Shift 精确 1%')}>
        <button
          class="icon volume-mute"
          type="button"
          aria-label={liveVol <= 0.005 ? t('取消静音') : t('静音')}
          title={liveVol <= 0.005 ? t('取消静音') : t('静音')}
          onclick={toggleMute}
        >
          {#if liveVol <= 0.005}
            <VolumeX size={17} aria-hidden="true"/>
          {:else if liveVol < 0.45}
            <Volume1 size={17} aria-hidden="true"/>
          {:else}
            <Volume2 size={17} aria-hidden="true"/>
          {/if}
        </button>
        <input
          class="volume-slider"
          aria-label={t('音量')}
          type="range"
          min={0}
          max={1}
          step={0.005}
          value={liveVol}
          style={`--vol-pct:${(liveVol * 100).toFixed(1)}%`}
          oninput={event => setVolumeRealtime(event.currentTarget.valueAsNumber, false)}
          onchange={event => setVolumeRealtime(event.currentTarget.valueAsNumber, true)}
          onpointerup={() => { if (volumeDraft !== null) setVolumeRealtime(volumeDraft, true); }}
          onpointercancel={() => { if (volumeDraft !== null) setVolumeRealtime(volumeDraft, true); }}
          onblur={() => { if (volumeDraft !== null) setVolumeRealtime(volumeDraft, true); }}
        />
        <span class="volume-pct" aria-hidden="true">{liveVolPct}%</span>
      </div>
      <div style="position:relative">
        <button
          class="icon"
          aria-label={t('睡眠定时')}
          title={sleepEndOfTrack ? t('播完当前歌曲') : sleepEndsAt ? `${t('睡眠定时')} · ${Math.ceil(sleepRemainingSec / 60)}m` : t('睡眠定时')}
          aria-pressed={sleepMenuOpen || sleepEndOfTrack || Boolean(sleepEndsAt)}
          onclick={() => { sleepMenuOpen = !sleepMenuOpen; }}
        >
          <Timer size={17}/>
        </button>
        {#if sleepMenuOpen}
          <div class="sleep-popover" role="dialog" aria-label={t('睡眠定时')}>
            <strong>{t('睡眠定时')}{#if sleepEndsAt} · {Math.floor(sleepRemainingSec / 60)}:{String(sleepRemainingSec % 60).padStart(2, '0')}{:else if sleepEndOfTrack} · {t('播完当前歌曲')}{/if}</strong>
            <button class="pill" onclick={() => startSleepTimer(15)}>15 min</button>
            <button class="pill" onclick={() => startSleepTimer(30)}>30 min</button>
            <button class="pill" onclick={() => startSleepTimer(60)}>60 min</button>
            <button class="pill" onclick={() => startSleepTimer('track')}>{t('播完当前歌曲')}</button>
            {#if sleepEndsAt || sleepEndOfTrack}
              <button class="pill" onclick={() => startSleepTimer(null)}>{t('关闭定时')}</button>
            {/if}
          </div>
        {/if}
      </div>
      <button
        class="icon"
        aria-label="播放速度、音高调整与混响"
        title={t('播放速度、音高调整与混响')}
        aria-pressed={effectsModalOpen || playback.audioEffects?.speed !== 1 || playback.audioEffects?.pitch !== 0 || playback.audioEffects?.reverb !== 'off'}
        onclick={() => {
          effectsModalOpen = true;
          if (isTauri() && !audioEngine) void getAudioEngine();
        }}
      >
        <SlidersHorizontal size={18}/>
      </button>
      <button class="icon" aria-label={t('歌词')} title={t('歌词')} aria-pressed={lyricsVisible} disabled={!current && !pending} onclick={toggleLyrics}><MicVocal size={18}/></button>
      <button class="icon" aria-label="留言" title={t('曲目留言')} aria-pressed={commentsVisible} disabled={!currentSongId} onclick={toggleComments}><MessageSquareText size={18}/></button>
      <button class="icon" aria-label={t('队列')} title={t('队列')} aria-pressed={panelOpen && panel==='queue'} onclick={toggleQueue}><ListMusic size={19}/></button>
      {#if miniMode}
        <button class="icon" aria-label="退出迷你模式" title={t('还原窗口大小')} onclick={() => void toggleMiniMode()}><PictureInPicture2 size={18}/></button>
      {:else}
        <button class="icon" aria-label={t(view==='now' ? '收起正在播放' : '展开正在播放')} title={t(view==='now' ? '收起正在播放' : '展开正在播放')} disabled={!current && !pending} onclick={toggleNow}>
          {#if view==='now'}<ChevronDown size={19}/>{:else}<ChevronUp size={19}/>{/if}
        </button>
      {/if}
    </div>
  </footer>
  {#if availableUpdate}
    <div class="update-banner" role="status" aria-live="polite" aria-label={t('发现新版本')}>
      <div class="update-banner-head">
        <strong>{t(availableUpdate.isPrerelease ? '发现预览版' : '发现新版本')} v{availableUpdate.latestVersion}</strong>
        {#if availableUpdate.isPrerelease}<span class="update-preview-tag">Preview</span>{/if}
        <span class="update-banner-ver">v{availableUpdate.currentVersion} → v{availableUpdate.latestVersion}</span>
        <button class="icon" aria-label={t('稍后')} disabled={updateInstalling} onclick={() => (availableUpdate = null)}><X size={15}/></button>
      </div>
      <p class="update-banner-notes">{t('请从自己的 GitHub Actions 下载保留备用播放功能的安装包。官方安装包会覆盖此功能。')}</p>
      <div class="update-banner-actions">
        <button class="pill primary" disabled={updateInstalling} onclick={() => void installAvailableUpdate()}>
          {t('打开自定义版本')}
        </button>
        <button class="pill" disabled={updateInstalling} onclick={skipAvailableUpdate}>{t('跳过此版本')}</button>
      </div>
    </div>
  {/if}
  {#if toastMessage}
    <div class="toast-pill" role="status">{t(toastMessage)}</div>
  {/if}
  {#if effectsModalOpen}
    {#await import('./AudioEffectsDialog.svelte') then { default: AudioEffectsDialog }}
    <AudioEffectsDialog
      effects={playback.audioEffects ?? { speed: 1, pitch: 0, reverb: 'off' }}
      disabled={busy}
      mpvActive={!audioEngine || audioEngine.engine === 'libmpv'}
      translate={t}
      onapply={value => void control({ type: 'audio_effects', value })}
      onclose={() => (effectsModalOpen = false)}
    />
    {/await}
  {/if}
  {#if lyricsManagerOpen && (contextLyricsSong || playback.currentSong || selected)}
    {@const activeSong = contextLyricsSong ?? playback.currentSong ?? selected!}
    {#await import('./LyricsManagerModal.svelte') then { default: LyricsManagerModal }}
    <LyricsManagerModal
      song={activeSong}
      {duration}
      boundManual={manualLyric}
      enrichmentNote={currentEnrichment?.note ?? ''}
      onbind={bindManualLyric}
      onclearbind={clearManualLyric}
      onneteasechanged={() => { enrichmentNonce += 1; }}
      ontimingeditor={() => { timingEditorOpen = true; }}
      onopensettings={() => { openSettings(); settingsSection = 'playback'; }}
      onclose={() => { lyricsManagerOpen = false; contextLyricsSong = null; }}
    />
    {/await}
  {/if}
  {#if timingEditorOpen && (playback.currentSong || selected)}
    {@const editSong = playback.currentSong ?? selected!}
    {#await import('./LyricTimingEditor.svelte') then { default: LyricTimingEditor }}
    <LyricTimingEditor
      song={editSong}
      initialLines={(lyricVersion?.lines ?? []).filter(l => l.text !== INTERLUDE_MARK)}
      playing={playback.playing}
      getPosition={() => {
        const elapsed = lyricClock.advancing ? Math.min(2.5, Math.max(0, (performance.now() - lyricClock.at) / 1000)) : 0;
        return Math.min(duration || Infinity, lyricClock.position + elapsed * lyricClock.rate);
      }}
      oncontrol={control}
      onsave={bindManualLyric}
      onclose={() => { timingEditorOpen = false; }}
    />
    {/await}
  {/if}
  {#if lyricPosterOpen && lyricVersion?.lines?.length}
    {#await import('./LyricPosterModal.svelte') then { default: LyricPosterModal }}
    <LyricPosterModal
      title={shownSong?.title ?? (current || 'YTM Desk')}
      artist={shownSong?.detail ?? ''}
      artwork={shownSong ? artworkSources(shownSong)[0] ?? '' : ''}
      lines={lyricVersion.lines}
      initialIndex={Math.max(0, lyricIndex)}
      translate={t}
      onnotify={showToast}
      onclose={() => { lyricPosterOpen = false; }}
    />
    {/await}
  {/if}
  {#if immersiveOpen}
    {#await import('./ImmersiveView.svelte') then { default: ImmersiveView }}
    <ImmersiveView
      title={shownSong?.title ?? (current || '')}
      artist={shownSong?.detail ?? ''}
      artwork={shownSong ? artworkSources(shownSong)[0] ?? '' : ''}
      playing={playback.playing}
      position={playback.position}
      duration={duration || 0}
      {lyricFrame}
      {lyricOffset}
      lines={lyricVersion?.lines ?? []}
      activeLineIndex={lyricIndex}
      showRomanization={lyricSettings.romanization}
      showTranslation={lyricSettings.translation}
      enhancedLyrics={lyricSettings.enhancedLyrics}
      {aiKaraokeActive}
      vocalMix={aiVocalMix}
      songId={currentSongId}
      pitchShift={playback.audioEffects?.pitch ?? 0}
      playbackSpeed={playback.audioEffects?.speed ?? 1}
      initialPitchStudio={immersiveStartKaraoke}
      hasTitlebar={desktop?.preferences.systemTitlebar !== true && !theater && !miniMode}
      translate={t}
      ontoggle={() => void control({ type: 'toggle' })}
      onprev={() => void control({ type: 'previous' })}
      onnext={() => void control({ type: 'next' })}
      onseek={sec => void control({ type: 'seek', value: sec })}
      onkeytempo={(pitch, speed) => {
        if (!isTauri()) return;
        void invoke<Snapshot>('karaoke_set_key_tempo', { pitch, speed })
          .then(snap => { if (snap) updatePlayback(snap, false); })
          .catch(() => {});
      }}
      ontoggleromanization={() => changeLyricSettings({ ...lyricSettings, romanization: !lyricSettings.romanization })}
      ontoggletranslation={() => changeLyricSettings({ ...lyricSettings, translation: !lyricSettings.translation })}
      ontogglekaraoke={currentSongId ? () => void toggleAiKaraoke() : undefined}
      onvocalmix={ratio => void updateAiVocalMix(ratio)}
      onclose={() => { immersiveOpen = false; immersiveStartKaraoke = false; }}
    />
    {/await}
  {/if}
  {#if playlistToolsOpen}
    {#await import('./PlaylistToolsModal.svelte') then { default: PlaylistToolsModal }}
    <PlaylistToolsModal
      localPlaylists={readLocalPlaylistsForTools()}
      translate={t}
      onSaveLocalPlaylist={saveImportedLocalPlaylist}
      onPlaySongs={tracks => void queueSongs(tracks, 'play')}
      onUpdateLocalPlaylist={updateLocalPlaylistById}
      onnotify={showToast}
      onclose={() => { playlistToolsOpen = false; }}
    />
    {/await}
  {/if}
  <ContextMenu
    request={contextRequest}
    {favoriteIds}
    {downloadedIds}
    playlists={sidebarPlaylists}
    translate={t}
    onplay={handleContextPlay}
    onshuffle={async (item, tracks) => {
      const list = tracks?.length ? tracks : (await invoke<{ tracks: Song[] }>('collection_details', { id: item.id }).catch(() => ({ tracks: [] }))).tracks;
      if (list.length) void queueSongs(list, 'play', undefined, true);
    }}
    onshortcut={item => {
      try {
        const key = 'next-home-shortcuts';
        const cur = JSON.parse(localStorage.getItem(key) ?? '[]');
        const list = Array.isArray(cur) ? cur : [];
        const entry = {
          id: item.id,
          kind: (item as { kind?: string }).kind || (item.id.startsWith('VL') ? 'playlist' : item.id.startsWith('MPRE') ? 'album' : 'song'),
          title: item.title,
          detail: item.detail || '',
          cover: item.cover || '',
        };
        if (!list.some((x: { id?: string }) => x?.id === entry.id)) {
          localStorage.setItem(key, JSON.stringify([entry, ...list].slice(0, 12)));
          window.dispatchEvent(new CustomEvent('ytm-shortcuts-updated'));
          showToast('已固定到首页捷径');
        } else {
          showToast('已在首页捷径中');
        }
      } catch {}
    }}
    onqueuenext={(item, tracks) => handleContextQueue(item, 'next', tracks)}
    onqueueappend={(item, tracks) => handleContextQueue(item, 'append', tracks)}
    onradio={handleContextRadio}
    ontogglefavorite={item => toggleFavorite(item as Song)}
    onaddtoplaylist={handleContextAddToPlaylist}
    onsyncplaylists={() => void syncAccountPlaylists(false)}
    ondownload={handleContextDownload}
    oncopyshare={handleContextCopyShare}
    onopenweb={handleContextOpenWeb}
    onfallback={fallbackPanel ? item => fallbackPanel?.editSong(item) : undefined}
    onlyricsmanager={item => { contextLyricsSong = item as Song; lyricsManagerOpen = true; }}
    onopenartist={(item, artist) => openArtistPage(artist, false, /^[\w-]{11}$/.test(item.id) ? item.id : undefined)}
    onblockartist={handleContextBlockArtist}
    onremovequeue={index => void control({ type: 'remove_queue', value: index })}
    onmovequeue={(from, to) => void control({ type: 'move_queue', value: [from, to] })}
    onclearupcoming={() => void control({ type: 'clear_upcoming' })}
    onclose={() => (contextRequest = null)}
  />
  {#if quickSearchOpen}
    <div class="quick-search-backdrop" role="presentation" onclick={e => { if (e.target === e.currentTarget) quickSearchOpen = false; }}>
      <div class="quick-search-modal" role="dialog" aria-label={t('快速搜歌')} tabindex="-1">
        <div class="quick-search-head">
          <Search size={17} />
          <input
            bind:this={quickSearchInput}
            type="search"
            placeholder={t('输入歌名或歌手，回车直接播放 (Esc 关闭)…')}
            value={quickSearchQuery}
            oninput={e => onQuickSearchInput(e.currentTarget.value)}
            onkeydown={e => {
              if (e.key === 'Enter' && quickSearchResults.length) {
                e.preventDefault();
                const first = quickSearchResults[0];
                quickSearchOpen = false;
                void playOnline(first);
              }
            }}
          />
          <button class="icon" aria-label={t('关闭')} onclick={() => (quickSearchOpen = false)}><X size={16} /></button>
        </div>
        <div class="quick-search-body">
          {#if quickSearchLoading}
            <p class="quick-search-empty">{t('正在加载…')}</p>
          {:else if quickSearchResults.length}
            {#each quickSearchResults as song (song.id)}
              <div class="quick-search-row">
                <button class="quick-search-play" onclick={() => { quickSearchOpen = false; void playOnline(song); }}>
                  <span class="radio-cover"><Artwork item={song} /></span>
                  <span class="queue-text"><strong>{song.title}</strong>{#if song.detail}<small>{song.detail}</small>{/if}</span>
                </button>
                <button class="pill" title={t('下一首播放')} onclick={() => { void queueSongs([song], 'next'); showToast(`${t('下一首播放')}: ${song.title}`); }}>{t('插播')}</button>
              </div>
            {/each}
          {:else if quickSearchQuery.trim()}
            <p class="quick-search-empty">{t('没有找到匹配的曲目')}</p>
          {:else}
            <p class="quick-search-empty">{t('按 Ctrl+K 可在任意页面随时快速搜歌或插播')}</p>
          {/if}
        </div>
      </div>
    </div>
  {/if}
  {#if listenTogetherOpen}
    {#await import('./ListenTogetherDialog.svelte') then { default: ListenTogetherDialog }}
    <ListenTogetherDialog
      state={ltState}
      translate={t}
      defaultNickname={userAliasLabel || accountProfile.name || ''}
      canSuggestCurrent={!!playback.currentSong?.id && /^[A-Za-z0-9_-]{11}$/.test(playback.currentSong.id)}
      onCreateRoom={ltCreateRoom}
      onJoinRoom={ltJoinRoom}
      onLeaveRoom={ltLeaveRoom}
      onApproveJoin={ltApproveJoin}
      onRejectJoin={ltRejectJoin}
      onKickUser={ltKickUser}
      onTransferHost={ltTransferHost}
      onSuggestCurrent={ltSuggestCurrent}
      onApproveSuggestion={ltApproveSuggestion}
      onRejectSuggestion={ltRejectSuggestion}
      onRequestSync={ltRequestSync}
      onSetOptions={ltSetOptions}
      onClose={() => (listenTogetherOpen = false)}
    />
    {/await}
  {/if}
  {#if settingsOpen}
    {#await Promise.all([
      import('./SettingsDialog.svelte'),
      import('./GeneralSettings.svelte'),
      import('./AppearanceSettings.svelte'),
      import('./PlaybackSettings.svelte'),
      import('./GlobalShortcutSettings.svelte'),
      import('./DiscordSettings.svelte'),
      import('./ListeningSync.svelte'),
      import('./DevicesSettings.svelte'),
      import('./StorageSettings.svelte'),
      import('./AboutSettings.svelte'),
    ]) then [
      { default: SettingsDialog },
      { default: GeneralSettings },
      { default: AppearanceSettings },
      { default: PlaybackSettings },
      { default: GlobalShortcutSettings },
      { default: DiscordSettings },
      { default: ListeningSync },
      { default: DevicesSettings },
      { default: StorageSettings },
      { default: AboutSettings },
    ]}
    <SettingsDialog initialSection={settingsSection} translate={t} onclose={() => settingsOpen = false}>
      {#snippet content(tab, goTo)}
      {#if tab === 'general'}
        <GeneralSettings {desktop} busy={busy||desktopBusy} {locale} {changeLocale} translate={t} {restoreQueue}
          setRestore={value=>void control({type:'restore_queue',value})} history={historyEnabled} {setHistory}
          offlineMode={manualOfflineMode} {setOfflineMode}
          shortcuts={()=>goTo('shortcuts')} account={()=>{settingsOpen=false;openAccount();}} update={updateDesktop}/>
      {:else if tab === 'appearance'}
        <AppearanceSettings theme={themeId} changeTheme={id => { themeId = storeTheme(id).id; }} {appearance} change={changeAppearance} translate={t}
          zoom={desktop?.preferences.zoom??100} changeZoom={zoom=>updateDesktop({zoom})} customIcon={desktop?.customIcon??false}
          changeIcon={chooseIcon} desktopBusy={desktopBusy||!desktop} {localFonts} {importFonts} {deleteFont} item={playback.currentSong ?? selected} wallpaperReady={!!wallpaper}/>
      {:else if tab === 'playback'}
        {#if fallbackPanel}
          <button class="setting-row" onclick={() => fallbackPanel?.show()}>
            <span><strong>Fallback Songs · 备用歌曲</strong><small>Review matches or assign a YouTube video</small></span><ChevronRight size={19}/>
          </button>
        {/if}
        <PlaybackSettings
          {audioEngine}
          {engineBusy}
          changeAudioEngine={engine => void getAudioEngine(engine)}
          {engineError}
          {audioTransport}
          {autoplay}
          {setAutoplay}
          {playback}
          {control}
          {busy}
          {lyricSettings}
          changeLyricSettings={changeLyricSettings}
          {blockedArtists}
          changeBlockedArtists={setBlockedArtists}
          translate={t}
        />
      {:else if tab === 'shortcuts'}
        <GlobalShortcutSettings status={hotkeys} busy={hotkeysBusy} update={updateHotkeys} translate={t}/>
      {:else if tab === 'discord'}
        <DiscordSettings enabled={discordEnabled} showPaused={discordShowPaused} options={discordOptions} busy={discordBusy}
          song={playback.currentSong} playing={playback.playing} position={playback.position} {duration} change={setDiscord} translate={t}/>
      {:else if tab === 'history'}
        <button class="setting-row" onclick={() => { settingsOpen=false; openLibrary('history'); }}>
          <span><strong>{t('最近播放')}</strong><small>{t(`已记录 ${history.length} 首歌曲 · 共 ${totalListens} 次播放`)}</small></span><ChevronRight size={19}/>
        </button>
        <button class="setting-row" onclick={() => { settingsOpen=false; openLibrary('recap'); }}>
          <span><strong>{t('本机回顾')}</strong><small>{t('查看当年最常播放的歌曲。')}</small></span><ChevronRight size={19}/>
        </button>
        <button class="setting-row" onclick={() => { settingsOpen=false; openLibrary('stats'); }}>
          <span><strong>{t('听歌统计')}</strong><small>{t('查看近期播放时长、歌曲和艺人排行。')}</small></span><ChevronRight size={19}/>
        </button>
        <ListeningSync translate={t}/>
      {:else if tab === 'devices'}
        <DevicesSettings
          {phoneStatus}
          {remoteStatus}
          discovered={discoveredDevices}
          discovering={discoveringDevices}
          listenTogetherRole={ltState.role}
          {autoStartPhone}
          {setAutoStartPhone}
          {pairPhone}
          {decidePhone}
          {discoverRemote}
          {connectRemote}
          {disconnectRemote}
          {commandRemote}
          {transferToRemote}
          {transferToPc}
          openListenTogether={() => { settingsOpen = false; listenTogetherOpen = true; void ltRefresh(); }}
          translate={t}
        />
      {:else if tab === 'storage'}
        <StorageSettings
          {smart}
          {setSmart}
          {smartMaxTracks}
          {setSmartMaxTracks}
          {smartIncludeFavorites}
          {setSmartIncludeFavorites}
          {smartRunning}
          onRunSmartNow={() => void saveFrequentlyPlayed(true)}
          {addFiles}
          {busy}
          {lyricsUsage}
          breakdown={storageDetails}
          {refreshStorage}
          openOfflineFolder={() => settingsAction('open_offline_folder')}
          clearLyrics={clearCache}
          offlineMode={manualOfflineMode}
          {isOnline}
          {setOfflineMode}
          translate={t}
        />
      {:else if tab === 'about'}
        <AboutSettings
          {version}
          {audioEngine}
          transport={playback.transport ?? 'idle'}
          playing={playback.playing}
          queueLength={playback.queue.length}
          restoreQueue={playback.restoreQueue}
          hotkeysEnabled={hotkeys?.enabled ?? false}
          {copyDiagnostics}
          {exportDiagnostics}
          translate={t}
        />
      {/if}
      {#if settingsMessage}<p class="settings-message" role="status">{t(settingsMessage)}</p>{/if}
      {/snippet}
    </SettingsDialog>
    {/await}
  {/if}
</main>
