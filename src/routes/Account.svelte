<script lang="ts">
  import Artwork from '../Artwork.svelte';
  import { prefetchSong } from './prefetch-song';
  import { contextTrigger, showCollectionContextMenu, showTrackContextMenu } from './context-menu';
  import { safeSetItem, writeCollectionCache } from './storage-quota';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import type { Translate } from '../i18n';
  import {
    AlertTriangle,
    ArrowDown,
    ArrowLeftRight,
    ArrowUp,
    CheckCircle2,
    ChevronLeft,
    ExternalLink,
    EyeOff,
    Cloud,
    FolderOpen,
    KeyRound,
    Library,
    ListMusic,
    LogIn,
    LogOut,
    Pencil,
    Play,
    Plus,
    RefreshCw,
    Search,
    Trash2,
    UserRound,
  } from '@lucide/svelte';

  type Item = { id: string; itemId?: string; title: string; detail: string; cover: string };

  type AccountAuthStatus = {
    signedIn: boolean;
    expired: boolean;
    hasOauth: boolean;
    hasWebSession: boolean;
    profile?: { name: string; avatar: string; updatedAt?: number };
  };

  let {
    onplay,
    onlibrary,
    onqueue,
    accountProfile = { name: '', avatar: '' },
    onprofile,
    isOffline = false,
    accountSignedIn = false,
    accountExpired = false,
    guestMode = false,
    guestOneTimeLogin = false,
    onToggleGuest,
    onGuestLogin,
    translate: t = (s: string) => s,
  }: {
    onlibrary: (rows: Item[], embedded: boolean) => void;
    onplay: (song: Item) => void;
    onqueue?: (songs: Item[], mode: 'play' | 'next' | 'append', index?: number, shuffle?: boolean) => void;
    accountProfile?: { name: string; avatar: string };
    onprofile?: (next: { name: string; avatar: string }) => void;
    isOffline?: boolean;
    accountSignedIn?: boolean;
    accountExpired?: boolean;
    guestMode?: boolean;
    guestOneTimeLogin?: boolean;
    onToggleGuest?: (next: boolean, goHome?: boolean) => void;
    onGuestLogin?: () => void;
    translate?: Translate;
  } = $props();

  let configured = $state(false);
  let connected = $state(false);
  let authStatus = $state<AccountAuthStatus>({
    signedIn: false,
    expired: false,
    hasOauth: false,
    hasWebSession: false,
  });
  let logoutConfirmOpen = $state(false);
  let busy = $state(false);
  let message = $state('');
  let items = $state<Item[]>([]);
  let next = $state<string | null>(null);
  let list = $state<Item | null>(null);
  let loaded = $state(false);
  let browserLists = $state<Item[]>([]);
  let browserTracks = $state<Item[]>([]);
  const isSignedIn = $derived(authStatus.signedIn || accountSignedIn || connected || browserLists.length > 0);
  const isExpired = $derived((authStatus.expired || accountExpired) && !isSignedIn);
  let active = $state<Item | null>(null);
  let filterText = $state('');
  let alias = $state('');
  let addSongQuery = $state('');
  let addSongResults = $state<Item[]>([]);
  let addSongOpen = $state(false);

  async function createCloudPlaylist() {
    const title = window.prompt(t('请输入新歌单名称：'))?.trim();
    if (!title) return;
    await run(async () => {
      await invoke('cloud_playlist_create', { title });
      message = `已创建歌单「${title}」`;
      await load();
    });
  }

  async function renameCloudPlaylist() {
    if (!list) return;
    const title = window.prompt(t('重命名歌单：'), list.title)?.trim();
    if (!title || title === list.title) return;
    const targetId = list.id;
    await run(async () => {
      await invoke('cloud_playlist_rename', { playlistId: targetId, title });
      list = { ...list!, title };
      message = `已重命名为「${title}」`;
    });
  }

  async function deleteCloudPlaylist() {
    if (!list) return;
    if (!window.confirm(t(`确定删除云端歌单「${list.title}」吗？此操作不可撤销。`))) return;
    const targetId = list.id;
    await run(async () => {
      await invoke('cloud_playlist_delete', { playlistId: targetId });
      list = null;
      message = '已删除云端歌单';
      await load();
    });
  }

  async function searchSongsToAdd() {
    const q = addSongQuery.trim();
    if (!q) return;
    await run(async () => {
      addSongResults = await invoke<Item[]>('search_music', { query: q });
    });
  }

  async function addSongToCloud(song: Item) {
    if (!list) return;
    const targetId = list.id;
    await run(async () => {
      await invoke('account_playlist_add_song', { playlistId: targetId, videoId: song.id });
      addSongOpen = false;
      addSongQuery = '';
      addSongResults = [];
      message = `已将「${song.title}」添加到歌单`;
      await load();
    });
  }

  async function removeSongFromCloud(item: Item) {
    if (!item.itemId) return;
    await run(async () => {
      await invoke('cloud_playlist_remove_item', { itemId: item.itemId });
      items = items.filter(x => x.itemId !== item.itemId);
      message = `已移除「${item.title}」`;
    });
  }

  async function moveSongInCloud(index: number, delta: -1 | 1) {
    if (!list) return;
    const target = index + delta;
    if (target < 0 || target >= items.length) return;
    const item = items[index];
    if (!item?.itemId) return;
    const playlistId = list.id;
    await run(async () => {
      await invoke('cloud_playlist_move_item', {
        playlistId,
        itemId: item.itemId,
        videoId: item.id,
        position: target,
      });
      const nextList = [...items];
      const [moved] = nextList.splice(index, 1);
      nextList.splice(target, 0, moved);
      items = nextList;
    });
  }

  function cached(key: string): Item[] {
    try {
      return JSON.parse(localStorage.getItem('browser-library:' + key) ?? '[]');
    } catch {
      return [];
    }
  }

  function clearLocalAccountCaches() {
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

  function syncBrowser(embedded = false, fresh = false, oneTimeGuest = false) {
    if (embedded && isOffline) {
      message = '当前处于离线模式，请先关闭离线模式或恢复网络连接后再登录。';
      return Promise.resolve();
    }
    return run(async () => {
      const key = active?.id ?? 'lists';
      const useFresh = fresh || oneTimeGuest;
      message = embedded
        ? (oneTimeGuest
            ? '游客单次登录：请在弹出的窗口中登录临时账号，等待歌单出现后点击「完成并返回」（将于午夜 12:00 自动退出）。'
            : useFresh
              ? '在弹出的窗口中选择另一个 Google 账号登录 YouTube Music，等待歌单出现后点击「完成并返回」。'
              : '在弹出的账号窗口中登录 YouTube Music，等待歌单出现后点击「完成并返回」。')
        : '请在已安装扩展的浏览器音乐库页面点击扩展，选择「将本页同步到桌面端」。';
      const rows = await invoke<Item[]>(
        embedded ? (useFresh ? 'account_switch' : 'mobile_library') : 'browser_library',
        embedded && useFresh
          ? { playlist: active?.id ?? null }
          : { playlist: active?.id ?? null, ...(embedded ? { fresh: useFresh } : {}) }
      );
      if (oneTimeGuest) {
        onGuestLogin?.();
      }
      if (active) browserTracks = rows;
      else {
        browserLists = rows;
        onlibrary(rows, embedded);
      }
      await refreshAuthStatus(false);
      message = oneTimeGuest
        ? `游客单次登录成功，已同步 ${rows.length} 个歌单（午夜 12:00 自动退出）`
        : useFresh
          ? `已切换账号并同步 ${rows.length} 个歌单`
          : `已成功同步 ${rows.length} 项内容`;
      const persisted = key === 'lists'
        ? safeSetItem('browser-library:lists', JSON.stringify(rows))
        : writeCollectionCache('browser-library:' + key, rows);
      if (!persisted) {
        message += '（仅本次会话可用）';
      }
    });
  }

  async function refreshAuthStatus(verify = false) {
    if (!isTauri()) return;
    try {
      const st = await invoke<AccountAuthStatus>('account_status', { verify: verify && !isOffline });
      if (st) {
        authStatus = st;
        if (st.profile && (st.profile.name || st.profile.avatar)) {
          onprofile?.({ name: st.profile.name, avatar: st.profile.avatar });
        }
      }
    } catch {}
  }

  async function performAccountLogout() {
    logoutConfirmOpen = false;
    await run(async () => {
      await invoke('account_logout');
      clearLocalAccountCaches();
      browserLists = [];
      browserTracks = [];
      active = null;
      items = [];
      next = null;
      list = null;
      loaded = false;
      connected = false;
      authStatus = { signedIn: false, expired: false, hasOauth: false, hasWebSession: false };
      onprofile?.({ name: '', avatar: '' });
      onlibrary([], false);
      if (guestOneTimeLogin) onToggleGuest?.(false, false);
      await status();
      message = '已退出登录';
    });
  }

  async function browse(item: Item) {
    active = item;
    filterText = '';
    browserTracks = cached(item.id);
    if (!browserTracks.length) {
      await run(async () => {
        browserTracks = await invoke<Item[]>('collection_tracks', { id: 'VL' + item.id });
        if (browserTracks.length) {
          writeCollectionCache('browser-library:' + item.id, browserTracks);
        } else {
          message = '未直接读取到此歌单公开曲目，可点击「读取私密歌单曲目」从登录窗口同步。';
        }
      });
    }
  }

  type StoredAccount = { id: string; name: string; avatar: string; handle: string; isBrand: boolean };
  let accountStore = $state<{ activeId: string | null; accounts: StoredAccount[] }>({
    activeId: null,
    accounts: [],
  });

  async function status() {
    const s = await invoke<{ configured: boolean; connected: boolean }>('google_status');
    configured = s.configured;
    connected = s.connected;
    accountStore = await invoke<{ activeId: string | null; accounts: StoredAccount[] }>('google_accounts').catch(() => ({
      activeId: null,
      accounts: [],
    }));
  }

  function switchAccount(id: string) {
    return run(async () => {
      const profile = await invoke<{ name: string; avatar: string }>('google_switch_account', { id });
      onprofile?.(profile);
      await status();
      list = null;
      await load();
      message = `已切换至账号：${profile.name || 'Google 账号'}`;
    });
  }

  function removeSavedAccount(id: string) {
    return run(async () => {
      await invoke('google_logout', { id });
      items = [];
      next = null;
      list = null;
      loaded = false;
      await status();
      if (connected) await load();
      message = '已移除该账号登录状态';
    });
  }

  async function run(fn: () => Promise<void>) {
    if (busy) return;
    busy = true;
    message = '';
    try {
      await fn();
    } catch (e) {
      message = String(e);
    } finally {
      busy = false;
    }
  }

  async function load(append = false) {
    loaded = false;
    if (!append) {
      items = [];
      next = null;
    }
    const page = await invoke<{ items: Item[]; next: string | null }>('google_library', {
      playlist: list?.id ?? null,
      page: append ? next : null,
    });
    items = append ? [...items, ...page.items] : page.items;
    next = page.next;
    loaded = true;
  }

  function configure() {
    return run(async () => {
      const path = await open({
        multiple: false,
        filters: [{ name: 'Google 桌面客户端', extensions: ['json'] }],
      });
      if (!path) return;
      await invoke('google_import', { path });
      await status();
      message = '已导入 Google 客户端配置';
    });
  }

  function login() {
    if (isOffline) {
      message = '当前处于离线模式，请先关闭离线模式或恢复网络连接后再登录。';
      return Promise.resolve();
    }
    return run(async () => {
      message = '请在默认浏览器完成 Google 授权，然后返回这里。';
      await invoke('google_login');
      message = '';
      await status();
      await refreshAuthStatus(false);
      list = null;
      await load();
    });
  }

  function logout() {
    return run(async () => {
      await invoke('google_logout');
      items = [];
      next = null;
      list = null;
      loaded = false;
      await status();
      message = '已退出 Google API 账号';
    });
  }

  function logoutMobile() {
    if (!window.confirm(t('确定退出当前 YouTube Music 登录状态并清除本地已同步歌单吗？'))) return;
    return run(async () => {
      await invoke('mobile_logout');
      browserLists = [];
      browserTracks = [];
      active = null;
      filterText = '';
      alias = '';
      try {
        localStorage.removeItem('account-home-enabled');
        for (let i = localStorage.length - 1; i >= 0; i -= 1) {
          const k = localStorage.key(i);
          if (k && (k.startsWith('browser-library:') || k.startsWith('browser-library-v3:'))) {
            localStorage.removeItem(k);
          }
        }
      } catch {}
      onprofile?.({ name: '', avatar: '' });
      window.dispatchEvent(new CustomEvent('ytm-account-reset'));
      onlibrary([], false);
      message = '已退出 YouTube Music 账号';
    });
  }

  const shownBrowserItems = $derived.by(() => {
    const raw = active ? browserTracks : browserLists;
    const q = filterText.trim().toLowerCase();
    if (!q) return raw;
    return raw.filter(i => `${i.title} ${i.detail}`.toLowerCase().includes(q));
  });

  async function syncProfileAvatar() {
    await run(async () => {
      message = '正在同步账号头像与名称…';
      let p = await invoke<{ name: string; avatar: string }>('account_profile', { refresh: true }).catch(() => ({
        name: '',
        avatar: '',
      }));
      if (!p.avatar) {
        await invoke('account_home', {}).catch(() => {});
        p = await invoke<{ name: string; avatar: string }>('account_profile', { refresh: false }).catch(() => p);
      }
      if (p.avatar || p.name) {
        onprofile?.(p);
        message = `已同步账号头像${p.name ? ` · ${p.name}` : ''}`;
      } else {
        message = '暂未获取到头像，请先登录 YouTube Music 或连接 Google 账号';
      }
    });
  }

  onMount(() => {
    browserLists = cached('lists');
    try {
      alias = localStorage.getItem('next-home-alias') ?? '';
    } catch {}
    void run(async () => {
      await status();
      await refreshAuthStatus(!isOffline);
      const p = await invoke<{ name: string; avatar: string }>('account_profile', { refresh: connected && !isOffline }).catch(
        () => ({ name: '', avatar: '' })
      );
      if (p.avatar || p.name) onprofile?.(p);
      if (connected && !isOffline) await load();
    });
    let unlistenAuth: (() => void) | undefined;
    if (isTauri()) {
      void listen<{ signedIn: boolean; expired: boolean; profile?: { name: string; avatar: string } }>('account-changed', ev => {
        const p = ev.payload;
        if (!p) return;
        authStatus = { ...authStatus, signedIn: !!p.signedIn, expired: !!p.expired };
        if (!p.signedIn) {
          browserLists = [];
          browserTracks = [];
          active = null;
          items = [];
          list = null;
          connected = false;
        }
      }).then(fn => { unlistenAuth = fn; });
    }
    return () => {
      unlistenAuth?.();
    };
  });
</script>

<div class="account-page">
  <!-- Hero Identity & Status Card -->
  <header class="acc-hero">
    <div class="acc-hero-info">
      <div class="acc-avatar">
        {#if accountProfile?.avatar}
          <img src={accountProfile.avatar} alt="" referrerpolicy="no-referrer" />
        {:else}
          <UserRound size={24} />
        {/if}
      </div>
      <div class="acc-meta">
        <div class="acc-title-row">
          <h1>{alias || accountProfile?.name || t('YouTube Music 账号中心')}</h1>
          <div class="acc-badges">
            {#if guestOneTimeLogin}
              <span class="acc-badge guest">
                <EyeOff size={12} />
                {t('游客单次登录 · 午夜 12:00 自动退出')}
              </span>
            {:else if guestMode}
              <span class="acc-badge guest">
                <EyeOff size={12} />
                {t('游客模式 · 午夜 12:00 自动退出')}
              </span>
            {/if}
            <span class="acc-badge" class:ok={isSignedIn}>
              <CheckCircle2 size={12} />
              {t(isSignedIn ? '已登录' : '未登录')}
            </span>
            <span class="acc-badge" class:ok={browserLists.length > 0}>
              <CheckCircle2 size={12} />
              {browserLists.length ? t(`本地歌单 · ${browserLists.length} 个`) : t('未同步歌单')}
            </span>
            <span class="acc-badge" class:ok={connected}>
              <Cloud size={12} />
              {t(connected ? 'Google API 已连接' : configured ? 'API 已配置' : 'API 未配置')}
            </span>
          </div>
        </div>
        <p>{t('登录同步你的 YouTube Music 个人歌单、私密收藏与专属推荐货架，同步后首页立即生效。')}</p>
      </div>
    </div>

    <div class="acc-hero-actions">
      {#if active}
        <button
          class="acc-btn"
          disabled={busy}
          onclick={() => {
            active = null;
            filterText = '';
            message = '';
          }}
        >
          <ChevronLeft size={16} />
          <span>{t('返回我的歌单')}</span>
        </button>
      {/if}
      {#if isSignedIn}
        <button class="acc-btn" disabled={busy || isOffline} onclick={syncProfileAvatar} title={t('同步 YouTube / Google 账号头像与名称')}>
          <RefreshCw size={15} class={busy ? 'acc-spin' : ''} />
          <span>{t('同步头像')}</span>
        </button>
        <button class="acc-btn" disabled={busy || isOffline} onclick={() => void syncBrowser(true, true)} title={t('切换账号')}>
          <ArrowLeftRight size={15} />
          <span>{t('切换账号')}</span>
        </button>
        <button class="acc-btn danger" disabled={busy} onclick={() => (logoutConfirmOpen = true)}>
          <LogOut size={15} />
          <span>{t('退出登录')}</span>
        </button>
      {/if}
      {#if !guestOneTimeLogin && onGuestLogin}
        <button
          class="acc-btn"
          disabled={busy || isOffline}
          onclick={() => void syncBrowser(true, true, true)}
          title={t('单次游客账号登录，将于本地午夜 12:00 自动退出并清理缓存')}
        >
          <EyeOff size={15} />
          <span>{t('游客单次登录（午夜 12 点退出）')}</span>
        </button>
      {/if}
      {#if onToggleGuest}
        <button
          class="acc-btn"
          class:primary={!isSignedIn && !guestMode}
          disabled={busy}
          onclick={() => onToggleGuest?.(!(guestMode || guestOneTimeLogin), !(guestMode || guestOneTimeLogin))}
        >
          <EyeOff size={15} />
          <span>{t(guestOneTimeLogin ? '立即退出游客登录' : guestMode ? '退出游客模式' : isSignedIn ? '进入游客模式' : '游客模式浏览')}</span>
        </button>
      {/if}
      <button class="acc-btn primary" disabled={busy || isOffline} onclick={() => void syncBrowser(true, false, guestMode && !isSignedIn)} title={isOffline ? t('当前处于离线模式，请先关闭离线模式或恢复网络连接后再登录。') : undefined}>
        <LogIn size={16} />
        <span>
          {t(active ? '同步私密歌单曲目' : isSignedIn ? '重新登录 / 同步歌单' : '登录 YouTube Music 并同步')}
        </span>
      </button>
    </div>
  </header>

  {#if guestMode || guestOneTimeLogin}
    <div class="acc-guest-banner" role="status">
      <div class="acc-guest-text">
        <EyeOff size={16} />
        <span>{t(guestOneTimeLogin
          ? '游客单次登录已启用：本会话为临时单次登录，不记录本地听歌统计与搜索历史，将于本地午夜 12:00 自动退出登录并清理临时账号缓存（跨日重启也会自动退出）。'
          : '游客模式已开启：首页仅展示公共推荐，暂停记录本地听歌历史、搜索历史与账号播放上报，并将于本地午夜 12:00 自动退出。')}</span>
      </div>
      {#if onToggleGuest}
        <button class="acc-btn small" onclick={() => onToggleGuest?.(false, false)}>
          <span>{t(guestOneTimeLogin ? '立即退出游客登录' : '退出游客模式')}</span>
        </button>
      {/if}
    </div>
  {/if}

  {#if isExpired}
    <div class="acc-expired-banner" role="alert">
      <div class="acc-expired-text">
        <AlertTriangle size={16} />
        <span>{t('登录状态已过期，请重新登录以继续同步个人歌单与推荐。')}</span>
      </div>
      <button class="acc-btn primary small" disabled={busy || isOffline} onclick={() => void syncBrowser(true, false)}>
        <LogIn size={14} />
        <span>{t('重新登录')}</span>
      </button>
    </div>
  {/if}

  {#if message || busy}
    <div class="acc-status" role="status">
      <RefreshCw size={14} class={busy ? 'acc-spin' : ''} />
      <span>{t(message || '正在读取账号数据，请稍候…')}</span>
    </div>
  {/if}

  <div class="acc-grid">
    <!-- Primary Panel: Synced Playlists & Tracks -->
    <section class="acc-main-card">
      {#if active}
        <div class="pl-banner">
          <span class="pl-banner-art"><Artwork item={active} /></span>
          <div class="pl-banner-meta">
            <small>{t('已同步歌单')}</small>
            <h2>{active.title}</h2>
            <p>{t(active.detail || `${browserTracks.length} 首曲目`)}</p>
            <div class="pl-banner-btns">
              {#if onqueue && browserTracks.length}
                <button
                  class="acc-btn primary small"
                  disabled={busy}
                  onclick={() => onqueue(browserTracks, 'play')}
                >
                  <Play size={14} fill="currentColor" />
                  <span>{t('播放全部')}</span>
                </button>
              {/if}
              <button class="acc-btn small" disabled={busy} onclick={() => syncBrowser(true)}>
                <RefreshCw size={13} />
                <span>{t('重新读取曲目')}</span>
              </button>
            </div>
          </div>
        </div>
      {:else}
        <div class="card-head">
          <div class="card-title">
            <Library size={17} />
            <h2>{t('我的同步歌单')}</h2>
            {#if browserLists.length}<span class="count-pill">{browserLists.length}</span>{/if}
          </div>
          {#if browserLists.length > 4}
            <label class="acc-search">
              <Search size={14} />
              <input type="search" placeholder={t('筛选歌单…')} bind:value={filterText} />
            </label>
          {/if}
        </div>
      {/if}

      {#if active && browserTracks.length > 6}
        <div class="track-filter-row">
          <label class="acc-search">
            <Search size={14} />
            <input type="search" placeholder={t('筛选歌单内歌曲…')} bind:value={filterText} />
          </label>
        </div>
      {/if}

      {#if !active}
        {#if !browserLists.length}
          <div class="acc-empty">
            <ListMusic size={34} />
            <strong>{t(isSignedIn ? '暂无已同步的个人歌单' : '登录 YouTube Music')}</strong>
            <p>{t(isSignedIn ? '点击右上角「重新登录 / 同步歌单」即可在桌面端直接点播收藏列表与定制每日探索。' : '登录后即可同步你的个人歌单、赞过的音乐与专属推荐。')}</p>
            <button
              class="acc-btn primary"
              disabled={busy || isOffline}
              onclick={() => void syncBrowser(true, false)}
              title={isOffline ? t('当前处于离线模式，请先关闭离线模式或恢复网络连接后再登录。') : undefined}
            >
              <LogIn size={15} />
              <span>{t(isSignedIn ? '重新登录 / 同步歌单' : '立即登录 YouTube Music')}</span>
            </button>
          </div>
        {:else}
          <div class="playlist-grid">
            {#each shownBrowserItems as item (item.id)}
              <button class="playlist-card" disabled={busy} onclick={() => browse(item)}>
                <span class="pl-cover">
                  <Artwork item={item} />
                  <span class="pl-hover"><Play size={18} fill="currentColor" /></span>
                </span>
                <strong>{t(item.title)}</strong>
                <small>{t(item.detail || '个人歌单')}</small>
              </button>
            {/each}
          </div>
        {/if}
      {:else if !shownBrowserItems.length}
        <div class="acc-empty">
          <ListMusic size={30} />
          <strong>{t('暂无可显示的曲目')}</strong>
          <p>{t('若该歌单设为「私人」，请点击上方「同步私密歌单曲目」从内嵌浏览器读取完整歌曲列表。')}</p>
        </div>
      {:else}
        <ol class="acc-track-list">
          {#each shownBrowserItems as song, idx (song.id + ':' + idx)}
            <li>
              <button
                class="acc-track-row"
                disabled={busy}
                use:prefetchSong={song.id}
                use:contextTrigger={() => coords => showTrackContextMenu(coords, song)}
                onclick={() => (onqueue ? onqueue(browserTracks, 'play', browserTracks.indexOf(song)) : onplay(song))}
              >
                <span class="tr-idx">{idx + 1}</span>
                <span class="tr-cover"><Artwork item={song} fallback={active} /></span>
                <span class="tr-text">
                  <strong>{song.title}</strong>
                  <small>{song.detail}</small>
                </span>
                <Play size={15} class="tr-play" />
              </button>
            </li>
          {/each}
        </ol>
      {/if}
    </section>

    <!-- Secondary Panel: Browser Extension & Google Data API v3 -->
    <aside class="acc-side-col">
      <div class="side-card">
        <div class="side-head">
          <ExternalLink size={17} />
          <h3>{t('外部浏览器扩展同步')}</h3>
        </div>
        <p>{t('如果你已在 Chrome 或 Edge 登录，可加载随包扩展程序后在浏览器打开音乐库页一键传回桌面端。')}</p>
        <div class="side-actions">
          <button class="acc-btn small" disabled={busy} onclick={() => syncBrowser(false)}>
            <RefreshCw size={13} />
            <span>{t(active ? '扩展同步此歌单' : '从扩展同步歌单')}</span>
          </button>
          <button class="acc-btn small" onclick={() => run(() => invoke('show_extension'))}>
            <FolderOpen size={13} />
            <span>{t('打开扩展目录')}</span>
          </button>
        </div>
      </div>

      <div class="side-card">
        <div class="side-head">
          <KeyRound size={17} />
          <h3>{list ? list.title : t('Google API 官方授权')}</h3>
        </div>

        {#if !connected}
          {#if !configured}
            <p>{t('可选方案：导入你自己的 Google Cloud 桌面客户端 JSON 凭据（需启用 YouTube Data API v3）。')}</p>
            <div class="side-actions">
              <button class="acc-btn primary small" disabled={busy} onclick={configure}>
                {t('导入客户端 JSON')}
              </button>
            </div>
          {:else}
            <p>{t('已导入客户端配置，点击通过系统浏览器 OAuth2 授权读取 YouTube 歌单。')}</p>
            <div class="side-actions">
              <button class="acc-btn primary small" disabled={busy} onclick={login}>
                <LogIn size={13} />
                <span>{t('在浏览器登录 Google')}</span>
              </button>
              <button class="acc-btn small" disabled={busy} onclick={configure}>{t('更换 JSON')}</button>
            </div>
          {/if}
        {:else}
          {#if accountStore.accounts.length}
            <div class="multi-acc-list">
              {#each accountStore.accounts as acc (acc.id)}
                <div class="multi-acc-item" class:active={acc.id === accountStore.activeId}>
                  <button
                    class="multi-acc-switch"
                    disabled={busy || acc.id === accountStore.activeId}
                    onclick={() => switchAccount(acc.id)}
                    title={t(acc.id === accountStore.activeId ? '当前使用中的账号' : '点击切换到此账号 / 品牌频道')}
                  >
                    <span class="multi-acc-av">
                      {#if acc.avatar}<img src={acc.avatar} alt="" referrerpolicy="no-referrer" />{:else}<UserRound size={13} />{/if}
                    </span>
                    <span class="multi-acc-meta">
                      <strong>{acc.name || t('Google 账号')}{acc.id === accountStore.activeId ? ` · ${t('当前')}` : ''}</strong>
                      {#if acc.handle || acc.isBrand}<small>{acc.handle || t('品牌频道')}</small>{/if}
                    </span>
                  </button>
                  <button class="acc-btn small danger" disabled={busy} onclick={() => removeSavedAccount(acc.id)} title={t('退出此账号')}>
                    <LogOut size={12} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}
          <div class="side-actions">
            {#if list}
              <button
                class="acc-btn small"
                disabled={busy}
                onclick={() => run(async () => { list = null; addSongOpen = false; await load(); })}
              >
                <ChevronLeft size={13} />
                <span>{t('返回')}</span>
              </button>
              <button class="acc-btn small" disabled={busy} onclick={() => (addSongOpen = !addSongOpen)}>
                <Plus size={13} />
                <span>{t('添加歌曲')}</span>
              </button>
              <button class="acc-btn small" disabled={busy} onclick={renameCloudPlaylist}>
                <Pencil size={13} />
                <span>{t('重命名')}</span>
              </button>
              <button class="acc-btn small danger" disabled={busy} onclick={deleteCloudPlaylist}>
                <Trash2 size={13} />
                <span>{t('删除歌单')}</span>
              </button>
            {:else}
              <button class="acc-btn small" disabled={busy} onclick={createCloudPlaylist}>
                <Plus size={13} />
                <span>{t('新建歌单')}</span>
              </button>
            {/if}
            <button class="acc-btn small" disabled={busy} onclick={() => run(() => load())}>
              <RefreshCw size={13} />
              <span>{t('刷新列表')}</span>
            </button>
            <button class="acc-btn small" disabled={busy} onclick={login} title={t('添加另一个 Google 账号或品牌频道')}>
              <LogIn size={13} />
              <span>{t('+ 添加账号 / 品牌频道')}</span>
            </button>
            <button class="acc-btn small danger" disabled={busy} onclick={logout}>
              <LogOut size={13} />
              <span>{t('退出当前')}</span>
            </button>
          </div>

          {#if list && addSongOpen}
            <div class="cloud-add-box">
              <form class="cloud-add-form" onsubmit={e => { e.preventDefault(); void searchSongsToAdd(); }}>
                <input type="text" placeholder={t('搜索歌曲添加到此歌单...')} bind:value={addSongQuery} />
                <button class="acc-btn small" type="submit" disabled={busy || !addSongQuery.trim()}><Search size={13} /> {t('搜索')}</button>
              </form>
              {#if addSongResults.length}
                <ul class="cloud-add-results">
                  {#each addSongResults.slice(0, 6) as cand (cand.id)}
                    <li>
                      <button type="button" class="api-row" onclick={() => void addSongToCloud(cand)}>
                        <span class="api-art"><Artwork item={cand} /></span>
                        <span class="api-text"><strong>{cand.title}</strong><small>{cand.detail}</small></span>
                        <Plus size={14} />
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}

          {#if loaded && !items.length}
            <p class="side-empty">{t(list ? '此歌单暂无公开曲目。' : '当前账号暂未创建歌单。')}</p>
          {:else}
            <ol class="api-list">
              {#each items as item, idx (item.itemId || item.id)}
                <li class="api-list-row">
                  <button
                    class="api-row"
                    disabled={busy}
                    use:prefetchSong={list ? item.id : null}
                    use:contextTrigger={() => coords => list ? showTrackContextMenu(coords, item) : showCollectionContextMenu(coords, item, { onOpen: () => void run(async () => { list = item; await load(); }) })}
                    onclick={() => (list ? onplay(item) : run(async () => { list = item; await load(); }))}
                  >
                    <span class="api-art"><Artwork item={item} /></span>
                    <span class="api-text">
                      <strong>{t(item.title)}</strong>
                      <small>{item.detail}</small>
                    </span>
                  </button>
                  {#if list && item.itemId}
                    <div class="cloud-item-ops">
                      <button class="acc-btn small" disabled={busy || idx === 0} title={t('上移')} onclick={() => void moveSongInCloud(idx, -1)}><ArrowUp size={12} /></button>
                      <button class="acc-btn small" disabled={busy || idx === items.length - 1} title={t('下移')} onclick={() => void moveSongInCloud(idx, 1)}><ArrowDown size={12} /></button>
                      <button class="acc-btn small danger" disabled={busy} title={t('移除')} onclick={() => void removeSongFromCloud(item)}><Trash2 size={12} /></button>
                    </div>
                  {/if}
                </li>
              {/each}
            </ol>
            {#if next}
              <button class="acc-btn small full" disabled={busy} onclick={() => run(() => load(true))}>
                {t('加载更多歌单')}
              </button>
            {/if}
          {/if}
        {/if}
      </div>
    </aside>
  </div>

  {#if logoutConfirmOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="acc-modal-backdrop" onclick={e => e.target === e.currentTarget && (logoutConfirmOpen = false)}>
      <div class="acc-modal" role="dialog" aria-modal="true" aria-labelledby="logout-confirm-title">
        <h3 id="logout-confirm-title">{t('确认退出登录？')}</h3>
        <p>{t('退出后将清除本机登录凭据与账号歌单缓存；已下载的离线歌曲、本地歌单、歌词缓存、主题与音效设置将完整保留，不会被删除。')}</p>
        <div class="acc-modal-actions">
          <button type="button" class="acc-btn" onclick={() => (logoutConfirmOpen = false)}>{t('取消')}</button>
          <button type="button" class="acc-btn danger primary-danger" disabled={busy} onclick={() => void performAccountLogout()}>
            <LogOut size={14} />
            <span>{t('确认退出')}</span>
          </button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .acc-expired-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    padding: 12px 16px;
    border-radius: 14px;
    border: 1px solid color-mix(in srgb, #f59e0b 45%, var(--border));
    background: color-mix(in srgb, #f59e0b 12%, var(--card));
    font-size: 13px;
  }
  .acc-expired-text {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .acc-expired-text > :global(svg) {
    color: #f59e0b;
    flex: none;
  }
  .acc-badge.guest {
    border-color: color-mix(in srgb, #a78bfa 50%, var(--border));
    background: color-mix(in srgb, #a78bfa 16%, var(--card));
    color: var(--text);
  }
  .acc-guest-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    padding: 12px 16px;
    border-radius: 14px;
    border: 1px solid color-mix(in srgb, #a78bfa 45%, var(--border));
    background: color-mix(in srgb, #a78bfa 12%, var(--card));
    font-size: 13px;
  }
  .acc-guest-text {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .acc-guest-text > :global(svg) {
    color: #a78bfa;
    flex: none;
  }
  .acc-modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    background: rgba(0, 0, 0, 0.56);
    backdrop-filter: blur(6px);
    display: grid;
    place-items: center;
    padding: 20px;
  }
  .acc-modal {
    width: min(420px, 92vw);
    border-radius: 18px;
    padding: 22px;
    background: var(--surface, var(--card));
    border: 1px solid var(--border);
    box-shadow: 0 20px 56px rgba(0, 0, 0, 0.45);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .acc-modal h3 {
    font-size: 17px;
  }
  .acc-modal p {
    font-size: 13px;
    line-height: 1.55;
    color: var(--muted);
  }
  .acc-modal-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }
  .primary-danger {
    background: #dc2626 !important;
    color: #fff !important;
    border-color: transparent !important;
  }
  .account-page {
    overflow: auto;
    height: 100%;
    padding: 18px var(--pad) 34px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  h1,
  h2,
  h3,
  p {
    margin: 0;
  }
  .acc-hero {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 16px;
    padding: 20px 22px;
    border-radius: 18px;
    background: linear-gradient(
      135deg,
      color-mix(in srgb, var(--accent) 16%, var(--card)),
      var(--card) 62%
    );
    border: 1px solid var(--border);
  }
  .acc-hero-info {
    display: flex;
    align-items: center;
    gap: 16px;
    min-width: 0;
    flex: 1;
  }
  .acc-avatar {
    width: 60px;
    height: 60px;
    border-radius: 999px;
    flex-shrink: 0;
    overflow: hidden;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 20%, var(--surface));
    color: var(--accent);
    border: 2px solid color-mix(in srgb, var(--accent) 40%, var(--border));
  }
  .acc-avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .acc-meta {
    min-width: 0;
    flex: 1;
  }
  .acc-title-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }
  .acc-meta h1 {
    font-size: clamp(20px, 2.3vw, 26px);
    letter-spacing: -0.02em;
  }
  .acc-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .acc-badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    padding: 3px 10px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .acc-badge.ok {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .acc-meta p {
    margin-top: 5px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .acc-hero-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .acc-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 8px 15px;
    border-radius: 11px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--ink);
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
  }
  .acc-btn:hover:enabled {
    background: var(--hover);
  }
  .acc-btn.primary {
    background: var(--accent);
    color: var(--on-accent, #16151a);
    border-color: var(--accent);
    font-weight: 600;
  }
  .acc-btn.primary:hover:enabled {
    filter: brightness(1.07);
  }
  .acc-btn.small {
    padding: 6px 11px;
    font-size: 12px;
    border-radius: 9px;
  }
  .acc-btn.danger {
    color: #fca5a5;
  }
  .acc-btn.full {
    width: 100%;
    margin-top: 8px;
  }
  .acc-btn:disabled {
    opacity: 0.5;
  }
  .acc-status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 14px;
    border-radius: 11px;
    background: color-mix(in srgb, var(--accent) 12%, var(--card));
    border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--border));
    font-size: 12.5px;
  }
  :global(.acc-spin) {
    animation: acc-rotate 0.85s linear infinite;
  }
  @keyframes acc-rotate {
    to {
      transform: rotate(360deg);
    }
  }

  /* Two-Column Workspace */
  .acc-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(260px, 310px);
    gap: 16px;
    align-items: start;
  }
  @media (max-width: 900px) {
    .acc-grid {
      grid-template-columns: 1fr;
    }
  }
  .acc-main-card,
  .side-card {
    padding: 18px;
    border-radius: 16px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 14px;
  }
  .card-title {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--ink);
  }
  .card-title h2 {
    font-size: 16px;
    font-weight: 600;
  }
  .count-pill {
    font-size: 11.5px;
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--surface);
    color: var(--muted);
  }
  .acc-search {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .acc-search input {
    width: 140px;
    border: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 12px;
    outline: none;
  }
  .track-filter-row {
    margin-bottom: 10px;
  }

  .playlist-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 14px;
  }
  .playlist-card {
    display: flex;
    flex-direction: column;
    text-align: left;
    padding: 6px;
    border-radius: 12px;
    transition: background-color 0.14s ease;
  }
  .playlist-card:hover:enabled {
    background: var(--hover);
  }
  .pl-cover {
    position: relative;
    aspect-ratio: 1;
    border-radius: 10px;
    overflow: hidden;
    background: var(--surface);
  }
  .pl-hover {
    position: absolute;
    right: 8px;
    bottom: 8px;
    width: 34px;
    height: 34px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    opacity: 0;
    transition: opacity 0.14s ease;
  }
  .playlist-card:hover .pl-hover {
    opacity: 1;
  }
  .playlist-card strong {
    margin-top: 8px;
    font-size: 13px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .playlist-card small {
    font-size: 11.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Selected Playlist Banner + Track Rows */
  .pl-banner {
    display: flex;
    align-items: center;
    gap: 16px;
    padding-bottom: 16px;
    margin-bottom: 12px;
    border-bottom: 1px solid var(--border);
  }
  .pl-banner-art {
    width: 88px;
    height: 88px;
    border-radius: 12px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .pl-banner-meta {
    min-width: 0;
    flex: 1;
  }
  .pl-banner-meta small {
    font-size: 11px;
    color: var(--accent);
    font-weight: 600;
  }
  .pl-banner-meta h2 {
    font-size: 18px;
    margin-top: 2px;
  }
  .pl-banner-meta p {
    font-size: 12px;
    color: var(--muted);
    margin-top: 2px;
  }
  .pl-banner-btns {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }
  .acc-track-list,
  .api-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .acc-track-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    border-radius: 9px;
    text-align: left;
  }
  .acc-track-row:hover:enabled {
    background: var(--hover);
  }
  .tr-idx {
    width: 24px;
    text-align: center;
    font-size: 12px;
    color: var(--muted);
    flex-shrink: 0;
  }
  .tr-cover {
    width: 40px;
    height: 40px;
    border-radius: 7px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .tr-text,
  .api-text {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .tr-text strong,
  .api-text strong {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tr-text small,
  .api-text small {
    font-size: 11.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.tr-play) {
    color: var(--muted);
    opacity: 0;
    flex-shrink: 0;
  }
  .acc-track-row:hover :global(.tr-play) {
    opacity: 1;
  }

  .acc-empty {
    padding: 34px 18px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  .acc-empty strong {
    color: var(--ink);
    font-size: 14px;
  }
  .acc-empty p {
    font-size: 12.5px;
    max-width: 380px;
  }

  /* Secondary Column Cards */
  .acc-side-col {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .side-head {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--accent);
    margin-bottom: 8px;
  }
  .side-head h3 {
    font-size: 14px;
    color: var(--ink);
  }
  .side-card p,
  .side-empty {
    font-size: 12px;
    color: var(--muted);
    line-height: 1.5;
  }
  .side-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
    margin-top: 10px;
  }
  .api-list {
    margin-top: 10px;
    max-height: 300px;
    overflow-y: auto;
  }
  .api-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 5px 6px;
    border-radius: 8px;
    text-align: left;
  }
  .api-row:hover:enabled {
    background: var(--hover);
  }
  .api-art {
    width: 34px;
    height: 34px;
    border-radius: 6px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--surface);
  }
  .multi-acc-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 10px;
  }
  .multi-acc-item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 6px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
  }
  .multi-acc-item.active {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 10%, var(--surface));
  }
  .multi-acc-switch {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
  }
  .multi-acc-av {
    width: 26px;
    height: 26px;
    border-radius: 999px;
    overflow: hidden;
    display: grid;
    place-items: center;
    background: var(--card);
    flex: none;
  }
  .multi-acc-av img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .multi-acc-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .multi-acc-meta strong {
    font-size: 12.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .multi-acc-meta small {
    font-size: 11px;
    color: var(--muted);
  }
  .api-list-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .api-list-row > .api-row {
    flex: 1;
    min-width: 0;
  }
  .cloud-item-ops {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .cloud-add-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface) 75%, transparent);
  }
  .cloud-add-form {
    display: flex;
    gap: 6px;
  }
  .cloud-add-form input {
    flex: 1;
    min-width: 0;
    padding: 5px 8px;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--ink);
    font-size: 12px;
  }
  .cloud-add-results {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 220px;
    overflow: auto;
  }
</style>
