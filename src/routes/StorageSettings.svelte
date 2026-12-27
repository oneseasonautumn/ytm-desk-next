<script module lang="ts">
  export type StorageBreakdown = {
    offlineTracks: number;
    offlineBytes: number;
    libraryBytes: number;
    audioCacheBytes: number;
    webCacheBytes: number;
    otherBytes: number;
  };
</script>

<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { Download, FileSpreadsheet, FolderOpen, Plus, RefreshCw, Upload } from '@lucide/svelte';
  import CachedLyricsModal from './CachedLyricsModal.svelte';
  import { exportBackupJson, importBackupJson, parseCsvTracks } from './backup';
  import type { Translate } from '../i18n';

  let {
    smart,
    setSmart,
    smartMaxTracks = 100,
    setSmartMaxTracks,
    smartIncludeFavorites = true,
    setSmartIncludeFavorites,
    smartRunning = false,
    onRunSmartNow,
    addFiles,
    busy = false,
    lyricsUsage,
    breakdown,
    refreshStorage,
    openOfflineFolder,
    clearLyrics,
    offlineMode = false,
    isOnline = true,
    setOfflineMode,
    translate: t = (s: string) => s,
  }: {
    smart: boolean;
    setSmart: (value: boolean) => void;
    smartMaxTracks?: number;
    setSmartMaxTracks?: (value: number) => void;
    smartIncludeFavorites?: boolean;
    setSmartIncludeFavorites?: (value: boolean) => void;
    smartRunning?: boolean;
    onRunSmartNow?: () => void;
    addFiles: () => Promise<void> | void;
    busy?: boolean;
    lyricsUsage?: { tracks: number; bytes: number };
    breakdown?: StorageBreakdown;
    refreshStorage: () => Promise<void>;
    openOfflineFolder: () => Promise<void> | void;
    clearLyrics: () => Promise<void>;
    offlineMode?: boolean;
    isOnline?: boolean;
    setOfflineMode?: (enabled: boolean) => Promise<void> | void;
    translate?: Translate;
  } = $props();

  let proxyInput = $state('');
  let proxyBusy = $state(false);
  let proxyMessage = $state('');
  let clearing = $state<'audio' | 'web' | 'migrate' | null>(null);
  let confirmingLyrics = $state(false);
  let cachedLyricsOpen = $state(false);
  let storageNotice = $state('');
  let backupPicker: HTMLInputElement;
  let csvPicker: HTMLInputElement;
  let csvBusy = $state(false);

  function handleExportBackup() {
    try {
      const json = exportBackupJson();
      const blob = new Blob([json], { type: 'application/json;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `ytm-desk-next-backup-${new Date().toISOString().slice(0, 10)}.json`;
      a.click();
      URL.revokeObjectURL(url);
      storageNotice = '已导出完整本机备份（设置、统计、歌词与歌单）。';
    } catch (e) {
      storageNotice = String(e);
    }
  }

  async function handleImportBackup(files: FileList | null) {
    const file = files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const count = importBackupJson(text);
      storageNotice = `已恢复 ${count} 项本地数据，重启或刷新页面后全部生效。`;
    } catch (e) {
      storageNotice = `恢复备份失败：${String(e)}`;
    }
  }

  async function handleImportCsv(files: FileList | null) {
    const file = files?.[0];
    if (!file || csvBusy) return;
    csvBusy = true;
    try {
      const text = await file.text();
      const rows = parseCsvTracks(text);
      if (!rows.length) {
        storageNotice = 'CSV 文件中未识别到有效歌曲行。';
        return;
      }
      const matched: { id: string; title: string; detail: string; cover: string }[] = [];
      for (let i = 0; i < rows.length; i++) {
        storageNotice = `正在匹配 CSV 歌曲 (${i + 1}/${rows.length})：${rows[i].title}`;
        try {
          const hits = await invoke<{ id: string; title: string; detail: string; cover: string }[]>('search_music', { query: rows[i].query });
          if (hits.length) matched.push(hits[0]);
        } catch {}
      }
      if (!matched.length) {
        storageNotice = '未能匹配到任何在线曲目。';
        return;
      }
      const listName = file.name.replace(/\.csv$/i, '') || 'CSV 导入歌单';
      let existing: { id: string; name: string; tracks: unknown[] }[] = [];
      try {
        const parsed = JSON.parse(localStorage.getItem('desktop-local-playlists') ?? '[]');
        if (Array.isArray(parsed)) existing = parsed;
      } catch {}
      existing = [
        { id: `csv-${Date.now()}`, name: listName, tracks: matched },
        ...existing,
      ];
      localStorage.setItem('desktop-local-playlists', JSON.stringify(existing));
      storageNotice = `已导入「${listName}」· 成功匹配 ${matched.length}/${rows.length} 首歌曲（可在「音乐库 → 歌单」查看）。`;
    } catch (e) {
      storageNotice = `导入 CSV 失败：${String(e)}`;
    } finally {
      csvBusy = false;
    }
  }

  async function handleMigrateElectron() {
    clearing = 'migrate';
    storageNotice = '';
    try {
      const res = await invoke<{ copiedFiles: number; importedLinks: number }>('migrate_electron_cache');
      await refreshStorage();
      storageNotice = res.copiedFiles || res.importedLinks
        ? `已从老版 Electron 导入 ${res.copiedFiles} 份歌词缓存与 ${res.importedLinks} 条手动关联记录。`
        : '老版 Electron 歌词缓存已全部就绪，无需重复导入。';
    } catch (e) {
      storageNotice = String(e);
    } finally {
      clearing = null;
    }
  }

  function formatSize(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) return '0 KB';
    const kb = bytes / 1024;
    const mb = kb / 1024;
    if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
    return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.max(1, Math.round(kb))} KB`;
  }

  onMount(() => {
    void invoke<string>('proxy_config')
      .then(val => {
        proxyInput = val ?? '';
      })
      .catch(() => {});
  });

  async function saveProxy() {
    proxyBusy = true;
    proxyMessage = '';
    try {
      const saved = await invoke<string>('proxy_config', { proxy: proxyInput });
      proxyInput = saved;
      proxyMessage = saved ? `已套用代理：${saved}` : '已关闭并清除代理设置。';
    } catch (reason) {
      proxyMessage = String(reason);
    } finally {
      proxyBusy = false;
    }
  }

  async function handleClearAudio() {
    clearing = 'audio';
    storageNotice = '';
    try {
      await invoke<StorageBreakdown>('clear_audio_cache');
      await refreshStorage();
      storageNotice = '已清除音频暂存与预解析链接缓存。';
    } catch (reason) {
      storageNotice = String(reason);
    } finally {
      clearing = null;
    }
  }

  async function handleClearWeb() {
    clearing = 'web';
    storageNotice = '';
    try {
      await invoke<StorageBreakdown>('clear_web_cache');
      await refreshStorage();
      storageNotice = '已清理 WebView 图片与网页引擎缓存（部分占用文件将在重启后完全释放）。';
    } catch (reason) {
      storageNotice = String(reason);
    } finally {
      clearing = null;
    }
  }

  const libraryBytes = $derived(breakdown?.libraryBytes ?? 0);
  const audioBytes = $derived(breakdown?.audioCacheBytes ?? 0);
  const lyricsBytes = $derived(lyricsUsage?.bytes ?? 0);
  const webBytes = $derived(breakdown?.webCacheBytes ?? 0);
  const otherBytes = $derived(breakdown?.otherBytes ?? 0);
  const totalBytes = $derived(libraryBytes + audioBytes + lyricsBytes + webBytes + otherBytes);

  function pct(value: number): string {
    if (!totalBytes || value <= 0) return '0%';
    return `${Math.max(0.6, (value / totalBytes) * 100).toFixed(2)}%`;
  }
</script>

<div class="storage-page">
  <!-- Network / Proxy -->
  <h3 class="settings-group-title first-title">{t('网路')}</h3>
  {#if setOfflineMode}
    <label class="setting-row">
      <span>
        <strong>{t('离线模式')}</strong>
        <small>{t(isOnline ? '手动启用后仅播放本地已下载与缓存内容，不发起在线网络请求。' : '当前设备已断开网络连接，应用已自动切换至离线模式。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={offlineMode}
        disabled={busy}
        onchange={e => void setOfflineMode(e.currentTarget.checked)}
      />
    </label>
  {/if}
  <div class="storage-card">
    <div class="proxy-head">
      <strong>{t('HTTP/HTTPS Proxy 代理服务器')}</strong>
      <small>{t('透过自订的 Proxy 伺服器转发应用内的音频解析与网络请求。')}</small>
    </div>
    <div class="proxy-row">
      <input
        type="text"
        class="proxy-input"
        aria-label={t('HTTP/HTTPS Proxy 代理服务器')}
        placeholder={t('http://host:port（留空表示不使用）')}
        bind:value={proxyInput}
        disabled={proxyBusy}
        onkeydown={e => {
          if (e.key === 'Enter') void saveProxy();
        }}
      />
      <button class="pill save-btn" disabled={proxyBusy} onclick={saveProxy}>
        {t(proxyBusy ? '保存中…' : '保存')}
      </button>
    </div>
    {#if proxyMessage}
      <p class="storage-msg" role="status">{t(proxyMessage)}</p>
    {/if}
  </div>

  <!-- Storage Space Breakdown -->
  <div class="storage-head-row">
    <h3 class="settings-group-title">{t('储存空间')}</h3>
    <button class="icon-pill" onclick={() => void refreshStorage()} title={t('刷新统计')}>
      <RefreshCw size={13} />
      <span>{t('刷新')}</span>
    </button>
  </div>

  <div class="storage-card">
    <div class="space-summary">
      <div>
        <strong>{t('已使用空间')}</strong>
        <small>{t('YTM Desk Next 保存在此电脑上的全部资料。')}</small>
      </div>
      <span class="total-badge">{breakdown ? formatSize(totalBytes) : t('正在统计…')}</span>
    </div>

    <div class="usage-bar" aria-label={t('储存空间分布图')}>
      {#if libraryBytes > 0}<span class="seg-lib" style:width={pct(libraryBytes)}></span>{/if}
      {#if audioBytes > 0}<span class="seg-audio" style:width={pct(audioBytes)}></span>{/if}
      {#if lyricsBytes > 0}<span class="seg-lyrics" style:width={pct(lyricsBytes)}></span>{/if}
      {#if webBytes > 0}<span class="seg-web" style:width={pct(webBytes)}></span>{/if}
      {#if otherBytes > 0}<span class="seg-other" style:width={pct(otherBytes)}></span>{/if}
    </div>

    <div class="usage-list">
      <!-- Library and settings -->
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <span class="dot seg-lib"></span>
            <strong>{t('资料库与设置')}</strong>
            <div class="inline-actions">
              <button class="mini-pill" onclick={openOfflineFolder} title={t('打开离线音乐目录')}>
                <FolderOpen size={12} /> {t(`离线目录 (${breakdown?.offlineTracks ?? 0} 首)`)}
              </button>
              <button class="mini-pill" onclick={addFiles} disabled={busy}>
                <Plus size={12} /> {t('添加本地音乐')}
              </button>
            </div>
          </div>
          <small>{t('您的设置、收听记录、离线保存的歌曲与本地音乐库配置。')}</small>
        </div>
        <span class="usage-size">{breakdown ? formatSize(libraryBytes) : '—'}</span>
      </div>

      <!-- Audio cache -->
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <span class="dot seg-audio"></span>
            <strong>{t('音频与链接缓存')}</strong>
            <button
              class="mini-pill"
              disabled={clearing !== null || !audioBytes}
              onclick={handleClearAudio}
            >
              {t(clearing === 'audio' ? '清除中…' : '立即清除快取')}
            </button>
          </div>
          <small>{t('播放时暂存的音频与预解析直链。清除它可以解决部分歌曲无法加载的问题。')}</small>
        </div>
        <span class="usage-size">{breakdown ? formatSize(audioBytes) : '—'}</span>
      </div>

      <!-- Lyrics cache -->
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <span class="dot seg-lyrics"></span>
            <strong>{t('歌词缓存')}</strong>
            <button
              class="mini-pill"
              onclick={() => (cachedLyricsOpen = true)}
            >
              {t('管理缓存歌词')}
            </button>
            {#if !confirmingLyrics}
              <button
                class="mini-pill"
                disabled={!lyricsUsage?.tracks}
                onclick={() => (confirmingLyrics = true)}
              >
                {t(`清除 (${lyricsUsage?.tracks ?? 0} 首)`)}
              </button>
            {:else}
              <button
                class="mini-pill danger"
                onclick={async () => {
                  confirmingLyrics = false;
                  await clearLyrics();
                }}
              >
                {t('确认清空')}
              </button>
              <button class="mini-pill" onclick={() => (confirmingLyrics = false)}>{t('取消')}</button>
            {/if}
            <button
              class="mini-pill"
              disabled={clearing !== null}
              onclick={handleMigrateElectron}
              title={t('从老版 YTM Desk (Electron) 迁移全部本地歌词缓存与网易云关联')}
            >
              {t(clearing === 'migrate' ? '导入中…' : '导入老版歌词缓存')}
            </button>
          </div>
          <small>{t('已缓存在本机的逐字与逐行同步歌词（含老版 Electron 迁移缓存）。')}</small>
        </div>
        <span class="usage-size">{formatSize(lyricsBytes)}</span>
      </div>

      <!-- Images & web cache -->
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <span class="dot seg-web"></span>
            <strong>{t('图片与网页缓存')}</strong>
            <button
              class="mini-pill"
              disabled={clearing !== null || !webBytes}
              onclick={handleClearWeb}
            >
              {t(clearing === 'web' ? '清理中…' : '清除网页缓存')}
            </button>
          </div>
          <small>{t('WebView2 载入过的专辑封面、网页资源与浏览器缓存。')}</small>
        </div>
        <span class="usage-size">{breakdown ? formatSize(webBytes) : '—'}</span>
      </div>

      <!-- Other -->
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <span class="dot seg-other"></span>
            <strong>{t('其他')}</strong>
          </div>
          <small>{t('诊断数据及程序运行时所需保存的小文件。')}</small>
        </div>
        <span class="usage-size">{breakdown ? formatSize(otherBytes) : '—'}</span>
      </div>
    </div>
  </div>

  <!-- Smart Downloads toggle & controls -->
  <label class="setting-row">
    <span>
      <strong>{t('智能离线下载（Smart Downloads）')}</strong>
      <small>{t(`网络良好时自动静默离线保存常听与收藏歌曲，支持最高 ${smartMaxTracks} 首 / 2 GiB 上限（当前已用 ${breakdown ? formatSize(breakdown.offlineBytes) : '…'}）。`)}</small>
    </span>
    <input
      type="checkbox"
      role="switch"
      checked={smart}
      onchange={e => setSmart(e.currentTarget.checked)}
    />
  </label>
  {#if smart}
    <div class="storage-card" style="margin-top:-4px;margin-bottom:12px">
      <div class="usage-list">
        <div class="usage-row">
          <div class="usage-main">
            <div class="usage-title">
              <strong>{t('智能下载曲目上限')}</strong>
              <div class="inline-actions">
                {#each [50, 100, 200, 500] as cap}
                  <button
                    class="mini-pill"
                    style={smartMaxTracks === cap ? 'background:var(--accent);color:var(--on-accent);border-color:transparent' : ''}
                    onclick={() => setSmartMaxTracks?.(cap)}
                  >
                    {cap} {t('首')}
                  </button>
                {/each}
              </div>
            </div>
            <small>{t('超过上限或 2 GiB 磁盘限额后自动停止新增缓存，弱网与离线状态下自动暂停。')}</small>
          </div>
        </div>
        <div class="usage-row">
          <div class="usage-main">
            <div class="usage-title">
              <strong>{t('优先缓存已收藏歌曲')}</strong>
              <div class="inline-actions">
                <input
                  type="checkbox"
                  role="switch"
                  checked={smartIncludeFavorites}
                  onchange={e => setSmartIncludeFavorites?.(e.currentTarget.checked)}
                />
                {#if onRunSmartNow}
                  <button class="mini-pill" disabled={smartRunning || offlineMode || !isOnline} onclick={onRunSmartNow}>
                    <Download size={12} /> {t(smartRunning ? '正在智能下载…' : '立即执行智能下载')}
                  </button>
                {/if}
              </div>
            </div>
            <small>{t('除常听记录外，优先将「已收藏」曲目离线缓存以便断网畅听。')}</small>
          </div>
        </div>
      </div>
    </div>
  {/if}

  <h3 class="settings-group-title">{t('数据库备份与歌单导入')}</h3>
  <div class="storage-card">
    <div class="usage-list">
      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <strong>{t('完整数据备份与恢复')}</strong>
            <div class="inline-actions">
              <button class="mini-pill" onclick={handleExportBackup}>
                <Download size={12} /> {t('导出完整备份 (.json)')}
              </button>
              <button class="mini-pill" onclick={() => backupPicker.click()}>
                <Upload size={12} /> {t('从备份恢复')}
              </button>
              <input
                hidden
                type="file"
                accept=".json,application/json"
                bind:this={backupPicker}
                onchange={e => { void handleImportBackup(e.currentTarget.files); e.currentTarget.value = ''; }}
              />
            </div>
          </div>
          <small>{t('导出或恢复全部本机设置、听歌统计、歌词偏好、历史记录、收藏与本地歌单。')}</small>
        </div>
      </div>

      <div class="usage-row">
        <div class="usage-main">
          <div class="usage-title">
            <strong>{t('导入 CSV 歌单（Spotify / 通用格式）')}</strong>
            <button class="mini-pill" disabled={csvBusy} onclick={() => csvPicker.click()}>
              <FileSpreadsheet size={12} /> {t(csvBusy ? '正在导入…' : '选择 CSV 文件')}
            </button>
            <input
              hidden
              type="file"
              accept=".csv,text/csv"
              bind:this={csvPicker}
              onchange={e => { void handleImportCsv(e.currentTarget.files); e.currentTarget.value = ''; }}
            />
          </div>
          <small>{t('支持 Track Name / Artist Name(s) 或「歌名,歌手」列，自动搜索匹配并创建本机歌单。')}</small>
        </div>
      </div>
    </div>
  </div>

  {#if storageNotice}
    <p class="storage-msg" role="status">{t(storageNotice)}</p>
  {/if}
</div>

{#if cachedLyricsOpen}
  <CachedLyricsModal
    onclose={() => (cachedLyricsOpen = false)}
    onchanged={() => {
      void refreshStorage();
      window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'));
    }}
  />
{/if}

<style>
  .storage-page {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .first-title {
    margin-top: 2px;
  }
  .storage-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 8px;
  }
  .storage-head-row .settings-group-title {
    margin: 0;
  }
  .storage-card {
    padding: 15px 16px;
    border-radius: var(--card-corner, 14px);
    border: 1px solid var(--border);
    background: var(--surface);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .proxy-head strong {
    display: block;
    font-size: 14px;
    color: var(--ink);
  }
  .proxy-head small {
    display: block;
    font-size: 12px;
    color: var(--muted);
    margin-top: 2px;
  }
  .proxy-row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .proxy-input {
    flex: 1;
    min-width: 0;
    padding: 8px 12px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    outline: none;
  }
  .proxy-input:focus {
    border-color: var(--accent);
  }
  .save-btn {
    border-radius: 999px;
    padding: 7px 16px;
  }
  .icon-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--muted);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .icon-pill:hover {
    color: var(--ink);
    background: var(--hover);
  }
  .space-summary {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }
  .space-summary strong {
    display: block;
    font-size: 14px;
  }
  .space-summary small {
    display: block;
    font-size: 12px;
    color: var(--muted);
  }
  .total-badge {
    font-size: 14px;
    font-weight: 700;
    color: var(--ink);
    white-space: nowrap;
  }
  .usage-bar {
    display: flex;
    height: 8px;
    border-radius: 999px;
    overflow: hidden;
    background: color-mix(in srgb, var(--ink) 10%, var(--card));
    gap: 1px;
  }
  .seg-lib {
    background: #3b82f6;
  }
  .seg-audio {
    background: #ef4444;
  }
  .seg-lyrics {
    background: #22c55e;
  }
  .seg-web {
    background: #ec4899;
  }
  .seg-other {
    background: #e5e7eb;
  }
  .usage-list {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }
  .usage-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 0;
    border-bottom: 1px solid var(--border);
  }
  .usage-row:last-child {
    border-bottom: none;
    padding-bottom: 2px;
  }
  .usage-main {
    min-width: 0;
    flex: 1;
  }
  .usage-main small {
    display: block;
    margin-top: 4px;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.45;
  }
  .usage-title {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 999px;
    flex-shrink: 0;
  }
  .usage-size {
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    white-space: nowrap;
  }
  .inline-actions {
    display: inline-flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .mini-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 11px;
    cursor: pointer;
  }
  .mini-pill:hover:not(:disabled) {
    background: var(--hover);
  }
  .mini-pill:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .mini-pill.danger {
    border-color: #fb7185;
    color: #fb7185;
  }
  .storage-msg {
    margin: 2px 0 0;
    font-size: 12px;
    color: var(--accent);
  }
</style>
