<script lang="ts">
  import { recommendationAllowed } from './recommendation';
  import Artwork from '../Artwork.svelte';
  import TrackJump from './TrackJump.svelte';
  import CollectionActions, { type OfflineBatchProgress } from './CollectionActions.svelte';
  import type { Cover } from '../artwork';
  import type { Translate } from '../i18n';
  import { prefetchSong } from './prefetch-song';
  import { writeCollectionCache } from './storage-quota';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { onMount, tick } from 'svelte';
  import {
    ArrowUp,
    AudioLines,
    CheckCircle2,
    ChevronLeft,
    ChevronRight,
    CornerDownLeft,
    Disc3,
    Download,
    Ellipsis,
    Heart,
    History,
    LayoutGrid,
    ListPlus,
    PanelsTopLeft,
    Pin,
    Play,
    Plus,
    Radio,
    RefreshCw,
    Sparkles,
    WifiOff,
    X,
  } from '@lucide/svelte';

  type Card = {
    id: string;
    title: string;
    detail: string;
    cover: string;
    localCover?: string;
    coverAlternatives?: string[];
    kind?: string;
    artistId?: string;
  };
  type Shelf = { title: string; items: Card[] };
  type Entry = { song: Card; last: number; count: number; year: number; annual: number };
  type OfflineSnapshot = {
    playlists?: Card[];
    playlistTracks?: Record<string, Card[]>;
    homeShelves?: Shelf[];
  };

  let {
    history,
    favorites = [],
    downloads = [],
    busy,
    downloading,
    current,
    jump,
    onplay,
    onqueue,
    ondownload,
    onfavorite,
    blocked,
    onhistory,
    onopenartist,
    onnavchange,
    onback,
    isOffline = false,
    isWeakNetwork = false,
    downloadedIds,
    batchProgress = null,
    onCancelDownload,
    onOpenOfflineLibrary,
    accountProfile = { name: '', avatar: '' },
    guestMode = false,
    translate: t = (s: string) => s,
  }: {
    history: Entry[];
    favorites?: Card[];
    downloads?: Card[];
    busy: boolean;
    downloading: boolean;
    onplay: (song: Card) => void;
    current: string;
    jump: boolean;
    blocked: ReadonlySet<string>;
    onqueue: (songs: Card[], mode: 'play' | 'next' | 'append', index?: number, shuffle?: boolean) => void;
    ondownload: (songs: Card[]) => void;
    onfavorite?: (song: Card) => void;
    onhistory?: () => void;
    onopenartist?: (idOrName: string, isId?: boolean, videoId?: string) => void;
    onnavchange?: () => void;
    onback?: () => void;
    isOffline?: boolean;
    isWeakNetwork?: boolean;
    downloadedIds?: ReadonlySet<string>;
    batchProgress?: OfflineBatchProgress | null;
    onCancelDownload?: () => void;
    onOpenOfflineLibrary?: () => void;
    accountProfile?: { name: string; avatar: string };
    guestMode?: boolean;
    translate?: Translate;
  } = $props();

  const favoriteIds = $derived(new Set(favorites.map(song => song.id)));
  const dlIds = $derived(downloadedIds ?? new Set(downloads.map(song => song.id)));
  let snapshotTracks = $state<Record<string, Card[]>>({});

  let library = $state<Card[]>([]),
    accountShelves = $state<Shelf[]>([]),
    homeStatus = $state('');
  let preferAccount = $state(false),
    showGuest = $state(false);
  const guestFeed = $derived(guestMode || !preferAccount || showGuest);
  let lastGuestMode = false;
  $effect(() => {
    if (guestMode && !lastGuestMode) {
      void reloadGuestShelves();
    }
    lastGuestMode = guestMode;
  });
  let requestId = 0;

  // User greeting & nickname
  const aliasKey = 'next-home-alias';
  let userAlias = $state('');
  let editingAlias = $state(false);
  let aliasDraft = $state('');

  const greetingText = $derived.by(() => {
    const h = new Date().getHours();
    let base = '让一首歌陪你入夜';
    if (h >= 5 && h < 11) base = '早安，开启今日旋律';
    else if (h >= 11 && h < 14) base = '午间音乐时光';
    else if (h >= 14 && h < 18) base = '午后惬意片刻';
    const rawName = (userAlias.trim() || accountProfile?.name?.trim() || '').trim();
    const safeName = /(?:打开头像菜单|開啟頭像選單|account menu|open avatar)/i.test(rawName) ? '' : rawName;
    const translatedBase = t(base);
    return safeName ? `${translatedBase}, ${safeName}` : translatedBase;
  });

  function saveAlias() {
    userAlias = aliasDraft.trim().slice(0, 32);
    editingAlias = false;
    try {
      if (userAlias) localStorage.setItem(aliasKey, userAlias);
      else localStorage.removeItem(aliasKey);
    } catch {}
  }

  // Mood filter chips matching Limusic Home
  const moods = [
    { id: 'all', label: '全部', query: '' },
    { id: 'relax', label: '放松', query: 'chill relaxing lo-fi acoustic music' },
    { id: 'sleep', label: '睡眠', query: 'sleep peaceful ambient music' },
    { id: 'sad', label: '难过忧郁', query: 'sad emotional ballads playlist' },
    { id: 'romance', label: '浪漫爱情', query: 'romantic love songs playlist' },
    { id: 'energize', label: '能量加倍', query: 'upbeat energetic pop hits' },
    { id: 'feelgood', label: '好心情', query: 'feel good happy music playlist' },
    { id: 'commute', label: '通勤', query: 'commute driving pop mix' },
    { id: 'party', label: '派对', query: 'party dance club hits' },
    { id: 'workout', label: '健身', query: 'workout gym motivation beats' },
    { id: 'focus', label: '专注', query: 'focus study instrumental lofi' },
  ] as const;

  let activeMood = $state<string>('all');
  let moodResults = $state<Record<string, Card[]>>({});
  let moodLoading = $state(false);
  let moodError = $state('');

  async function selectMood(id: string) {
    activeMood = id;
    moodError = '';
    if (id === 'all' || moodResults[id]?.length) return;
    if (isOffline) {
      moodError = t('当前处于离线模式，无法加载在线心情推荐。');
      return;
    }
    const mood = moods.find(m => m.id === id);
    if (!mood) return;
    moodLoading = true;
    try {
      const [playlists, songs] = await Promise.all([
        invoke<Card[]>('discover_cards', { query: mood.query, kind: 'playlist' }).catch(() => []),
        invoke<Card[]>('discover_cards', { query: mood.query, kind: 'song' }).catch(() => []),
      ]);
      const merged = [...playlists, ...songs].filter(
        (item, idx, arr) => arr.findIndex(other => other.id === item.id) === idx
      );
      moodResults = { ...moodResults, [id]: merged };
    } catch (reason) {
      moodError = String(reason);
    } finally {
      moodLoading = false;
    }
  }

  // Shortcuts (pinned quick cards)
  const shortcutsKey = 'next-home-shortcuts';
  const legacyShortcutsKey = 'home-shortcuts-v1';
  let shortcuts = $state<Card[]>([]);
  let pickingShortcut = $state(false);

  function loadStoredShortcuts(): Card[] {
    const out: Card[] = [];
    const seen = new Set<string>();
    for (const key of [shortcutsKey, legacyShortcutsKey]) {
      try {
        const parsed = JSON.parse(localStorage.getItem(key) ?? '[]');
        if (!Array.isArray(parsed)) continue;
        for (const item of parsed) {
          if (typeof item?.id === 'string' && typeof item?.title === 'string' && !seen.has(item.id)) {
            seen.add(item.id);
            out.push({
              id: item.id,
              kind: typeof item.kind === 'string' ? item.kind : 'song',
              title: item.title,
              detail: typeof item.detail === 'string' ? item.detail : '',
              cover: typeof item.cover === 'string' ? item.cover : '',
              ...(Array.isArray(item.coverAlternatives) ? { coverAlternatives: item.coverAlternatives } : {}),
            });
          }
        }
      } catch {}
    }
    return out.slice(0, 12);
  }

  function persistShortcuts(next: Card[]) {
    const clean = next.slice(0, 12).map(c => ({
      id: c.id,
      kind: c.kind || 'song',
      title: c.title,
      detail: c.detail || '',
      cover: c.cover || '',
      ...(c.coverAlternatives?.length ? { coverAlternatives: [...c.coverAlternatives] } : {}),
    }));
    shortcuts = clean;
    try {
      localStorage.setItem(shortcutsKey, JSON.stringify(clean));
      localStorage.removeItem(legacyShortcutsKey);
    } catch {}
  }

  function isPinnedShortcut(id: string): boolean {
    return shortcuts.some(item => item.id === id);
  }

  function toggleShortcut(card: Card) {
    if (isPinnedShortcut(card.id)) {
      persistShortcuts(shortcuts.filter(item => item.id !== card.id));
    } else {
      persistShortcuts([card, ...shortcuts]);
    }
  }

  type ShelfSettings = { pinned: string[]; hidden: string[] };
  const layoutKey = 'next-home-shelves';
  let layout = $state<ShelfSettings>({ pinned: [], hidden: [] });
  let editing = $state(false);
  const shelfKey = (section: string[]) =>
    section[0].startsWith('account-') ||
    section[0].startsWith('mixes-') ||
    section[0].startsWith('native-') ||
    section[0].startsWith('more-')
      ? 'remote:' + section[1].normalize('NFKC').trim().toLocaleLowerCase()
      : section[0];

  function editShelf(section: string[], list: keyof ShelfSettings) {
    const key = shelfKey(section);
    const active = layout[list].includes(key);
    const other = list === 'hidden' ? 'pinned' : 'hidden';
    const next = {
      ...layout,
      [list]: active ? layout[list].filter(name => name !== key) : [key, ...layout[list]].slice(0, 150),
      [other]: layout[other].filter(name => name !== key),
    };
    try {
      localStorage.setItem(layoutKey, JSON.stringify(next));
      layout = next;
    } catch {
      homeStatus = '无法保存首页排列。';
    }
  }

  function unhideShelfKey(key: string) {
    const next = { ...layout, hidden: layout.hidden.filter(name => name !== key) };
    try {
      localStorage.setItem(layoutKey, JSON.stringify(next));
      layout = next;
    } catch {
      homeStatus = '无法保存首页排列。';
    }
  }

  function showAllShelves() {
    const next = { ...layout, hidden: [] };
    try {
      localStorage.setItem(layoutKey, JSON.stringify(next));
      layout = next;
    } catch {
      homeStatus = '无法保存首页排列。';
    }
  }

  let refreshing = $state(false),
    loadingMore = $state(false),
    exhausted = $state(false);
  let extraMixes = $state<Shelf[]>([]),
    extraRecShelves = $state<Shelf[]>([]),
    extraFeatured = $state<Card[]>([]),
    extraAlbums = $state<Card[]>([]),
    releases = $state<Card[]>([]);
  let moreBatchIndex = 0;
  let accountContinuationsDone = false;
  let mixesViewOpen = $state(false),
    mixesLoading = $state(false),
    mixesError = $state(''),
    fullMixes = $state<Card[]>([]);
  let releasesViewOpen = $state(false),
    releasesLoading = $state(false),
    releasesError = $state(''),
    fullReleases = $state<Card[]>([]);
  const isMixShelf = (title: string) =>
    /mixed for you|为你推荐的合辑|為你推薦的合輯|为你混音|為你混音|个性化合辑|個人化合輯/i.test(title);
  const isReleaseShelf = (title: string) =>
    /new releases|new albums & singles|新发行|新發行|新曲上线|新曲上線|最新发行|最新發行/i.test(title);
  const isFeaturedShelf = (title: string) =>
    /featured playlists|你的精選播放清單|你的精选播放清单|精選播放清單|精选播放清单/i.test(title);
  const isAlbumsForYouShelf = (title: string) =>
    /albums for you|recommended albums|專屬推薦專輯|专属推荐专辑|为你推荐的专辑|為你推薦的專輯/i.test(title);
  const hasMixes = (rows: Shelf[]) => rows.some(s => isMixShelf(s.title));
  const hasReleases = (rows: Shelf[]) => rows.some(s => isReleaseShelf(s.title));
  const hasFeatured = (rows: Shelf[]) => rows.some(s => isFeaturedShelf(s.title));
  const hasAlbumsForYou = (rows: Shelf[]) => rows.some(s => isAlbumsForYouShelf(s.title));

  function collectedMixCards(): Card[] {
    const seen = new Set<string>();
    const merged: Card[] = [];
    const pushAll = (items: Card[]) => {
      for (const item of items) {
        if (!item?.id || seen.has(item.id)) continue;
        seen.add(item.id);
        merged.push(item);
      }
    };
    pushAll(fullMixes);
    for (const s of extraMixes) pushAll(s.items);
    for (const s of accountShelves) if (isMixShelf(s.title)) pushAll(s.items);
    return merged;
  }

  async function openMixedForYou(forceRefresh = false) {
    mixesViewOpen = true;
    releasesViewOpen = false;
    expanded = '';
    activeMood = 'all';
    mixesError = '';
    if (!forceRefresh && fullMixes.length > 0) return;
    mixesLoading = true;
    try {
      const shelves = await invoke<Shelf[]>('account_home', { mixes: true });
      const items = shelves.flatMap(s => s.items);
      if (items.length > 0) {
        fullMixes = items;
        extraMixes = shelves;
      } else if (collectedMixCards().length === 0) {
        mixesError = t('暂未获取到合辑内容，请确认已登录 YouTube Music 账号。');
      }
    } catch (e) {
      if (collectedMixCards().length === 0) {
        mixesError = e instanceof Error ? e.message : String(e);
      }
    } finally {
      mixesLoading = false;
    }
  }

  function collectedReleaseCards(): Card[] {
    const seen = new Set<string>();
    const merged: Card[] = [];
    const pushAll = (items: Card[]) => {
      for (const item of items) {
        if (!item?.id || seen.has(item.id)) continue;
        seen.add(item.id);
        merged.push(item);
      }
    };
    pushAll(fullReleases);
    pushAll(releases);
    for (const s of accountShelves) if (isReleaseShelf(s.title)) pushAll(s.items);
    return merged;
  }

  async function openNewReleases(forceRefresh = false) {
    releasesViewOpen = true;
    mixesViewOpen = false;
    expanded = '';
    activeMood = 'all';
    releasesError = '';
    if (!forceRefresh && fullReleases.length > 0) return;
    releasesLoading = true;
    try {
      const shelves = await invoke<Shelf[]>('browse_shelves', { explore: true, releases: true });
      const items = shelves.flatMap(s => s.items);
      if (items.length > 0) {
        fullReleases = items;
        releases = items;
      } else if (collectedReleaseCards().length === 0) {
        releasesError = t('暂未获取到新发行内容。');
      }
    } catch (e) {
      if (collectedReleaseCards().length === 0) {
        releasesError = e instanceof Error ? e.message : String(e);
      }
    } finally {
      releasesLoading = false;
    }
  }

  async function supplements(id: number, rows: Shelf[]) {
    let currentRows = rows;
    for (let step = 0; step < 5; step++) {
      if (id !== requestId || currentRows.length >= 16) break;
      try {
        const more = await invoke<Shelf[]>('account_home', { moreAfter: currentRows.length });
        if (id !== requestId) return;
        if (more.length > currentRows.length) {
          accountShelves = more;
          currentRows = more;
        } else {
          break;
        }
      } catch {
        break;
      }
    }
    void invoke<Shelf[]>('account_home', { mixes: true })
      .then(mixes => {
        if (id === requestId && mixes.length) extraMixes = mixes;
      })
      .catch(() => {});
    if (!hasFeatured(currentRows)) {
      const seedA = tasteProfile.artistSeeds[0] ?? seed;
      const q = seedA ? `Presenting ${seedA}` : 'Presenting anime j-pop playlist';
      void invoke<Card[]>('discover_cards', { query: q, kind: 'playlist' })
        .then(cards => {
          if (id === requestId && cards.length) extraFeatured = cards;
        })
        .catch(() => {});
    }
    if (!hasAlbumsForYou(currentRows)) {
      const seedB = tasteProfile.artistSeeds[1] ?? tasteProfile.artistSeeds[0] ?? seed;
      const q = seedB ? `${seedB} album` : 'j-pop anime album';
      void invoke<Card[]>('discover_cards', { query: q, kind: 'album' })
        .then(cards => {
          if (id === requestId && cards.length) extraAlbums = cards;
        })
        .catch(() => {});
    }
    if (!hasReleases(currentRows))
      void invoke<Shelf[]>('browse_shelves', { explore: true, releases: true })
        .then(shelves => {
          if (id === requestId) releases = shelves.flatMap(s => s.items);
        })
        .catch(() => {});
  }

  async function loadMore() {
    if (refreshing || loadingMore || exhausted) return;
    const id = requestId;
    loadingMore = true;
    homeStatus = '';
    try {
      if (!guestFeed && accountShelves.length > 0 && !accountContinuationsDone) {
        try {
          const shelves = await invoke<Shelf[]>('account_home', { moreAfter: accountShelves.length });
          if (id !== requestId) return;
          if (shelves.length > accountShelves.length) {
            accountShelves = shelves;
            return;
          }
          accountContinuationsDone = true;
        } catch {
          accountContinuationsDone = true;
        }
      }

      // Generate personalized extra discovery shelves when account continuations finish or in guest mode
      const artistA = tasteProfile.artistSeeds[moreBatchIndex % Math.max(1, tasteProfile.artistSeeds.length)] ?? '';
      const artistB = tasteProfile.artistSeeds[(moreBatchIndex + 1) % Math.max(1, tasteProfile.artistSeeds.length)] ?? '';
      const presets: { title: string; query: string; kind: string }[] = [
        {
          title: artistA ? `${artistA} ${t('精选延伸歌单')}` : t('精选心情与主题歌单'),
          query: artistA ? `${artistA} playlist mix` : 'anime j-pop playlist mix',
          kind: 'playlist',
        },
        {
          title: artistB ? `${artistB} ${t('精选专辑')}` : t('高评分精选专辑'),
          query: artistB ? `${artistB} album` : 'japanese pop album',
          kind: 'album',
        },
        {
          title: artistA ? `${artistA} ${t('Live 与翻唱现场')}` : t('热门翻唱与现场版'),
          query: artistA ? `${artistA} live cover` : 'acoustic cover live session',
          kind: 'video',
        },
        {
          title: '深挖同类好歌',
          query: tasteProfile.artistSeeds.length ? `${tasteProfile.artistSeeds.slice(0, 2).join(' ')} songs` : 'indie pop chill hits',
          kind: 'song',
        },
        {
          title: '社区热门同好收藏',
          query: artistA ? `${artistA} best songs` : 'night drive chill playlist',
          kind: 'community',
        },
      ];
      if (moreBatchIndex >= presets.length) {
        exhausted = true;
        homeStatus = '已展示全部可加载的延伸推荐。';
        return;
      }
      const spec = presets[moreBatchIndex++];
      const existingTitles = new Set([
        ...accountShelves.map(s => s.title),
        ...extraRecShelves.map(s => s.title),
      ]);
      const items = await invoke<Card[]>('discover_cards', { query: spec.query, kind: spec.kind }).catch(() => []);
      if (id !== requestId) return;
      if (items.length) {
        const title = existingTitles.has(spec.title) ? `${spec.title} #${moreBatchIndex}` : spec.title;
        extraRecShelves = [...extraRecShelves, { title, items }];
      } else if (moreBatchIndex >= presets.length) {
        exhausted = true;
      } else {
        homeStatus = '暂无更多匹配曲目，请再试一次。';
      }
    } catch (e) {
      if (id === requestId) homeStatus = String(e);
    } finally {
      loadingMore = false;
    }
  }

  let accountLoggedOut = false;

  function resetAccountFeedState(clearLibrary: boolean) {
    accountShelves = [];
    extraMixes = [];
    fullMixes = [];
    extraFeatured = [];
    extraAlbums = [];
    extraRecShelves = [];
    releases = [];
    fullReleases = [];
    playlistSeedTracks = [];
    peekedLibraryId = '';
    dailyRadioTracks = [];
    lastDailySig = '';
    dailyOffset = 0;
    communityCards = [];
    lastCommunityQuery = '';
    communityPreviews = {};
    communityStarted.clear();
    preferAccount = false;
    showGuest = false;
    homeStatus = '';
    if (clearLibrary) {
      library = [];
      snapshotTracks = {};
    }
    try {
      localStorage.removeItem('account-home-enabled');
    } catch {}
    if (isTauri()) {
      const snapshot = clearLibrary ? { homeShelves: [], playlists: [] } : { homeShelves: [] };
      void invoke('save_offline_library_snapshot', { snapshot }).catch(() => {});
    }
  }

  async function refreshAccount() {
    if (isOffline) {
      homeStatus = '';
      return;
    }
    const id = ++requestId;
    refreshing = true;
    exhausted = false;
    accountContinuationsDone = false;
    moreBatchIndex = 0;
    extraMixes = [];
    extraRecShelves = [];
    releases = [];
    homeStatus = '正在更新账号推荐…';
    try {
      const shelves = await invoke<Shelf[]>('account_home');
      if (id === requestId) {
        if (shelves.length) {
          accountLoggedOut = false;
          accountShelves = shelves;
          preferAccount = true;
          if (!isWeakNetwork) void supplements(id, shelves);
          if (isTauri()) {
            void invoke('save_offline_library_snapshot', { snapshot: { homeShelves: shelves.slice(0, 12) } }).catch(() => {});
          }
          try {
            localStorage.setItem('account-home-enabled', '1');
          } catch {}
          homeStatus = '';
        } else {
          // account_home returns [] (no error) only when no embedded YouTube Music account session exists.
          const hadAccountView = preferAccount || accountShelves.length > 0;
          accountLoggedOut = true;
          let hasBrowserLists = false;
          try {
            const raw = JSON.parse(localStorage.getItem('browser-library:lists') ?? '[]');
            hasBrowserLists = Array.isArray(raw) && raw.length > 0;
          } catch {}
          resetAccountFeedState(!hasBrowserLists);
          if (hadAccountView || (!nativeHome.length && !nativeExplore.length)) {
            void reloadGuestShelves();
          }
        }
      }
    } catch (e) {
      if (id === requestId) {
        // Cache-first: keep existing cached shelves visible instead of blanking out on weak-network timeout
        homeStatus = accountShelves.length ? '网络较弱，已继续显示缓存内容' : String(e);
      }
    } finally {
      if (id === requestId) refreshing = false;
    }
  }

  async function reloadGuestShelves() {
    if (isOffline) return;
    started.clear();
    fetched = {};
    remote = {};
    errors = {};
    nativeHome = [];
    nativeExplore = [];
    ready = false;
    const id = requestId;
    async function loadOne(explore: boolean) {
      try {
        const shelves = await invoke<Shelf[]>('browse_shelves', { explore });
        if (id !== requestId) return;
        if (explore) nativeExplore = shelves;
        else nativeHome = shelves;
        for (const shelf of shelves) {
          const key = nativeKeys(shelf);
          if (key && (!explore || !remote[key])) remote[key] = shelf.items;
        }
      } catch {}
    }
    await Promise.all([loadOne(false), loadOne(true)]);
    if (id === requestId) ready = true;
  }

  export function libraryChanged(rows: Card[], embedded: boolean) {
    library = rows.map(c => ({ ...c, kind: 'playlist', id: 'VL' + c.id }));
    accountShelves = [];
    extraMixes = [];
    fullMixes = [];
    extraFeatured = [];
    extraAlbums = [];
    extraRecShelves = [];
    releases = [];
    fullReleases = [];
    playlistSeedTracks = [];
    peekedLibraryId = '';
    dailyRadioTracks = [];
    lastDailySig = '';
    dailyOffset = 0;
    communityCards = [];
    lastCommunityQuery = '';
    communityPreviews = {};
    communityStarted.clear();
    mixesViewOpen = false;
    releasesViewOpen = false;
    expanded = '';
    activeMood = 'all';
    exhausted = false;
    accountContinuationsDone = false;
    moreBatchIndex = 0;
    requestId++;
    homeStatus = '';
    if (embedded) {
      accountLoggedOut = false;
      preferAccount = true;
      showGuest = false;
      try {
        localStorage.setItem('account-home-enabled', '1');
      } catch {}
      void refreshAccount();
    } else if (rows.length === 0) {
      accountLoggedOut = true;
      preferAccount = false;
      showGuest = true;
      try {
        localStorage.removeItem('account-home-enabled');
      } catch {}
      resetAccountFeedState(true);
      void reloadGuestShelves();
    }
  }

  const year = new Date().getFullYear();
  const sections = [
    ['again', '再听一遍'],
    ['mix', '歌曲合辑', 'playlist', 'music mixes'],
    ['cover', '翻唱与混音', 'video', 'covers remixes'],
    ['videos', '为你推荐的音乐视频', 'video', 'official music videos'],
    ['popular', '为你推荐的热门歌曲', 'song', 'top hits'],
    ['albums', '为你推荐的专辑', 'album', 'popular albums'],
    ['personal', '个性化合辑', 'playlist', 'mix'],
    ['community', '社区播放清单', 'community', 'music playlists'],
    ['old', '老歌重温', 'song', 'throwback hits'],
    ['long', '长音乐视频', 'video', 'full live concert'],
    ['new', '新曲上线', 'album', 'new releases'],
    ['fresh', '新鲜好歌', 'playlist', 'new music'],
    ['classic', '挚爱经典', 'song', 'timeless classics'],
    ['recap', 'Recap'],
  ];
  const native: Record<string, string> = {
    'song mixes': 'mix',
    'covers and remixes': 'cover',
    'music videos for you': 'videos',
    'new music videos': 'videos',
    'trending songs for you': 'popular',
    trending: 'popular',
    'quick picks': 'quick',
    'albums for you': 'albums',
    'mixed for you': 'personal',
    'forgotten favorites': 'old',
    'long music videos': 'long',
    'new releases': 'new',
    'new albums & singles': 'new',
    'fresh finds': 'fresh',
    'from the community': 'community',
    'community playlists': 'community',
    '來自社群': 'community',
    '社群播放清單': 'community',
    '社區播放清單': 'community',
    '来自社区': 'community',
    '社区播放清单': 'community',
  };
  const hasCommunity = (rows: Shelf[]) =>
    rows.some(
      s => /from the community|community playlist|來自社群|社群播放清單|社區播放清單|来自社区|社区播放清单/i.test(s.title)
    );

  let nativeHome = $state<Shelf[]>([]),
    nativeExplore = $state<Shelf[]>([]);
  let communityCards = $state<Card[]>([]);
  const nativeKeys = (shelf: Shelf) => native[shelf.title.toLowerCase().trim()];
  const publicShelves = $derived(
    [...nativeHome, ...nativeExplore].filter(
      (shelf, index, all) =>
        shelf.items.length &&
        all.findIndex(item => (nativeKeys(item) ?? item.title) === (nativeKeys(shelf) ?? shelf.title)) === index
    )
  );
  const extraShelves = $derived(
    publicShelves.filter(shelf => !sections.some(section => section[0] === nativeKeys(shelf)))
  );
  const publicSections = $derived([
    sections[0],
    ...publicShelves.map(
      shelf =>
        sections.find(section => section[0] === nativeKeys(shelf)) ?? [
          'native-' + extraShelves.indexOf(shelf),
          shelf.title === 'Take it easy' ? '休闲放松' : shelf.title,
        ]
    ),
    ...sections.slice(1).filter(section => !publicShelves.some(shelf => nativeKeys(shelf) === section[0])),
  ]);
  const coveredByAccount = (sec: string[]) => {
    const id = sec[0];
    const label = (sec[1] ?? '').trim().toLowerCase();
    return accountShelves.some(a => {
      const k = nativeKeys(a);
      if (k && k === id) return true;
      const at = a.title.trim().toLowerCase();
      if (at === label) return true;
      if (id === 'personal' && isMixShelf(a.title)) return true;
      if (id === 'new' && isReleaseShelf(a.title)) return true;
      if (id === 'albums' && isAlbumsForYouShelf(a.title)) return true;
      return false;
    });
  };
  const currentSections = $derived([
    ...(library.length ? [['library', '我的歌单']] : []),
    ...(!guestFeed
      ? [
          ...accountShelves.map((s, i) => ['account-' + i, s.title]),
          ...extraMixes
            .map((s, i) => ({ s, i }))
            .filter(({ s }) => !accountShelves.some(a => a.title.trim().toLowerCase() === s.title.trim().toLowerCase() && a.items.length >= s.items.length))
            .map(({ s, i }) => ['mixes-' + i, s.title]),
          ...(extraFeatured.length && !hasFeatured(accountShelves) ? [['account-featured', t('你的精选播放清单')]] : []),
          ...(extraAlbums.length && !hasAlbumsForYou(accountShelves) ? [['account-albums', t('专属推荐专辑')]] : []),
          ...(!hasCommunity(accountShelves) ? [['community', '社区播放清单']] : []),
          ...(releases.length && !hasReleases(accountShelves) ? [['public-releases', '新发行']] : []),
          ...publicSections.filter(sec => sec[0] !== 'again' && sec[0] !== 'community' && sec[0] !== 'recap' && !coveredByAccount(sec)),
        ]
      : []),
    ...(guestFeed ? publicSections : sections.filter(s => s[0] === 'recap')),
    ...extraRecShelves.map((s, i) => ['more-' + i, s.title]),
  ]);
  const orderedSections = $derived(
    currentSections
      .filter((section, idx, all) => all.findIndex(s => s[0] === section[0]) === idx && !layout.hidden.includes(shelfKey(section)))
      .map((section, index) => {
        const pin = layout.pinned.indexOf(shelfKey(section));
        return { section, order: pin < 0 ? layout.pinned.length + index : pin };
      })
      .sort((left, right) => left.order - right.order)
      .map(entry => entry.section)
  );

  let remote = $state<Record<string, Card[]>>({}),
    fetched = $state<Record<string, Card[]>>({}),
    errors = $state<Record<string, string>>({});
  let ready = $state(false),
    visible = $state<string[]>([]),
    expanded = $state(''),
    detail = $state<Card | null>(null),
    tracks = $state<Card[]>([]),
    loading = $state(false),
    detailError = $state('');
  let token = 0;
  let collectionArt = $state<Cover | null>(null);
  let restoringNav = false;
  export function getNavSnapshot() {
    return {
      mixesViewOpen,
      releasesViewOpen,
      activeMood,
      expanded,
      detailId: detail?.id ?? null,
      detail,
    };
  }
  export function restoreNavSnapshot(snap: {
    mixesViewOpen?: boolean;
    releasesViewOpen?: boolean;
    activeMood?: string;
    expanded?: string;
    detail?: Card | null;
  }) {
    restoringNav = true;
    try {
      mixesViewOpen = !!snap.mixesViewOpen;
      releasesViewOpen = !!snap.releasesViewOpen;
      activeMood = snap.activeMood ?? 'all';
      expanded = snap.expanded ?? '';
      if (snap.detail) {
        if (detail?.id !== snap.detail.id) {
          void openCollection(snap.detail);
        }
      } else {
        token++;
        detail = null;
        loading = false;
      }
    } finally {
      void tick().then(() => { restoringNav = false; });
    }
  }
  export function dismissTransientMenu(): boolean {
    if (openMenuId) {
      openMenuId = '';
      return true;
    }
    return false;
  }
  $effect(() => {
    void mixesViewOpen;
    void releasesViewOpen;
    void activeMood;
    void expanded;
    void detail?.id;
    if (!restoringNav) onnavchange?.();
  });

  export function showFeed() {
    token++;
    detail = null;
    mixesViewOpen = false;
    releasesViewOpen = false;
    expanded = '';
    activeMood = 'all';
    loading = false;
  }

  const recent = $derived([...history].sort((a, b) => b.last - a.last));
  const seed = $derived([...history].sort((a, b) => b.count - a.count)[0]?.song.detail.split(' • ')[0]?.trim() || '');
  const ranked = $derived(history.filter(h => h.year === year).sort((a, b) => b.annual - a.annual));

  function cards(id: string): Card[] {
    if (id === 'library') return library;
    if (id === 'public-releases') return releases;
    if (id === 'account-featured') return extraFeatured;
    if (id === 'account-albums') return extraAlbums;
    if (id === 'community') return remote['community']?.length ? remote['community'] : communityCards.length ? communityCards : fetched[cacheKey(id)] ?? [];
    if (id.startsWith('native-')) return extraShelves[Number(id.slice(7))]?.items ?? [];
    if (id.startsWith('mixes-')) return extraMixes[Number(id.slice(6))]?.items ?? [];
    if (id.startsWith('account-')) return accountShelves[Number(id.slice(8))]?.items ?? [];
    if (id.startsWith('more-')) return extraRecShelves[Number(id.slice(5))]?.items ?? [];
    if (id === 'again') return recent.map(h => h.song);
    if (id === 'recap') return ranked.map(h => h.song);
    return remote[id] ?? fetched[cacheKey(id)] ?? [];
  }

  const personalized = ['mix', 'cover', 'popular', 'old', 'personal', 'albums', 'videos', 'community'];
  function cacheKey(id: string) {
    return personalized.includes(id) ? id + '|' + seed : id;
  }

  const shortcutCandidates = $derived.by(() => {
    const pool = [
      ...library,
      ...recent.slice(0, 8).map(h => h.song),
      ...publicShelves.flatMap(s => s.items).slice(0, 12),
    ];
    return pool.filter((item, idx, arr) => arr.findIndex(x => x.id === item.id) === idx).slice(0, 16);
  });

  function isLiveItem(card: Card): boolean {
    return /\bLIVE\b|直播|24\/7/i.test(`${card.title} ${card.detail}`);
  }

  onMount(() => {
    try {
      userAlias = localStorage.getItem(aliasKey) ?? '';
    } catch {}
    try {
      const merged = loadStoredShortcuts();
      shortcuts = merged;
      if (localStorage.getItem(legacyShortcutsKey)) {
        localStorage.setItem(shortcutsKey, JSON.stringify(merged));
        localStorage.removeItem(legacyShortcutsKey);
      }
    } catch {}
    const onShortcutsSync = () => {
      shortcuts = loadStoredShortcuts();
    };
    const onPlaylistsSync = (e: Event) => {
      const cards = (e as CustomEvent<Card[]>).detail;
      if (Array.isArray(cards) && cards.length > 0) {
        library = cards.map(c => ({
          ...c,
          kind: 'playlist',
          id: c.id.startsWith('VL') ? c.id : 'VL' + c.id,
        }));
        if (detail) {
          const curBare = detail.id.replace(/^(?:VL)+/, '');
          const updated = library.find(c => c.id.replace(/^(?:VL)+/, '') === curBare);
          if (updated && updated.detail !== detail.detail) {
            detail = { ...detail, detail: updated.detail, cover: updated.cover || detail.cover };
            void openCollection(detail);
          }
        }
      }
    };
    const onPlaylistMutated = (e: Event) => {
      const id = (e as CustomEvent<{ id?: string }>).detail?.id;
      if (id && detail && detail.id.replace(/^VL/, '') === id.replace(/^VL/, '')) {
        void openCollection(detail);
      }
    };
    window.addEventListener('ytm-playlists-updated', onPlaylistsSync);
    window.addEventListener('ytm-playlist-mutated', onPlaylistMutated);
    window.addEventListener('ytm-shortcuts-updated', onShortcutsSync);
    try {
      const saved = JSON.parse(localStorage.getItem(layoutKey) ?? '{}');
      const names = (value: unknown): string[] =>
        Array.isArray(value) ? value.filter((name): name is string => typeof name === 'string').slice(0, 150) : [];
      layout = { pinned: names(saved.pinned), hidden: names(saved.hidden) };
    } catch {}
    try {
      library = JSON.parse(localStorage.getItem('browser-library:lists') ?? '[]').map((c: Card) => ({
        ...c,
        kind: 'playlist',
        id: c.id.startsWith('VL') ? c.id : 'VL' + c.id,
      }));
    } catch {}
    try {
      preferAccount = localStorage.getItem('account-home-enabled') === '1';
    } catch {}
    if (isTauri()) {
      void invoke<OfflineSnapshot>('load_offline_library_snapshot')
        .then(snap => {
          if (accountLoggedOut) return;
          if (snap?.playlistTracks && typeof snap.playlistTracks === 'object') {
            snapshotTracks = snap.playlistTracks;
          }
          if (!library.length && (preferAccount || isOffline) && Array.isArray(snap?.playlists) && snap.playlists.length) {
            library = snap.playlists.map(c => ({
              ...c,
              kind: 'playlist',
              id: c.id.startsWith('VL') ? c.id : 'VL' + c.id,
            }));
          }
          if (!accountShelves.length && (preferAccount || isOffline) && Array.isArray(snap?.homeShelves) && snap.homeShelves.length) {
            accountShelves = snap.homeShelves;
          }
        })
        .catch(() => {});
    }
    if (!isOffline) void refreshAccount();
    let live = true;
    async function load(explore: boolean) {
      if (isOffline) return;
      try {
        const shelves = await invoke<Shelf[]>('browse_shelves', { explore });
        if (!live) return;
        if (explore) nativeExplore = shelves;
        else nativeHome = shelves;
        for (const shelf of shelves) {
          const id = nativeKeys(shelf);
          if (id && (!explore || !remote[id])) remote[id] = shelf.items;
        }
      } catch {}
    }
    void Promise.all([load(false), load(true)]).then(() => {
      if (live) ready = true;
    });
    return () => {
      live = false;
      window.removeEventListener('ytm-playlists-updated', onPlaylistsSync);
      window.removeEventListener('ytm-playlist-mutated', onPlaylistMutated);
      window.removeEventListener('ytm-shortcuts-updated', onShortcutsSync);
    };
  });

  function watch(node: HTMLElement, id: string) {
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && !visible.includes(id)) {
          visible = [...visible, id];
          observer.disconnect();
        }
      },
      { rootMargin: '200px' }
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  const started = new Set<string>();
  async function fetchShelf(section: string[], key: string, artist: string) {
    if (isOffline) return;
    const [id, , kind, term] = section;
    if (started.has(key)) return;
    started.add(key);
    errors[key] = '';
    try {
      let list = await invoke<Card[]>('discover_cards', {
        query: (artist && personalized.includes(id) ? artist + ' ' : '') + term,
        kind,
      });
      if (id === 'long')
        list = list.filter(c => {
          const stamp = c.detail.match(/(?:^|\s)(\d{1,3}:\d{2}(?::\d{2})?)(?:\s|$)/)?.[1];
          return !!stamp && stamp.split(':').reduce((v, n) => 60 * v + Number(n), 0) >= 600;
        });
      fetched[key] = list;
    } catch (e) {
      errors[key] = String(e);
    }
  }

  $effect(() => {
    if (ready)
      for (const section of sections) {
        const id = section[0];
        if (
          section[2] &&
          !layout.hidden.includes(shelfKey(section)) &&
          visible.includes(id) &&
          !remote[id] &&
          (guestFeed || (id !== 'community' && !coveredByAccount(section)))
        ) {
          const shelfSeed = seed || tasteProfile.artistSeeds[0] || '';
          if (id !== 'personal' || shelfSeed) {
            void fetchShelf(section, cacheKey(id), shelfSeed);
          }
        }
      }
  });

  export function openCollection(c: Card) {
    void choose(c);
  }

  let detailFilter = $state('');
  let detailOfflineOnly = $state(false);
  let loadingMoreDetail = $state(false);
  const filteredDetailTracks = $derived.by(() => {
    const q = detailFilter.trim().toLowerCase();
    return tracks.filter(s => {
      if (detailOfflineOnly && !dlIds.has(s.id)) return false;
      if (!q) return true;
      return s.title.toLowerCase().includes(q) || (s.detail || '').toLowerCase().includes(q);
    });
  });

  async function choose(c: Card) {
    if (c.kind === 'artist' || c.id?.startsWith('UC')) {
      onopenartist?.(c.id, true);
      return;
    }
    if (!c.kind || c.kind === 'song' || c.kind === 'video') {
      onplay(c);
      return;
    }
    const t = ++token;
    detail = c;
    detailFilter = '';
    detailOfflineOnly = false;
    loadingMoreDetail = false;
    tracks = [];
    collectionArt = null;
    loading = true;
    detailError = '';
    const formatSong = (song: Card): Card => ({
      ...song,
      detail: song.detail || (c.kind === 'album' ? c.detail.split(' • ').slice(1).join(' • ') : ''),
    });
    try {
      const bareId = c.id.replace(/^VL/, '');
      const cacheKey = 'browser-library-v3:' + bareId;
      let cached: Card[] = [];
      try {
        const parsed = JSON.parse(localStorage.getItem(cacheKey) ?? '[]');
        if (Array.isArray(parsed)) cached = parsed;
      } catch {}
      if (!cached.length) {
        const fromSnap = snapshotTracks[bareId] ?? snapshotTracks['VL' + bareId] ?? snapshotTracks[c.id];
        if (Array.isArray(fromSnap) && fromSnap.length) cached = fromSnap;
      }
      if (cached.length) {
        tracks = cached.map(formatSong);
        loading = false;
      }
      if (isOffline) {
        if (!tracks.length) detailError = '当前处于离线模式，该歌单尚未缓存到本地。';
        loading = false;
        return;
      }
      let rows: Card[] = [];
      try {
        type PageRes = Cover & { headerArtist?: string; tracks: Card[]; continuation?: string | null };
        const page1 = await invoke<PageRes>('collection_page', { id: c.id });
        if (t !== token) return;
        collectionArt = page1;
        rows = page1.tracks.map(formatSong);
        if (rows.length && (!cached.length || !page1.continuation || rows.length >= cached.length)) {
          tracks = rows;
          loading = false;
        } else if (rows.length) {
          loading = false;
        }
        if (page1.continuation && rows.length) {
          loadingMoreDetail = true;
          let nextTok: string | null | undefined = page1.continuation;
          let pages = 0;
          const seen = new Set<string>();
          while (nextTok && pages < 24 && !seen.has(nextTok) && t === token) {
            seen.add(nextTok);
            try {
              const more: PageRes = await invoke<PageRes>('collection_page', {
                id: c.id,
                continuation: nextTok,
                headerArtist: page1.headerArtist || '',
              });
              if (t !== token) return;
              if (!more.tracks.length) break;
              const formatted = more.tracks.map(formatSong);
              rows = [...rows, ...formatted];
              if (!cached.length || rows.length >= cached.length) tracks = rows;
              nextTok = more.continuation;
              pages++;
            } catch { break; }
          }
          if (t === token) {
            loadingMoreDetail = false;
            if (rows.length) tracks = rows;
          }
        }
      } catch {
        rows = [];
      }
      if (t !== token) return;
      if (!rows.length && !tracks.length) {
        const accountRows = await invoke<Card[]>('account_collection', { id: c.id });
        if (t !== token) return;
        rows = accountRows.map(formatSong);
        if (rows.length) tracks = rows;
      }
      if (rows.length) {
        const bareId = c.id.replace(/^VL/, '');
        writeCollectionCache('browser-library-v3:' + bareId, rows);
        snapshotTracks = { ...snapshotTracks, [bareId]: rows };
        if (isTauri()) {
          void invoke('save_offline_playlist_tracks', { playlistId: bareId, tracks: rows, collection: c }).catch(() => {});
        }
      }
    } catch (e) {
      if (t === token && !tracks.length) detailError = String(e);
    } finally {
      if (t === token) { loading = false; loadingMoreDetail = false; }
    }
  }

  function scrollShelf(el: HTMLElement, dir: number) {
    el.closest('section')
      ?.querySelector('.rail, .community-rail')
      ?.scrollBy({ left: dir * (el.closest('section')?.clientWidth ?? 600) * 0.83, behavior: 'smooth' });
  }

  let feedEl = $state<HTMLElement | undefined>(undefined);
  let scrolled = $state(false);
  let openMenuId = $state('');

  function scrollToTop() {
    feedEl?.scrollTo({ top: 0, behavior: 'smooth' });
  }

  function isArtistCard(card: Card): boolean {
    return card.kind === 'artist' || /訂閱者|订阅者|\bsubscribers?\b/i.test(card.detail);
  }

  function isSingleTrackCard(c: Card): boolean {
    const k = (c.kind ?? '').toLowerCase();
    return (!k || k === 'song' || k === 'video') && /^[\w-]{11}$/.test(c.id);
  }

  function triggerCardMenu(coords: { x: number; y: number }, c: Card) {
    if (isSingleTrackCard(c)) showTrackContextMenu(coords, c);
    else showCollectionContextMenu(coords, c, { onOpen: () => choose(c) });
  }

  function isCommunityShelf(id: string, title: string): boolean {
    return id === 'community' || /社群|社区|community/i.test(title);
  }

  async function queueCard(card: Card, mode: 'play' | 'next' | 'append') {
    openMenuId = '';
    if (isSingleTrackCard(card)) {
      if (mode === 'play') onplay(card);
      else onqueue([card], mode);
      return;
    }
    try {
      const cached: Card[] = JSON.parse(
        localStorage.getItem('browser-library:' + card.id.replace(/^VL/, '')) ?? '[]'
      );
      let rows = cached;
      if (!rows.length) {
        const res = await invoke<{ tracks: Card[] }>('collection_details', { id: card.id });
        rows = res.tracks;
      }
      if (rows.length) onqueue(rows, mode);
    } catch {}
  }

  // Personalized taste profiling from user's own favorites, history, synced playlists & account shelves
  function isValidVideoId(id: string): boolean {
    return /^[\w-]{11}$/.test(id);
  }

  function extractCleanArtist(detail: string): string {
    const raw = (detail ?? '').split(' • ')[0]?.split(' - ')[0]?.trim() ?? '';
    if (!raw) return '';
    if (/^(播放清单|歌单|单曲|專輯|专辑|未知|歌曲|Playlist|Song|Album|Single)$/i.test(raw)) return '';
    if (/^\d[\d.,]*\s*(万|萬|亿|億)?\s*(次|views|集|首|songs)/i.test(raw)) return '';
    if (/^(LIVE|24\/7)$/i.test(raw)) return '';
    return raw;
  }

  let playlistSeedTracks = $state<Card[]>([]);
  let peekedLibraryId = '';

  function readCachedLibraryTracks(): Card[] {
    const collected: Card[] = [];
    const seen = new Set<string>();
    for (const pl of library.slice(0, 8)) {
      try {
        const rows: Card[] = JSON.parse(
          localStorage.getItem('browser-library:' + pl.id.replace(/^VL/, '')) ?? '[]'
        );
        for (const r of rows) {
          if (r?.id && isValidVideoId(r.id) && !seen.has(r.id)) {
            seen.add(r.id);
            collected.push(r);
          }
        }
      } catch {}
    }
    return collected;
  }

  const tasteProfile = $derived.by(() => {
    const cachedLib = readCachedLibraryTracks();
    const combinedSeeds: Card[] = [];
    const seenIds = new Set<string>();
    const addSeed = (c: Card | undefined) => {
      if (!c?.id || !isValidVideoId(c.id) || seenIds.has(c.id)) return;
      seenIds.add(c.id);
      combinedSeeds.push(c);
    };

    // 1. User favorites first, 2. Most played + recent history, 3. Cached library tracks, 4. Signed-in account shelves
    for (const fav of favorites) addSeed(fav);
    const rankedHistory = [...history].sort((a, b) => b.count * 3 + b.last / 1e12 - (a.count * 3 + a.last / 1e12));
    for (const h of rankedHistory) addSeed(h.song);
    for (const lt of cachedLib) addSeed(lt);
    for (const pt of playlistSeedTracks) addSeed(pt);
    if (!guestFeed) {
      for (const s of accountShelves) {
        for (const item of s.items) addSeed(item);
      }
    }

    const artists: string[] = [];
    const seenArtists = new Set<string>();
    for (const item of combinedSeeds) {
      const a = extractCleanArtist(item.detail);
      if (a && !seenArtists.has(a.toLowerCase())) {
        seenArtists.add(a.toLowerCase());
        artists.push(a);
      }
    }
    for (const pl of library) {
      const name = pl.title?.trim();
      if (
        name &&
        !/^(喜歡的音樂|喜欢的音乐|Liked Music|Watch Later)$/i.test(name) &&
        !seenArtists.has(name.toLowerCase())
      ) {
        seenArtists.add(name.toLowerCase());
        artists.push(name);
      }
    }

    const hintParts = artists.slice(0, 2);
    if (!hintParts.length && combinedSeeds.length) hintParts.push(combinedSeeds[0].title);
    return {
      seedTracks: combinedSeeds,
      artistSeeds: artists,
      seedHint: hintParts.join(' · '),
    };
  });

  // If user has playlists in library but hasn't cached tracks yet and lacks other history, peek library[0] once
  $effect(() => {
    if (!ready || !library.length || peekedLibraryId === library[0].id) return;
    if (tasteProfile.seedTracks.length >= 2) return;
    const first = library[0];
    peekedLibraryId = first.id;
    void invoke<{ tracks: Card[] }>('collection_details', { id: first.id })
      .then(res => {
        if (res?.tracks?.length) {
          playlistSeedTracks = res.tracks.filter(t => isValidVideoId(t.id)).slice(0, 25);
          writeCollectionCache('browser-library:' + first.id.replace(/^VL/, ''), res.tracks);
        }
      })
      .catch(() => {});
  });

  // Daily Discover (每日探索): radio-backed & taste-matched 8 tracks with "换一批" rotation
  let dailyRadioTracks = $state<Card[]>([]);
  let dailyRefreshing = $state(false);
  let dailyOffset = $state(0);
  let lastDailySig = '';

  async function fetchDailyDiscover(offset: number, profile: typeof tasteProfile) {
    dailyRefreshing = true;
    try {
      const recentIds = new Set(recent.slice(0, 4).map(h => h.song.id));
      const seeds = profile.seedTracks;
      let gathered: Card[] = [];

      if (seeds.length > 0) {
        const start = (offset * 2) % seeds.length;
        const picked: Card[] = [];
        for (let i = 0; i < Math.min(3, seeds.length); i++) {
          picked.push(seeds[(start + i) % seeds.length]);
        }
        const batches = await Promise.all(
          picked.map(s => invoke<Card[]>('radio_tracks', { id: s.id }).catch(() => []))
        );
        // Interleave results from different seed radios so the list blends user tastes naturally
        const maxLen = Math.max(...batches.map(b => b.length), 0);
        for (let idx = 0; idx < maxLen; idx++) {
          for (const batch of batches) {
            if (batch[idx]) gathered.push(batch[idx]);
          }
        }
      } else if (profile.artistSeeds.length > 0) {
        const term = profile.artistSeeds.slice(0, 2).join(' ');
        const found = await invoke<Card[]>('discover_cards', { query: term, kind: 'song' }).catch(() => []);
        gathered = found;
        const firstPlayable = found.find(c => isValidVideoId(c.id));
        if (firstPlayable) {
          const radio = await invoke<Card[]>('radio_tracks', { id: firstPlayable.id }).catch(() => []);
          if (radio.length) gathered = [...radio, ...found];
        }
      }

      const seen = new Set<string>();
      const preferred: Card[] = [];
      const fallback: Card[] = [];
      for (const item of gathered) {
        if (!item?.id || !isValidVideoId(item.id) || seen.has(item.id)) continue;
        if (!recommendationAllowed(item.detail, blocked)) continue;
        seen.add(item.id);
        if (recentIds.has(item.id)) fallback.push(item);
        else preferred.push(item);
      }
      const nextList = [...preferred, ...fallback].slice(0, 8);
      if (nextList.length > 0) {
        dailyRadioTracks = nextList;
      } else if (seeds.length > 0) {
        dailyRadioTracks = seeds.slice(0, 8);
      }
    } finally {
      dailyRefreshing = false;
    }
  }

  $effect(() => {
    if (!ready) return;
    const topIds = tasteProfile.seedTracks
      .slice(0, 4)
      .map(s => s.id)
      .join(',');
    const topArtists = tasteProfile.artistSeeds.slice(0, 2).join('|');
    if (!topIds && !topArtists) return;
    const sig = `${dailyOffset}::${topIds}::${topArtists}`;
    if (sig === lastDailySig) return;
    lastDailySig = sig;
    void fetchDailyDiscover(dailyOffset, tasteProfile);
  });

  const dailyTracks = $derived.by(() => {
    if (dailyRadioTracks.length >= 4) return dailyRadioTracks;
    // Before radio finishes or if sparse, show only user-owned/personalized tracks (never generic US pop charts)
    const ownPool = [
      ...dailyRadioTracks,
      ...tasteProfile.seedTracks,
    ].filter((item, idx, arr) => recommendationAllowed(item.detail, blocked) && arr.findIndex(x => x.id === item.id) === idx);
    if (ownPool.length >= 4) return ownPool.slice(0, 8);
    if (!tasteProfile.seedTracks.length && !tasteProfile.artistSeeds.length && publicShelves.length) {
      return publicShelves
        .flatMap(s => s.items)
        .filter((c, i, a) => (!c.kind || c.kind === 'song') && a.findIndex(x => x.id === c.id) === i)
        .slice(0, 8);
    }
    return ownPool;
  });

  // Eagerly fetch taste-matched Community Playlists (社区播放清单) for both account & guest modes
  let lastCommunityQuery = '';
  $effect(() => {
    if (!ready || hasCommunity(accountShelves) || remote['community']?.length) return;
    const baseQuery =
      tasteProfile.artistSeeds.length > 0
        ? `${tasteProfile.artistSeeds.slice(0, 2).join(' ')} playlist`
        : 'best music playlists';
    if (baseQuery === lastCommunityQuery && communityCards.length > 0) return;
    lastCommunityQuery = baseQuery;

    void (async () => {
      try {
        let items = await invoke<Card[]>('discover_cards', { query: baseQuery, kind: 'community' }).catch(() => []);
        if (items.length < 4) {
          const extra = await invoke<Card[]>('discover_cards', { query: baseQuery, kind: 'playlist' }).catch(() => []);
          items = [...items, ...extra].filter(
            (c, i, arr) => arr.findIndex(x => x.id === c.id) === i
          );
        }
        if (items.length) communityCards = items;
      } catch {}
    })();
  });

  // Community playlist track previews (up to 6 playlists, 3 tracks each)
  let communityPreviews = $state<Record<string, Card[]>>({});
  const communityStarted = new Set<string>();

  function loadCommunityPreview(card: Card) {
    if (!card?.id || communityStarted.has(card.id)) return;
    communityStarted.add(card.id);
    try {
      const cached: Card[] = JSON.parse(
        localStorage.getItem('browser-library:' + card.id.replace(/^VL/, '')) ?? '[]'
      );
      if (cached.length) {
        communityPreviews = { ...communityPreviews, [card.id]: cached.slice(0, 3) };
        return;
      }
    } catch {}
    if (!card.kind || card.kind === 'song') return;
    void invoke<{ tracks: Card[] }>('collection_details', { id: card.id })
      .then(res => {
        if (res?.tracks?.length) {
          communityPreviews = { ...communityPreviews, [card.id]: res.tracks.slice(0, 3) };
        }
      })
      .catch(() => {});
  }

  $effect(() => {
    for (const card of communityCards.slice(0, 6)) loadCommunityPreview(card);
    for (const section of orderedSections) {
      if (!isCommunityShelf(section[0], section[1])) continue;
      const list = cards(section[0]).slice(0, 6);
      for (const card of list) loadCommunityPreview(card);
    }
  });
</script>

<svelte:window
  onclick={e => {
    if (openMenuId && !(e.target as HTMLElement | null)?.closest('.tile-menu-wrap')) {
      openMenuId = '';
    }
  }}
/>

{#snippet tileMenu(c: Card)}
  <div class="tile-menu-wrap">
    <button
      class="tile-menu-btn"
      class:open={openMenuId === c.id}
      class:pinned={isPinnedShortcut(c.id)}
      title={t('更多操作')}
      aria-label={'更多操作 ' + c.title}
      aria-expanded={openMenuId === c.id}
      onclick={e => {
        e.stopPropagation();
        openMenuId = openMenuId === c.id ? '' : c.id;
      }}
    >
      <Ellipsis size={14} />
    </button>
    {#if openMenuId === c.id}
      <div class="tile-popover" role="menu">
        <button
          role="menuitem"
          onclick={() => {
            toggleShortcut(c);
            openMenuId = '';
          }}
        >
          <Pin size={13} />
          <span>{t(isPinnedShortcut(c.id) ? '从捷径移除' : '固定到捷径')}</span>
        </button>
        {#if isSingleTrackCard(c) || c.kind === 'playlist' || c.kind === 'album'}
          <button role="menuitem" onclick={() => void queueCard(c, 'next')}>
            <Play size={13} />
            <span>{t('下一首播放')}</span>
          </button>
          <button role="menuitem" onclick={() => void queueCard(c, 'append')}>
            <ListPlus size={13} />
            <span>{t('加入待播清单')}</span>
          </button>
        {/if}
        {#if onfavorite && isSingleTrackCard(c)}
          <button
            role="menuitem"
            onclick={() => {
              onfavorite(c);
              openMenuId = '';
            }}
          >
            <Heart size={13} />
            <span>{t(favoriteIds.has(c.id) ? '取消喜欢' : '添加到喜欢的音乐')}</span>
          </button>
        {/if}
      </div>
    {/if}
  </div>
{/snippet}

{#if detail}
  <div class="collection">
    <button
      class="back"
      onclick={() => {
        if (onback) {
          onback();
        } else {
          token++;
          detail = null;
        }
      }}
    >
      {t('‹ 返回首页')}
    </button>
    <header class="collection-heading">
      <span class="playlist-glow" aria-hidden="true"><Artwork item={collectionArt ?? detail} /></span>
      <span class="collection-cover">
        <Artwork
          item={collectionArt?.cover ? collectionArt : detail}
          fallback={collectionArt?.cover ? detail : tracks.find(track => track.cover)}
          eager
        />
      </span>
      <div>
        <small>{t(detail.kind === 'album' ? '专辑' : '歌单')}</small>
        <h1>{detail.title}</h1>
        {#if detail.detail && onopenartist}
          <button
            class="artist-link-inline"
            onclick={() => onopenartist(detail?.artistId || detail!.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!detail?.artistId)}
          >{detail.detail}</button>
        {:else}
          <p>{detail.detail}</p>
        {/if}
      </div>
    </header>
    {#if jump && current}<TrackJump />{/if}
    {#if loading}
      <p>{t('正在加载曲目…')}</p>
    {:else if detailError}
      <p role="alert">{t(detailError)} <button onclick={() => detail && choose(detail)}>{t('重试')}</button></p>
    {:else if !tracks.length}
      <p>{t('此合辑暂无可用曲目。')}</p>
    {:else}
      <CollectionActions
        {busy}
        {downloading}
        {batchProgress}
        {onCancelDownload}
        {isOffline}
        translate={t}
        offlineOnly={detailOfflineOnly}
        onToggleOfflineOnly={() => { detailOfflineOnly = !detailOfflineOnly; }}
        offlineCount={tracks.filter(tr => dlIds.has(tr.id)).length}
        totalCount={tracks.length}
        play={() => onqueue(filteredDetailTracks, 'play')}
        shuffle={() => onqueue(filteredDetailTracks, 'play', undefined, true)}
        next={() => onqueue(filteredDetailTracks, 'next')}
        append={() => onqueue(filteredDetailTracks, 'append')}
        download={() => ondownload(tracks)}
      />
      <div style="display:flex;align-items:center;gap:10px;margin:8px 0 10px">
        <input
          type="search"
          placeholder={t('在歌单内搜索歌曲或歌手…')}
          bind:value={detailFilter}
          style="flex:1;max-width:360px;font:inherit;font-size:13px;padding:7px 12px;background:var(--card);color:inherit;border:1px solid var(--border);border-radius:999px;outline:none"
        />
        <small style="font-size:12px;color:var(--muted);white-space:nowrap">
          {detailFilter.trim() || detailOfflineOnly ? `${filteredDetailTracks.length} / ${tracks.length}` : `${tracks.length}`}{loadingMoreDetail ? ` · ${t('正在加载更多…')}` : ''}
        </small>
      </div>
      {#if !filteredDetailTracks.length && detailOfflineOnly}
        <p>{t('此歌单中暂无已离线的歌曲。')}</p>
      {:else}
      <ol>
        {#each filteredDetailTracks as song, i}
          {@const isDownloaded = dlIds.has(song.id)}
          <li data-playing-row={song.id === current} class:offline-unavailable={isOffline && !isDownloaded}>
            <button use:prefetchSong={isOffline || isWeakNetwork ? null : song.id} use:contextTrigger={() => coords => showTrackContextMenu(coords, song)} disabled={busy} onclick={() => onqueue(filteredDetailTracks, 'play', i)}>
              <small>{i + 1}</small>
              <span class="song-cover"><Artwork item={song} fallback={detail} /></span>
              <strong class="detail-track-title">{song.title}{#if isDownloaded}<span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>{/if}</strong>
              {#if song.detail && onopenartist}
                <span
                  class="artist-span-link"
                  role="button"
                  tabindex="0"
                  onclick={e => {
                    e.stopPropagation();
                    onopenartist(song.artistId || song.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!song.artistId, /^[\w-]{11}$/.test(song.id) ? song.id : undefined);
                  }}
                  onkeydown={e => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      e.stopPropagation();
                      onopenartist(song.artistId || song.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!song.artistId, /^[\w-]{11}$/.test(song.id) ? song.id : undefined);
                    }
                  }}
                >{song.detail}</span>
              {:else}
                <span>{song.detail}</span>
              {/if}
              <Play size={16} />
            </button>
          </li>
        {/each}
      </ol>
      {/if}
    {/if}
  </div>
{:else}
  <div class="home-shell">
    <div
      class="feed"
      bind:this={feedEl}
      onscroll={() => (scrolled = (feedEl?.scrollTop ?? 0) > 200)}
    >
    <!-- Hero Greeting Header matching Limusic -->
    <div class="hero-header">
      <div class="hero-left">
        <button
          class="hero-avatar"
          title={t('点击设置首页昵称')}
          onclick={() => {
            aliasDraft = userAlias;
            editingAlias = !editingAlias;
          }}
        >
          {#if accountProfile?.avatar}
            <img src={accountProfile.avatar} alt="" referrerpolicy="no-referrer" style="width:100%;height:100%;object-fit:cover" />
          {:else if recent[0]?.song?.cover}
            <Artwork item={recent[0].song} />
          {:else}
            <AudioLines size={20} />
          {/if}
        </button>
        {#if editingAlias}
          <form
            class="alias-form"
            onsubmit={e => {
              e.preventDefault();
              saveAlias();
            }}
          >
            <input
              type="text"
              placeholder={t('输入昵称（留空取消）')}
              bind:value={aliasDraft}
              maxlength="32"
              aria-label="首页昵称"
            />
            <button class="pill" type="submit">{t('确定')}</button>
            <button class="pill" type="button" onclick={() => (editingAlias = false)}>{t('取消')}</button>
          </form>
        {:else}
          <h1 class="hero-greeting">{greetingText}</h1>
        {/if}
      </div>

      <div class="hero-actions">
        {#if onhistory}
          <button class="icon-circle" title={t('最近播放')} aria-label="最近播放" onclick={onhistory}>
            <History size={18} />
          </button>
        {/if}
        {#if preferAccount}
          <button
            class="pill-subtle"
            aria-pressed={mixesViewOpen}
            onclick={() => (mixesViewOpen ? (mixesViewOpen = false) : void openMixedForYou())}
          >
            <Radio size={14} />
            <span>{t('为你推荐的合辑')}</span>
          </button>
          <button
            class="icon-circle"
            title={t('刷新账号推荐')}
            aria-label="刷新账号推荐"
            disabled={refreshing || loadingMore}
            onclick={() => {
              showGuest = false;
              void refreshAccount();
            }}
          >
            <RefreshCw size={17} />
          </button>
          {#if !guestMode}
          <button
            class="pill-subtle"
            aria-pressed={showGuest}
            onclick={() => (showGuest = !showGuest)}
          >
            {t(showGuest ? '账号推荐' : '游客推荐')}
          </button>
          {/if}
        {/if}
      </div>
    </div>

    <!-- Mood Filter Chips Bar (sticky on scroll) -->
    {#if isOffline}
      <section class="offline-home-card" aria-label={t('离线模式')}>
        <div class="offline-home-head">
          <div class="offline-home-title">
            <WifiOff size={18} />
            <div>
              <strong>{t('当前处于离线模式')}</strong>
              <small>{t(`已为你展示 ${downloads.length} 首已下载歌曲、${library.length} 个缓存歌单与本机收藏`)}</small>
            </div>
          </div>
          {#if onOpenOfflineLibrary}
            <button class="pill-subtle" onclick={onOpenOfflineLibrary}>
              <Download size={14} />
              <span>{t('已下载曲库')} ({downloads.length})</span>
            </button>
          {/if}
        </div>
        {#if downloads.length}
          <div class="offline-quick-grid">
            {#each downloads.slice(0, 12) as song, idx (song.id)}
              <button
                class="offline-quick-item"
                disabled={busy}
                use:contextTrigger={() => coords => showTrackContextMenu(coords, song)}
                onclick={() => onqueue(downloads, 'play', idx)}
              >
                <span class="offline-quick-art"><Artwork item={song} /></span>
                <span class="offline-quick-meta">
                  <strong>{song.title}</strong>
                  <small>{song.detail}</small>
                </span>
                <span class="offline-badge"><CheckCircle2 size={11} /> {t('已离线')}</span>
              </button>
            {/each}
          </div>
        {:else}
          <p class="offline-empty-hint">{t('暂无已下载歌曲。联网后可在任意歌单中点击「全部下载离线」。')}</p>
        {/if}
      </section>
    {/if}
    <div class="mood-bar" class:stuck={scrolled} role="tablist" aria-label="心情与场景筛选">
      <button
        class="mood-grid-btn"
        class:active={editing || layout.hidden.length > 0}
        aria-expanded={editing}
        title={t('管理主页分类（显示/隐藏/置顶）')}
        aria-label="管理主页分类"
        onclick={() => (editing = !editing)}
      >
        <LayoutGrid size={15} />
        <span>{t('管理分类')}</span>
        {#if layout.hidden.length > 0}
          <em class="hidden-count">{layout.hidden.length}</em>
        {/if}
      </button>

      <div class="mood-chips">
        {#each moods as mood (mood.id)}
          <button
            role="tab"
            aria-selected={activeMood === mood.id}
            class="mood-chip"
            class:selected={activeMood === mood.id}
            onclick={() => void selectMood(mood.id)}
          >
            {t(mood.label)}
          </button>
        {/each}
      </div>
    </div>

    {#if editing}
      {@const currentKeys = new Set(currentSections.map(s => shelfKey(s)))}
      {@const extraHiddenKeys = layout.hidden.filter(k => !currentKeys.has(k) && k.startsWith('remote:'))}
      <div class="shelf-settings-wrap" aria-label="主页分类设置">
        <div class="shelf-settings-head">
          <strong>{t('主页分类显示设置')}</strong>
          <small>{t('关闭不需要的分类后立即隐藏，可随时重新开启')}</small>
          <div class="shelf-settings-actions">
            {#if layout.hidden.length > 0}
              <button type="button" class="pill-btn" onclick={showAllShelves}>{t('全部显示')}</button>
            {/if}
            <button type="button" class="pill-btn primary" onclick={() => (editing = false)}>{t('完成')}</button>
          </div>
        </div>
        <div class="shelf-settings">
          {#each currentSections as section (section[0])}
            {@const key = shelfKey(section)}
            {@const isHidden = layout.hidden.includes(key)}
            <div class:is-hidden={isHidden}>
              <label class="shelf-toggle">
                <input
                  type="checkbox"
                  checked={!isHidden}
                  onchange={() => editShelf(section, 'hidden')}
                />
                <span title={t(section[1])}>{t(section[1])}</span>
              </label>
              <button
                type="button"
                aria-pressed={layout.pinned.includes(key)}
                disabled={isHidden}
                onclick={() => editShelf(section, 'pinned')}
                title={t('置顶分类')}
              >
                <Pin size={13} />
                {t(layout.pinned.includes(key) ? '已置顶' : '置顶')}
              </button>
            </div>
          {/each}
          {#each extraHiddenKeys as hk (hk)}
            <div class="is-hidden">
              <label class="shelf-toggle">
                <input type="checkbox" checked={false} onchange={() => unhideShelfKey(hk)} />
                <span title={hk.slice(7)}>{hk.slice(7)}</span>
              </label>
              <button type="button" onclick={() => unhideShelfKey(hk)}>{t('恢复显示')}</button>
            </div>
          {/each}
        </div>
      </div>
    {/if}

    {#if guestMode}
      <p class="status-note">{t('游客模式已开启：当前展示公共推荐，不记录听歌与搜索历史')}</p>
    {:else if showGuest}
      <p class="status-note">{t('正在浏览游客推荐')}</p>
    {/if}
    {#if homeStatus && !showGuest && !guestMode}<p class="status-note" role="status">{t(homeStatus)}</p>{/if}

    <!-- Mixed for You Full Grid View -->
    {#if mixesViewOpen}
      {@const mixItems = collectedMixCards().filter(card => recommendationAllowed(card.detail, blocked))}
      <section class="expanded mixes-page">
        <header>
          <div class="sec-title">
            <Radio size={18} />
            <h2>{t('为你推荐的合辑')}</h2>
          </div>
          <div class="controls">
            <button disabled={mixesLoading} onclick={() => void openMixedForYou(true)}>
              {t(mixesLoading ? '刷新中…' : '刷新')}
            </button>
            <button onclick={() => (mixesViewOpen = false)}>{t('返回全部推荐')}</button>
          </div>
        </header>
        {#if mixesLoading && !mixItems.length}
          <div class="loading-shelf" role="status" aria-label={t('正在读取…')}>
            <div class="rail" aria-hidden="true">
              {#each Array(12) as _, n (n)}
                <span class="tile"><span class="art"></span><strong></strong><small></small></span>
              {/each}
            </div>
          </div>
        {:else if mixesError && !mixItems.length}
          <p role="alert">{t(`加载失败：${mixesError}`)}</p>
        {:else if !mixItems.length}
          <p class="status-note">{t('暂未获取到合辑内容，请确认已登录 YouTube Music 账号。')}</p>
        {:else}
          <div class="rail">
            {#each mixItems as c (c.id)}
              <div class="tile-wrap">
                <button
                  class="tile"
                  use:contextTrigger={() => coords => triggerCardMenu(coords, c)}
                  disabled={busy}
                  onclick={() => choose(c)}
                >
                  <span class="art">
                    <Artwork item={c} />
                    <span class="play-fab"><Play size={20} fill="currentColor" /></span>
                  </span>
                  <strong>{c.title}</strong>
                  <small>{c.detail}</small>
                </button>
                {@render tileMenu(c)}
              </div>
            {/each}
          </div>
        {/if}
      </section>
    <!-- New Releases Full Grid View -->
    {:else if releasesViewOpen}
      {@const releaseItems = collectedReleaseCards().filter(card => recommendationAllowed(card.detail, blocked))}
      <section class="expanded mixes-page">
        <header>
          <div class="sec-title">
            <Disc3 size={18} />
            <h2>{t('最新发行')}</h2>
          </div>
          <div class="controls">
            <button disabled={releasesLoading} onclick={() => void openNewReleases(true)}>
              {t(releasesLoading ? '刷新中…' : '刷新')}
            </button>
            <button onclick={() => (releasesViewOpen = false)}>{t('返回全部推荐')}</button>
          </div>
        </header>
        {#if releasesLoading && !releaseItems.length}
          <div class="loading-shelf" role="status" aria-label={t('正在读取…')}>
            <div class="rail" aria-hidden="true">
              {#each Array(12) as _, n (n)}
                <span class="tile"><span class="art"></span><strong></strong><small></small></span>
              {/each}
            </div>
          </div>
        {:else if releasesError && !releaseItems.length}
          <p role="alert">{t(`加载失败：${releasesError}`)}</p>
        {:else if !releaseItems.length}
          <p class="status-note">{t('暂未获取到新发行内容。')}</p>
        {:else}
          <div class="rail">
            {#each releaseItems as c (c.id)}
              <div class="tile-wrap">
                <button
                  class="tile"
                  use:contextTrigger={() => coords => triggerCardMenu(coords, c)}
                  disabled={busy}
                  onclick={() => choose(c)}
                >
                  <span class="art">
                    <Artwork item={c} />
                    <span class="play-fab"><Play size={20} fill="currentColor" /></span>
                  </span>
                  <strong>{c.title}</strong>
                  <small>{c.detail}</small>
                </button>
                {@render tileMenu(c)}
              </div>
            {/each}
          </div>
        {/if}
      </section>
    <!-- Mood Filtered View when a specific mood is selected -->
    {:else if activeMood !== 'all'}
      {@const currentMoodLabel = moods.find(m => m.id === activeMood)?.label ?? ''}
      {@const moodList = (moodResults[activeMood] ?? []).filter(card => recommendationAllowed(card.detail, blocked))}
      <section class="expanded">
        <header>
          <h2>{t(currentMoodLabel)} · {t('精选推荐')}</h2>
          <div class="controls">
            <button onclick={() => void selectMood('all')}>{t('返回全部推荐')}</button>
          </div>
        </header>
        {#if moodLoading}
          <div class="loading-shelf" role="status" aria-label="正在加载分类推荐">
            <div class="rail" aria-hidden="true">
              {#each Array(5) as _, n (n)}
                <span class="tile"><span class="art"></span><strong></strong><small></small></span>
              {/each}
            </div>
          </div>
        {:else if moodError}
          <p role="alert">{t('加载失败：')}{moodError}</p>
        {:else if !moodList.length}
          <p class="status-note">{t('暂未获取到该心情分类的推荐内容。')}</p>
        {:else}
          <div class="rail">
            {#each moodList as c (c.id)}
              {@const artist = isArtistCard(c)}
              <div class="tile-wrap">
                <button
                  class="tile"
                  class:artist-tile={artist}
                  use:prefetchSong={!c.kind || c.kind === 'song' ? c.id : null}
                  use:contextTrigger={() => coords => triggerCardMenu(coords, c)}
                  disabled={busy}
                  onclick={() => choose(c)}
                >
                  <span class="art" class:circular={artist}>
                    <Artwork item={c} />
                    {#if isLiveItem(c)}<span class="live-badge"><i></i>LIVE</span>{/if}
                    <span class="play-fab"><Play size={20} fill="currentColor" /></span>
                  </span>
                  <strong>{c.title}</strong>
                  {#if c.detail && onopenartist && (!c.kind || c.kind === 'song' || c.kind === 'video' || c.kind === 'album')}
                    <small
                      class="artist-span-link"
                      role="button"
                      tabindex="0"
                      onclick={e => {
                        e.stopPropagation();
                        onopenartist(c.artistId || c.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!c.artistId, (!c.kind || c.kind === 'song' || c.kind === 'video') && /^[\w-]{11}$/.test(c.id) ? c.id : undefined);
                      }}
                      onkeydown={e => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          e.stopPropagation();
                          onopenartist(c.artistId || c.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!c.artistId, (!c.kind || c.kind === 'song' || c.kind === 'video') && /^[\w-]{11}$/.test(c.id) ? c.id : undefined);
                        }
                      }}
                    >{c.detail}</small>
                  {:else}
                    <small>{c.detail}</small>
                  {/if}
                </button>
                {@render tileMenu(c)}
              </div>
            {/each}
          </div>
        {/if}
      </section>
    {:else}
      <!-- Shortcuts (捷径) Section -->
      <section class="home-section">
        <header class="compact-head">
          <div class="sec-title">
            <PanelsTopLeft size={16} />
            <h2>{t('捷径')}</h2>
          </div>
          {#if shortcuts.length}
            <button class="subtle-link" onclick={() => (pickingShortcut = !pickingShortcut)}>
              {t(pickingShortcut ? '完成' : '+ 新增捷径')}
            </button>
          {/if}
        </header>

        {#if !shortcuts.length}
          <button
            class="shortcut-empty"
            onclick={() => (pickingShortcut = !pickingShortcut)}
          >
            <span class="shortcut-plus"><Plus size={18} /></span>
            <span class="shortcut-empty-text">
              <strong>{t('新增捷径')}</strong>
              <small>{t('将您最常听的内容放在首页，点击一下即可播放。可固定任意卡片，或从歌单与最近播放中选取。')}</small>
            </span>
          </button>
        {:else}
          <div class="shortcuts-grid">
            {#each shortcuts as item (item.id)}
              <div class="shortcut-tile-wrap">
                <button
                  class="shortcut-tile"
                  use:prefetchSong={!item.kind || item.kind === 'song' ? item.id : null}
                  use:contextTrigger={() => coords => triggerCardMenu(coords, item)}
                  disabled={busy}
                  onclick={() => choose(item)}
                >
                  <span class="sc-cover"><Artwork item={item} /></span>
                  <span class="sc-text">
                    <strong>{item.title}</strong>
                    <small>{item.detail || t(item.kind === 'playlist' ? '歌单' : '歌曲')}</small>
                  </span>
                </button>
                <button
                  class="sc-remove"
                  title={t('移除捷径')}
                  aria-label={'移除捷径 ' + item.title}
                  onclick={() => toggleShortcut(item)}
                >
                  <X size={13} />
                </button>
              </div>
            {/each}
            <button
              class="shortcut-add-mini"
              title={t('添加更多捷径')}
              onclick={() => (pickingShortcut = !pickingShortcut)}
            >
              <Plus size={18} />
              <span>{t('添加')}</span>
            </button>
          </div>
        {/if}

        {#if pickingShortcut}
          <div class="shortcut-picker" role="region" aria-label="选择要固定到捷径的项目">
            <div class="picker-head">
              <strong>{t('从歌单、最近播放或推荐中选取固定到捷径：')}</strong>
              <button class="subtle-link" onclick={() => (pickingShortcut = false)}>{t('关闭')}</button>
            </div>
            {#if !shortcutCandidates.length}
              <p class="status-note">{t('播放歌曲或同步歌单后，即可在此选取固定到首页。')}</p>
            {:else}
              <div class="picker-grid">
                {#each shortcutCandidates as cand (cand.id)}
                  {@const active = isPinnedShortcut(cand.id)}
                  <button
                    class="picker-item"
                    class:active
                    onclick={() => toggleShortcut(cand)}
                  >
                    <span class="pk-art"><Artwork item={cand} /></span>
                    <span class="pk-name">{cand.title}</span>
                    <span class="pk-state">{t(active ? '已固定' : '+ 固定')}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </section>

      <!-- Continue Listening (继续收听) Section -->
      {#if recent.length > 0}
        <section class="home-section">
          <header class="compact-head">
            <div class="sec-title">
              <CornerDownLeft size={16} />
              <h2>{t('继续收听')}</h2>
            </div>
          </header>
          <div class="continue-rail">
            {#each recent.slice(0, 8) as entry (entry.song.id)}
              <button
                class="continue-card"
                use:prefetchSong={entry.song.id}
                use:contextTrigger={() => coords => showTrackContextMenu(coords, entry.song)}
                disabled={busy}
                onclick={() => onplay(entry.song)}
              >
                <span class="continue-art">
                  <Artwork item={entry.song} />
                  <span class="continue-play"><Play size={15} fill="currentColor" /></span>
                </span>
                <span class="continue-info">
                  <strong>{entry.song.title}</strong>
                  <small>{entry.song.detail}</small>
                </span>
              </button>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Relive Favorites (重温旧爱) Section -->
      {#if favorites.length > 0}
        <section class="home-section">
          <header class="compact-head">
            <div class="sec-title">
              <Heart size={16} />
              <h2>{t('重温旧爱')}</h2>
            </div>
          </header>
          <div class="revisit-grid">
            {#each favorites.slice(0, 6) as fav (fav.id)}
              <div class="revisit-row">
                <button
                  class="revisit-play"
                  use:prefetchSong={fav.id}
                  use:contextTrigger={() => coords => showTrackContextMenu(coords, fav)}
                  disabled={busy}
                  onclick={() => onplay(fav)}
                >
                  <span class="revisit-art">
                    <Artwork item={fav} />
                    <span class="continue-play"><Play size={14} fill="currentColor" /></span>
                  </span>
                  <span class="revisit-text">
                    <strong>{fav.title}</strong>
                    <small>{fav.detail}</small>
                  </span>
                </button>
                {#if onfavorite}
                  <button
                    class="row-icon-btn liked"
                    title={t('取消喜欢')}
                    aria-label={'取消喜欢 ' + fav.title}
                    onclick={() => onfavorite(fav)}
                  >
                    <Heart size={14} fill="currentColor" />
                  </button>
                {/if}
                {@render tileMenu(fav)}
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Daily Discover (每日探索) 2x4 Showcase -->
      {#if dailyTracks.length >= 4}
        <section class="home-section discover-section">
          <header>
            <div class="sec-title">
              <Sparkles size={17} />
              <h2>{t('每日探索')}</h2>
              {#if tasteProfile.seedHint}
                <span class="taste-badge" title={t('根据你收藏、常听曲目及歌单生成')}>{t(`基于「${tasteProfile.seedHint}」`)}</span>
              {/if}
            </div>
            <div class="discover-actions">
              <button
                class="pill-subtle-btn"
                disabled={busy || dailyRefreshing}
                onclick={() => (dailyOffset += 1)}
              >
                <RefreshCw size={13} class={dailyRefreshing ? 'spinning' : ''} />
                <span>{t(dailyRefreshing ? '刷新中…' : '换一批')}</span>
              </button>
              <button class="pill-play-all" disabled={busy} onclick={() => onqueue(dailyTracks, 'play')}>
                <Play size={13} fill="currentColor" />
                <span>{t('全部播放')}</span>
              </button>
            </div>
          </header>
          <div class="discover-split">
            <button
              class="discover-mix-card"
              disabled={busy}
              onclick={() => onqueue(dailyTracks, 'play')}
            >
              <span class="discover-mix-art">
                <Artwork item={dailyTracks[0]} />
                <span class="discover-mix-overlay">Discover Mix</span>
                <span class="play-fab"><Play size={22} fill="currentColor" /></span>
              </span>
              <strong>{t('探索合辑')}</strong>
              <small>
                {dailyTracks
                  .slice(0, 2)
                  .map(s => s.detail.split(' • ')[0])
                  .filter(Boolean)
                  .join('、') || t('每日为你精选新声')}
              </small>
            </button>

            <div class="discover-grid">
              {#each dailyTracks as track, idx (track.id)}
                <div class="discover-row">
                  <button
                    class="discover-row-main"
                    use:prefetchSong={track.id}
                    use:contextTrigger={() => coords => showTrackContextMenu(coords, track)}
                    disabled={busy}
                    onclick={() => onqueue(dailyTracks, 'play', idx)}
                  >
                    <span class="discover-idx">{idx + 1}</span>
                    <span class="discover-thumb">
                      <Artwork item={track} />
                      <span class="continue-play"><Play size={13} fill="currentColor" /></span>
                    </span>
                    <span class="discover-meta">
                      <strong>{track.title}</strong>
                      <small>{track.detail}</small>
                    </span>
                  </button>
                  {#if onfavorite}
                    {@const liked = favoriteIds.has(track.id)}
                    <button
                      class="row-icon-btn"
                      class:liked
                      title={t(liked ? '取消喜欢' : '喜欢')}
                      aria-label={t(liked ? '取消喜欢' : '喜欢') + ' ' + track.title}
                      onclick={() => onfavorite(track)}
                    >
                      <Heart size={14} fill={liked ? 'currentColor' : 'none'} />
                    </button>
                  {/if}
                  {@render tileMenu(track)}
                </div>
              {/each}
            </div>
          </div>
        </section>
      {/if}

      {#if !ready && !publicShelves.length && !accountShelves.length}
        <div class="loading-shelf" aria-label="正在加载推荐" role="status">
          <div class="rail" aria-hidden="true">
            {#each Array(5) as _, n (n)}
              <span class="tile"><span class="art"></span><strong></strong><small></small></span>
            {/each}
          </div>
        </div>
      {/if}

      {#each orderedSections.filter(s => !expanded || s[0] === expanded) as section (section[0])}
        {@const id = section[0]}
        {@const list = ['library', 'again', 'recap'].includes(id)
          ? cards(id)
          : cards(id).filter(card => recommendationAllowed(card.detail, blocked))}
        {@const key = cacheKey(id)}
        {@const isCommunity = isCommunityShelf(id, section[1])}
        {#if list.length}
          <section class:expanded={expanded === id}>
            <header>
              <div class="sec-title">
                {#if id === 'new' || id === 'public-releases'}<Disc3 size={17} />
                {:else if id === 'mix' || id === 'personal'}<Radio size={17} />
                {/if}
                <h2>{t(section[1])}</h2>
              </div>
              {#if list.length > 1}
                <div class="controls">
                  <button onclick={() => {
                    if (isMixShelf(section[1]) || id.startsWith('mixes-')) void openMixedForYou();
                    else if (isReleaseShelf(section[1]) || id === 'public-releases' || id === 'new') void openNewReleases();
                    else expanded = expanded === id ? '' : id;
                  }}>
                    {expanded === id ? t('收起') : t('查看全部 ›')}
                  </button>
                  {#if expanded !== id}
                    <button
                      class="icon"
                      aria-label={section[1] + '，向左滚动'}
                      onclick={e => scrollShelf(e.currentTarget, -1)}
                    >
                      <ChevronLeft size={17} />
                    </button>
                    <button
                      class="icon"
                      aria-label={section[1] + '，向右滚动'}
                      onclick={e => scrollShelf(e.currentTarget, 1)}
                    >
                      <ChevronRight size={17} />
                    </button>
                  {/if}
                </div>
              {/if}
            </header>

            {#if isCommunity && expanded !== id}
              <div class="community-rail">
                {#each list as c (c.id)}
                  {@const previews = communityPreviews[c.id] ?? []}
                  <div class="community-card">
                    <div class="community-card-top">
                      {@render tileMenu(c)}
                    </div>
                    <button
                      class="community-header-btn"
                      disabled={busy}
                      use:contextTrigger={() => coords => showCollectionContextMenu(coords, c, { tracks: previews, onOpen: () => choose(c) })}
                      onclick={() => choose(c)}
                    >
                      <span class="community-cover"><Artwork item={c} /></span>
                      <strong>{c.title}</strong>
                      <small>{c.detail}</small>
                    </button>
                    {#if previews.length}
                      <div class="community-tracks">
                        {#each previews as sub, subIdx (sub.id + ':' + subIdx)}
                          <button
                            class="community-subtrack"
                            use:prefetchSong={sub.id}
                            use:contextTrigger={() => coords => showTrackContextMenu(coords, sub)}
                            disabled={busy}
                            onclick={() => onplay(sub)}
                          >
                            <span class="sub-cover"><Artwork item={sub} fallback={c} /></span>
                            <span class="sub-text">
                              <strong>{sub.title}</strong>
                              <small>{sub.detail}</small>
                            </span>
                          </button>
                        {/each}
                      </div>
                    {/if}
                    <div class="community-actions">
                      <button
                        class="comm-play"
                        disabled={busy}
                        title={t('播放此播放清单')}
                        aria-label={'播放 ' + c.title}
                        onclick={() => void queueCard(c, 'play')}
                      >
                        <Play size={16} fill="currentColor" />
                      </button>
                      <button
                        class="comm-queue"
                        disabled={busy}
                        title={t('加入待播清单')}
                        aria-label={'将 ' + c.title + ' 加入待播清单'}
                        onclick={() => void queueCard(c, 'append')}
                      >
                        <ListPlus size={16} />
                      </button>
                    </div>
                  </div>
                {/each}
              </div>
            {:else}
              <div class="rail">
                {#each list as c}
                  {@const artist = isArtistCard(c)}
                  <div class="tile-wrap">
                    <button
                      class="tile"
                      class:artist-tile={artist}
                      use:prefetchSong={!c.kind || c.kind === 'song' ? c.id : null}
                      use:contextTrigger={() => coords => triggerCardMenu(coords, c)}
                      disabled={busy}
                      onclick={() => choose(c)}
                    >
                      <span class="art" class:circular={artist}>
                        <Artwork item={c} />
                        {#if isLiveItem(c)}<span class="live-badge"><i></i>LIVE</span>{/if}
                        <span class="play-fab"><Play size={20} fill="currentColor" /></span>
                      </span>
                      <strong>{t(c.title)}</strong>
                      {#if c.detail && onopenartist && (!c.kind || c.kind === 'song' || c.kind === 'video' || c.kind === 'album')}
                        <small
                          class="artist-span-link"
                          role="button"
                          tabindex="0"
                          onclick={e => {
                            e.stopPropagation();
                            onopenartist(c.artistId || c.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!c.artistId, (!c.kind || c.kind === 'song' || c.kind === 'video') && /^[\w-]{11}$/.test(c.id) ? c.id : undefined);
                          }}
                          onkeydown={e => {
                            if (e.key === 'Enter' || e.key === ' ') {
                              e.preventDefault();
                              e.stopPropagation();
                              onopenartist(c.artistId || c.detail.split(/\s*[•·,、]\s*/)[0].trim(), !!c.artistId, (!c.kind || c.kind === 'song' || c.kind === 'video') && /^[\w-]{11}$/.test(c.id) ? c.id : undefined);
                            }
                          }}
                        >{t(c.detail)}</small>
                      {:else}
                        <small>{t(c.detail)}</small>
                      {/if}
                    </button>
                    {@render tileMenu(c)}
                  </div>
                {/each}
              </div>
            {/if}
          </section>
        {:else if errors[key] && id === 'mix'}
          <p role="alert">
            {t('推荐暂时无法加载。')}
            <button
              class="retry"
              onclick={() => {
                started.delete(key);
                void fetchShelf(section, key, seed);
              }}
            >
              {t('重试')}
            </button>
          </p>
        {:else if section[2]}
          <span class="sentinel" use:watch={id}></span>
        {/if}
      {/each}

      {#if !exhausted}
        <div class="load-more-wrap">
          <button class="back load-more-btn" onclick={loadMore} disabled={loadingMore || refreshing}>
            {t(loadingMore ? '正在加载更多推荐…' : '加载更多推荐')}
          </button>
        </div>
      {/if}
    {/if}
    </div>

    {#if scrolled}
      <button
        class="scroll-top-fab"
        title={t('回到顶部')}
        aria-label="回到顶部"
        onclick={scrollToTop}
      >
        <ArrowUp size={18} />
      </button>
    {/if}
  </div>
{/if}

<style>
  .home-shell {
    position: relative;
    height: 100%;
  }
  .feed,
  .collection {
    overflow: auto;
    height: 100%;
    padding: 16px var(--pad) 68px;
    scrollbar-gutter: stable;
  }
  h1,
  h2,
  p {
    margin: 0;
  }
  h1 {
    font-size: clamp(23px, 2.8vw, 31px);
    letter-spacing: -0.03em;
    line-height: 1.2;
  }
  h2 {
    font-size: clamp(17px, 2vw, 22px);
    line-height: 1.25;
    letter-spacing: -0.02em;
  }
  section {
    margin: 0 0 24px;
    min-height: 1px;
  }

  /* Hero Greeting Row */
  .hero-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    margin-bottom: 16px;
  }
  .hero-left {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .hero-avatar {
    width: 40px;
    height: 40px;
    border-radius: 999px;
    flex-shrink: 0;
    overflow: hidden;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 20%, var(--card));
    color: var(--accent);
    border: 1px solid var(--border);
    padding: 0;
  }
  .hero-greeting {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .alias-form {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .alias-form input {
    padding: 6px 12px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 14px;
    outline: none;
  }
  .hero-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .icon-circle {
    width: 36px;
    height: 36px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .icon-circle:hover {
    color: var(--ink);
    background: var(--hover);
  }
  .pill-subtle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 12px;
  }
  .pill-subtle[aria-pressed='true'] {
    background: var(--selected);
    border-color: var(--accent);
    color: var(--ink);
  }
  .pill-subtle:hover {
    color: var(--ink);
    background: var(--hover);
  }

  /* Mood Filter Chips Bar (sticky) */
  .mood-bar {
    position: sticky;
    top: -16px;
    z-index: 8;
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 calc(var(--pad) * -1) 18px;
    padding: 10px var(--pad);
    border-bottom: 1px solid transparent;
    transition: background-color 0.16s ease, border-color 0.16s ease;
  }
  .mood-bar.stuck {
    background: color-mix(in srgb, var(--surface) 84%, transparent);
    backdrop-filter: blur(14px);
    border-bottom-color: var(--border);
  }
  .mood-grid-btn {
    height: 34px;
    padding: 0 11px;
    border-radius: 10px;
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 500;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
    white-space: nowrap;
  }
  .mood-grid-btn .hidden-count {
    font-style: normal;
    font-size: 11px;
    padding: 0 6px;
    height: 18px;
    line-height: 18px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--accent);
    font-weight: 600;
  }
  .mood-grid-btn:hover,
  .mood-grid-btn.active {
    color: var(--accent);
    background: var(--hover);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .mood-chips {
    display: flex;
    align-items: center;
    gap: 8px;
    overflow-x: auto;
    scrollbar-width: none;
    padding: 2px 0;
  }
  .mood-chips::-webkit-scrollbar {
    display: none;
  }
  .mood-chip {
    padding: 6px 14px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
    transition: background-color 0.15s ease, color 0.15s ease;
  }
  .mood-chip:hover {
    color: var(--ink);
    background: var(--hover);
  }
  .mood-chip.selected {
    background: var(--accent);
    color: var(--on-accent, #16151a);
    border-color: var(--accent);
    font-weight: 600;
  }

  /* Section Headers */
  .compact-head {
    margin-bottom: 10px;
  }
  .sec-title {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  .sec-title h2 {
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
  }
  .subtle-link {
    font-size: 12px;
    color: var(--muted);
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--card);
  }
  .subtle-link:hover {
    color: var(--ink);
    background: var(--hover);
  }

  /* Shortcuts Section */
  .shortcut-empty {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 14px;
    text-align: left;
    padding: 16px 18px;
    border-radius: 14px;
    border: 1.5px dashed var(--border);
    background: color-mix(in srgb, var(--surface) 60%, transparent);
    transition: border-color 0.15s ease, background-color 0.15s ease;
  }
  .shortcut-empty:hover {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
    background: var(--surface);
  }
  .shortcut-plus {
    width: 38px;
    height: 38px;
    border-radius: 999px;
    flex-shrink: 0;
    display: grid;
    place-items: center;
    background: var(--card);
    color: var(--muted);
  }
  .shortcut-empty-text strong {
    display: block;
    font-size: 14px;
    color: var(--ink);
  }
  .shortcut-empty-text small {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  .shortcuts-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 10px;
  }
  .shortcut-tile-wrap {
    position: relative;
    min-width: 0;
  }
  .shortcut-tile {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 32px 7px 8px;
    border-radius: 11px;
    background: var(--card);
    border: 1px solid var(--border);
    text-align: left;
  }
  .shortcut-tile:hover:enabled {
    background: var(--hover);
  }
  .sc-cover {
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .sc-text {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .sc-text strong {
    font-size: 13px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sc-text small {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sc-remove {
    position: absolute;
    top: 50%;
    right: 8px;
    transform: translateY(-50%);
    width: 22px;
    height: 22px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
    opacity: 0;
  }
  .shortcut-tile-wrap:hover .sc-remove {
    opacity: 1;
  }
  .sc-remove:hover {
    background: var(--selected);
    color: var(--ink);
  }
  .shortcut-add-mini {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 58px;
    border-radius: 11px;
    border: 1.5px dashed var(--border);
    color: var(--muted);
    font-size: 13px;
  }
  .shortcut-add-mini:hover {
    color: var(--ink);
    border-color: var(--accent);
  }

  .shortcut-picker {
    margin-top: 10px;
    padding: 12px 14px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--surface);
  }
  .picker-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 10px;
    font-size: 13px;
  }
  .picker-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(195px, 1fr));
    gap: 8px;
    max-height: 210px;
    overflow-y: auto;
  }
  .picker-item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: 8px;
    background: var(--card);
    border: 1px solid transparent;
    text-align: left;
  }
  .picker-item:hover {
    background: var(--hover);
  }
  .picker-item.active {
    border-color: var(--accent);
  }
  .pk-art {
    width: 30px;
    height: 30px;
    border-radius: 6px;
    overflow: hidden;
    flex-shrink: 0;
  }
  .pk-name {
    flex: 1;
    min-width: 0;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pk-state {
    font-size: 11px;
    color: var(--accent);
    flex-shrink: 0;
  }

  /* Continue Listening Section */
  .continue-rail {
    display: flex;
    gap: 10px;
    overflow-x: auto;
    padding-bottom: 4px;
    scrollbar-width: thin;
  }
  .continue-card {
    flex: 0 0 auto;
    min-width: 245px;
    max-width: 320px;
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 7px 12px 7px 7px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--border);
    text-align: left;
  }
  .continue-card:hover:enabled {
    background: var(--hover);
  }
  .continue-art {
    position: relative;
    width: 46px;
    height: 46px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .continue-play {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.45);
    color: #fff;
    opacity: 0;
  }
  .continue-card:hover .continue-play {
    opacity: 1;
  }
  .continue-info {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .continue-info strong {
    font-size: 13px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .continue-info small {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Shelf Headers & Controls */
  header,
  .controls {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  section > header {
    margin-bottom: 12px;
  }
  .controls button,
  .back,
  .retry {
    min-height: 30px;
    color: var(--muted);
    background: var(--card);
    border: 0;
    border-radius: 999px;
    padding: 4px 11px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    white-space: nowrap;
    font-size: 12px;
  }
  .controls button {
    gap: 6px;
  }
  .shelf-settings-wrap {
    margin-bottom: 18px;
    padding: 12px 14px;
    border-radius: 14px;
    background: color-mix(in srgb, var(--card) 86%, transparent);
    border: 1px solid var(--border);
  }
  .shelf-settings-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 12px;
    margin-bottom: 10px;
  }
  .shelf-settings-head strong {
    font-size: 13.5px;
    color: var(--ink);
  }
  .shelf-settings-head small {
    font-size: 12px;
    color: var(--muted);
    flex: 1;
    min-width: 180px;
  }
  .shelf-settings-actions {
    display: flex;
    gap: 6px;
  }
  .shelf-settings-head .pill-btn {
    padding: 4px 10px;
    border-radius: 999px;
    font-size: 12px;
    background: var(--hover);
    color: var(--ink);
  }
  .shelf-settings-head .pill-btn.primary {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--accent);
    font-weight: 600;
  }
  .shelf-settings {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(260px, 100%), 1fr));
    gap: 6px 10px;
  }
  .shelf-settings > div {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
    padding: 6px 10px;
    border-radius: 9px;
    background: var(--card);
    border: 1px solid color-mix(in srgb, var(--border) 70%, transparent);
  }
  .shelf-settings > div.is-hidden {
    opacity: 0.58;
  }
  .shelf-toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    min-width: 0;
    cursor: pointer;
  }
  .shelf-toggle input[type='checkbox'] {
    accent-color: var(--accent);
    width: 15px;
    height: 15px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .shelf-settings span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .shelf-settings button {
    display: flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
    padding: 4px 7px;
    border-radius: 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .shelf-settings button:hover:not(:disabled) {
    color: var(--ink);
    background: var(--hover);
  }
  .shelf-settings button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .shelf-settings button[aria-pressed='true'] {
    color: var(--accent);
  }
  .controls button.icon {
    width: 30px;
    padding: 0;
  }
  .controls button:hover,
  .back:hover,
  .retry:hover {
    color: var(--ink);
    background: var(--hover);
  }

  /* Clean Limusic-style Artwork Tiles */
  .rail {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: clamp(142px, 15.8vw, 192px);
    gap: 14px;
    overflow-x: auto;
    padding-bottom: 6px;
    scroll-snap-type: x proximity;
    scrollbar-width: thin;
    scrollbar-color: var(--border) transparent;
  }
  .expanded .rail {
    grid-auto-flow: row;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    overflow: hidden;
  }
  .tile-wrap {
    position: relative;
    min-width: 0;
    scroll-snap-align: start;
  }
  .tile {
    width: 100%;
    display: flex;
    flex-direction: column;
    min-width: 0;
    align-items: stretch;
    text-align: left;
    border-radius: 14px;
    padding: 4px;
    background: transparent;
    transition: background-color 0.15s ease;
  }
  .tile:hover:enabled,
  .tile:focus-visible {
    background: var(--card);
  }
  .tile:disabled {
    cursor: default;
  }
  .tile strong {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    font-size: 13.5px;
    line-height: 1.35;
    min-height: 2.7em;
    margin: 8px 2px 2px;
  }
  .tile small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted);
    font-size: 12px;
    margin: 0 2px 2px;
    min-height: 1.3em;
  }
  .art {
    position: relative;
    aspect-ratio: 1;
    display: grid;
    place-items: center;
    background: var(--card);
    border-radius: 12px;
    overflow: hidden;
  }
  .live-badge {
    position: absolute;
    top: 8px;
    left: 8px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border-radius: 5px;
    background: rgba(15, 15, 20, 0.72);
    backdrop-filter: blur(6px);
    color: #fff;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.4px;
  }
  .live-badge i {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: #ef4444;
  }
  .play-fab {
    position: absolute;
    bottom: 8px;
    right: 8px;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
    opacity: 0;
    transition: opacity 0.15s ease, transform 0.15s ease;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.35);
  }
  .tile:hover .play-fab,
  .tile:focus-visible .play-fab {
    opacity: 1;
  }
  .art.circular {
    border-radius: 999px;
  }
  .tile.artist-tile {
    text-align: center;
    align-items: center;
  }
  .tile.artist-tile strong,
  .tile.artist-tile small {
    text-align: center;
    width: 100%;
  }
  .tile-menu-wrap {
    position: relative;
    flex-shrink: 0;
  }
  .tile-wrap > .tile-menu-wrap {
    position: absolute;
    top: 10px;
    right: 10px;
    z-index: 4;
  }
  .tile-menu-btn {
    width: 28px;
    height: 28px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
    transition: opacity 0.15s ease, background-color 0.15s ease, color 0.15s ease;
  }
  .tile-wrap > .tile-menu-wrap .tile-menu-btn,
  .community-card-top .tile-menu-btn {
    background: rgba(15, 15, 20, 0.72);
    color: #fff;
    opacity: 0;
  }
  .tile-wrap:hover > .tile-menu-wrap .tile-menu-btn,
  .community-card:hover .community-card-top .tile-menu-btn,
  .tile-menu-btn.open,
  .tile-menu-btn.pinned {
    opacity: 1 !important;
  }
  .tile-menu-btn.pinned {
    background: var(--accent);
    color: var(--on-accent, #16151a);
  }
  .tile-menu-btn:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .tile-wrap > .tile-menu-wrap .tile-menu-btn:hover,
  .community-card-top .tile-menu-btn:hover {
    background: rgba(25, 25, 34, 0.92);
    color: #fff;
  }
  .tile-popover {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 20;
    min-width: 158px;
    padding: 5px;
    border-radius: 11px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: 0 12px 30px rgba(0, 0, 0, 0.45);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .tile-popover button {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border-radius: 7px;
    font-size: 12px;
    color: var(--ink);
    text-align: left;
    white-space: nowrap;
  }
  .tile-popover button:hover {
    background: var(--hover);
  }

  /* Relive Favorites (重温旧爱) */
  .revisit-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 8px 14px;
  }
  .revisit-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 6px;
    border-radius: 10px;
    transition: background-color 0.15s ease;
  }
  .revisit-row:hover {
    background: var(--card);
  }
  .revisit-play {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
  }
  .revisit-art {
    position: relative;
    width: 42px;
    height: 42px;
    border-radius: 7px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .revisit-row:hover .continue-play {
    opacity: 1;
  }
  .revisit-text {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .revisit-text strong,
  .discover-meta strong {
    font-size: 13.5px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .revisit-text small,
  .discover-meta small {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-icon-btn {
    width: 28px;
    height: 28px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
    flex-shrink: 0;
  }
  .row-icon-btn:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .row-icon-btn.liked {
    color: var(--accent);
  }

  /* Daily Discover (每日探索) 2x4 Showcase */
  .taste-badge {
    font-size: 11.5px;
    color: var(--muted);
    background: var(--card);
    border: 1px solid var(--border);
    padding: 2px 9px;
    border-radius: 999px;
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .discover-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pill-subtle-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 12px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: transparent;
    color: var(--muted);
    font-size: 12px;
  }
  .pill-subtle-btn:hover:enabled {
    color: var(--ink);
    background: var(--hover);
  }
  :global(.spinning) {
    animation: spin-icon 0.8s linear infinite;
  }
  @keyframes spin-icon {
    to {
      transform: rotate(360deg);
    }
  }
  .pill-play-all {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 14px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font-size: 12.5px;
    font-weight: 500;
  }
  .pill-play-all:hover:enabled {
    background: var(--hover);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .discover-split {
    display: grid;
    grid-template-columns: clamp(160px, 18vw, 198px) minmax(0, 1fr);
    gap: 18px;
    align-items: start;
  }
  .discover-mix-card {
    display: flex;
    flex-direction: column;
    text-align: left;
    min-width: 0;
  }
  .discover-mix-art {
    position: relative;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 14px;
    overflow: hidden;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .discover-mix-overlay {
    position: absolute;
    left: 10px;
    bottom: 10px;
    padding: 3px 9px;
    border-radius: 6px;
    background: rgba(15, 15, 22, 0.72);
    backdrop-filter: blur(8px);
    color: #fff;
    font-size: 12px;
    font-weight: 700;
    letter-spacing: -0.01em;
  }
  .discover-mix-card:hover .play-fab {
    opacity: 1;
  }
  .discover-mix-card strong {
    margin-top: 9px;
    font-size: 14px;
    color: var(--ink);
  }
  .discover-mix-card small {
    margin-top: 2px;
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .discover-grid {
    display: grid;
    grid-template-rows: repeat(4, minmax(0, auto));
    grid-auto-flow: column;
    grid-auto-columns: minmax(220px, 1fr);
    gap: 6px 18px;
  }
  .discover-row {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px 6px;
    border-radius: 9px;
    min-width: 0;
    transition: background-color 0.14s ease;
  }
  .discover-row:hover {
    background: var(--card);
  }
  .discover-row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
  }
  .discover-idx {
    width: 18px;
    text-align: center;
    font-size: 12px;
    color: var(--muted);
    flex-shrink: 0;
  }
  .discover-thumb {
    position: relative;
    width: 40px;
    height: 40px;
    border-radius: 7px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .discover-row:hover .continue-play {
    opacity: 1;
  }
  .discover-meta {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  @media (max-width: 820px) {
    .discover-split {
      grid-template-columns: 1fr;
    }
    .discover-mix-card {
      max-width: 190px;
    }
    .discover-grid {
      grid-auto-flow: row;
      grid-template-rows: none;
    }
  }

  /* Community Playlists Rich Cards (社群播放清單) */
  .community-rail {
    display: flex;
    gap: 14px;
    overflow-x: auto;
    padding-bottom: 8px;
    scrollbar-width: thin;
    scrollbar-color: var(--border) transparent;
  }
  .community-card {
    position: relative;
    flex: 0 0 calc((100% - 42px) / 4);
    min-width: 190px;
    display: flex;
    flex-direction: column;
    padding: 14px 12px 12px;
    border-radius: 16px;
    background: color-mix(in srgb, var(--card) 88%, transparent);
    border: 1px solid var(--border);
  }
  @media (max-width: 1020px) {
    .community-card {
      flex: 0 0 calc((100% - 28px) / 3);
    }
  }
  @media (max-width: 760px) {
    .community-card {
      flex: 0 0 calc((100% - 14px) / 2);
    }
  }
  .community-card-top {
    position: absolute;
    top: 10px;
    right: 10px;
    z-index: 4;
  }
  .community-header-btn {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    min-width: 0;
  }
  .community-cover {
    width: 148px;
    height: 148px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--surface);
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.32);
  }
  .community-header-btn strong {
    margin-top: 10px;
    font-size: 14px;
    color: var(--ink);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    line-clamp: 1;
    overflow: hidden;
  }
  .community-header-btn small {
    margin-top: 2px;
    font-size: 11.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .community-tracks {
    margin-top: 12px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .community-subtrack {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 4px 6px;
    border-radius: 8px;
    text-align: left;
  }
  .community-subtrack:hover:enabled {
    background: var(--hover);
  }
  .sub-cover {
    width: 34px;
    height: 34px;
    border-radius: 6px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .sub-text {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .sub-text strong {
    font-size: 12.5px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub-text small {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .community-actions {
    margin-top: auto;
    padding-top: 12px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
  }
  .comm-play {
    width: 36px;
    height: 36px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--accent);
    color: var(--on-accent, #16151a);
  }
  .comm-play:hover:enabled {
    filter: brightness(1.08);
  }
  .comm-queue {
    width: 36px;
    height: 36px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .comm-queue:hover:enabled {
    color: var(--ink);
    background: var(--hover);
  }

  .load-more-wrap {
    display: flex;
    justify-content: center;
    margin: 18px 0 6px;
  }
  .load-more-btn {
    padding: 8px 22px;
    border: 1px solid var(--border);
    font-weight: 500;
  }

  /* Floating Scroll-to-Top Button */
  .scroll-top-fab {
    position: absolute;
    right: 22px;
    bottom: 20px;
    z-index: 15;
    width: 42px;
    height: 42px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.42);
    transition: transform 0.15s ease, filter 0.15s ease;
  }
  .scroll-top-fab:hover {
    transform: translateY(-2px);
    filter: brightness(1.06);
  }

  .loading-shelf {
    margin-top: 12px;
  }
  .loading-shelf .tile {
    min-height: 168px;
    background: var(--card);
    padding: 8px;
  }
  .loading-shelf .tile strong {
    min-height: 9px;
    width: 66%;
    border-radius: 10px;
    background: var(--selected);
  }
  .loading-shelf .tile small {
    min-height: 7px;
    width: 42%;
    border-radius: 10px;
    background: var(--selected);
  }
  .sentinel {
    display: block;
    height: 1px;
    margin: 0;
  }
  .status-note,
  p {
    color: var(--muted);
    margin: 8px 0;
    font-size: 13px;
  }
  .collection header {
    justify-content: flex-start;
    gap: 18px;
    margin: 18px 0;
  }
  .collection-cover {
    display: block;
    width: clamp(78px, 12vw, 138px);
    flex: none;
    aspect-ratio: 1;
    border-radius: 13px;
    overflow: hidden;
    background: var(--card);
  }
  .collection header div {
    min-width: 0;
  }
  .collection header h1 {
    overflow-wrap: anywhere;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li button {
    display: flex;
    align-items: center;
    gap: 11px;
    text-align: left;
    width: 100%;
    padding: 6px 10px;
    min-height: 53px;
    border-radius: 9px;
  }
  li button:hover:enabled {
    background: var(--hover);
  }
  li small {
    color: var(--muted);
    width: 22px;
    flex: none;
  }
  li .song-cover {
    width: 38px;
    height: 38px;
    border-radius: 6px;
    flex: none;
    background: var(--card);
  }
  li strong {
    flex: 1;
    text-overflow: ellipsis;
    overflow: hidden;
    white-space: nowrap;
  }
  li span {
    color: var(--muted);
    font-size: 12px;
    max-width: 38%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail-track-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .offline-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--accent) 32%, transparent);
    flex: none;
    line-height: 1.4;
    max-width: none;
  }
  .offline-unavailable {
    opacity: 0.45;
    transition: opacity 0.15s ease;
  }
  .offline-unavailable:hover {
    opacity: 0.7;
  }
  .offline-home-card {
    margin: 4px 0 18px;
    padding: 16px 18px;
    border-radius: 16px;
    border: 1px solid color-mix(in srgb, var(--accent) 28%, var(--border));
    background: color-mix(in srgb, var(--accent) 6%, var(--card));
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .offline-home-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .offline-home-title {
    display: flex;
    align-items: center;
    gap: 11px;
    color: var(--accent);
  }
  .offline-home-title strong {
    display: block;
    color: var(--text);
    font-size: 15px;
  }
  .offline-home-title small {
    display: block;
    color: var(--muted);
    font-size: 12.5px;
  }
  .offline-quick-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 8px;
  }
  .offline-quick-item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 10px;
    border-radius: 11px;
    border: 1px solid var(--border);
    background: var(--card);
    text-align: left;
    min-width: 0;
  }
  .offline-quick-item:hover:enabled {
    background: var(--hover);
  }
  .offline-quick-art {
    width: 40px;
    height: 40px;
    border-radius: 7px;
    overflow: hidden;
    flex: none;
    background: var(--selected);
  }
  .offline-quick-meta {
    flex: 1;
    min-width: 0;
  }
  .offline-quick-meta strong,
  .offline-quick-meta small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .offline-quick-meta strong {
    font-size: 13px;
  }
  .offline-quick-meta small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .offline-empty-hint {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
</style>
