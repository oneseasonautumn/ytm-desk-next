<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { Database, Search, Trash2, X } from '@lucide/svelte';
  import { clearLyricsCache, type LyricVersion } from './lyrics-store';

  type CachedLyricEntry = {
    key: string;
    storageType: 'next' | 'electron';
    videoId: string;
    title: string;
    detail: string;
    savedAtMs: number;
    versionsCount: number;
    hasSynced: boolean;
    hasWordSynced: boolean;
    sourceNames: string[];
  };

  let { onclose, onchanged }: { onclose: () => void; onchanged?: () => void } = $props();

  let loading = $state(true);
  let busyKey = $state('');
  let clearingAll = $state(false);
  let confirmClear = $state(false);
  let query = $state('');
  let entries = $state<CachedLyricEntry[]>([]);
  let selectedEntry = $state<CachedLyricEntry | null>(null);
  let previewVersions = $state<LyricVersion[]>([]);
  let previewLoading = $state(false);
  let message = $state('');

  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter(
      e =>
        e.title.toLowerCase().includes(q) ||
        e.detail.toLowerCase().includes(q) ||
        e.videoId.toLowerCase().includes(q) ||
        e.sourceNames.some(s => s.toLowerCase().includes(q))
    );
  });

  async function loadList() {
    if (!isTauri()) {
      loading = false;
      return;
    }
    loading = true;
    message = '';
    try {
      entries = await invoke<CachedLyricEntry[]>('list_cached_lyrics');
      if (selectedEntry && !entries.some(e => e.key === selectedEntry!.key && e.storageType === selectedEntry!.storageType)) {
        selectedEntry = null;
        previewVersions = [];
      }
    } catch (e) {
      message = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void loadList();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      if (confirmClear) {
        confirmClear = false;
        return;
      }
      onclose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  });

  async function inspect(entry: CachedLyricEntry) {
    selectedEntry = entry;
    previewVersions = [];
    previewLoading = true;
    try {
      previewVersions = await invoke<LyricVersion[]>('get_cached_lyric_detail', {
        key: entry.key,
        storageType: entry.storageType,
      });
    } catch (e) {
      message = String(e);
    } finally {
      previewLoading = false;
    }
  }

  async function removeOne(entry: CachedLyricEntry) {
    busyKey = `${entry.storageType}:${entry.key}`;
    message = '';
    try {
      await invoke('delete_cached_lyric', {
        key: entry.key,
        storageType: entry.storageType,
      });
      entries = entries.filter(e => !(e.key === entry.key && e.storageType === entry.storageType));
      if (selectedEntry?.key === entry.key && selectedEntry?.storageType === entry.storageType) {
        selectedEntry = null;
        previewVersions = [];
      }
      onchanged?.();
      message = `已删除缓存歌词：${entry.title}`;
    } catch (e) {
      message = String(e);
    } finally {
      busyKey = '';
    }
  }

  async function clearAll() {
    clearingAll = true;
    confirmClear = false;
    message = '';
    try {
      clearLyricsCache();
      await invoke('clear_disk_lyrics_cache');
      entries = [];
      selectedEntry = null;
      previewVersions = [];
      onchanged?.();
      message = '已清空全部缓存歌词。';
    } catch (e) {
      message = String(e);
    } finally {
      clearingAll = false;
    }
  }

  function formatDate(ms: number): string {
    if (!ms) return t('本地已迁移');
    try {
      return new Date(ms).toLocaleString();
    } catch {
      return '';
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="cached-backdrop" onclick={e => e.target === e.currentTarget && onclose()}>
  <div class="cached-modal" role="dialog" aria-modal="true" aria-label={t('缓存歌词管理')}>
    <header class="cached-head">
      <div class="head-title">
        <Database size={18} />
        <div>
          <h2>{t('缓存歌词管理')}</h2>
          <small>{t(`共 ${entries.length} 首本地缓存歌词（优先于在线检索）`)}</small>
        </div>
      </div>
      <div class="head-actions">
        {#if !confirmClear}
          <button
            class="pill-btn danger-outline"
            type="button"
            disabled={clearingAll || !entries.length}
            onclick={() => (confirmClear = true)}
          >
            {t('清空全部')}
          </button>
        {:else}
          <button class="pill-btn danger" type="button" disabled={clearingAll} onclick={() => void clearAll()}>
            {t('确认清空')}
          </button>
          <button class="pill-btn" type="button" onclick={() => (confirmClear = false)}>{t('取消')}</button>
        {/if}
        <button class="icon" type="button" aria-label={t('关闭')} onclick={onclose}><X size={18} /></button>
      </div>
    </header>

    <div class="cached-toolbar">
      <label class="search-box">
        <Search size={15} />
        <input
          type="search"
          placeholder={t('搜索歌名、歌手、视频 ID 或来源…')}
          bind:value={query}
        />
      </label>
    </div>

    {#if message}
      <p class="cached-msg" role="status">{t(message)}</p>
    {/if}

    <div class="cached-body">
      <div class="cached-list">
        {#if loading}
          <p class="empty-hint">{t('正在扫描本地歌词缓存…')}</p>
        {:else if !filtered.length}
          <p class="empty-hint">{t(entries.length ? '没有匹配的缓存歌词。' : '暂无本地缓存歌词。')}</p>
        {:else}
          {#each filtered as entry (`${entry.storageType}:${entry.key}`)}
            {@const isSelected = selectedEntry?.key === entry.key && selectedEntry?.storageType === entry.storageType}
            <div class="cached-row" class:selected={isSelected}>
              <button class="row-main" type="button" onclick={() => void inspect(entry)}>
                <div class="row-top">
                  <strong>{entry.title}</strong>
                  <span class={`badge ${entry.storageType}`}>
                    {entry.storageType === 'electron' ? 'Electron' : 'Next'}
                  </span>
                  <span class="badge sync">
                    {t(entry.hasWordSynced ? '逐字/音节' : entry.hasSynced ? '逐行' : '文本')}
                  </span>
                </div>
                <small>{entry.detail || entry.videoId} · {t(`${entry.versionsCount} 个版本`)} · {formatDate(entry.savedAtMs)}</small>
                {#if entry.sourceNames.length}
                  <small class="sources">{entry.sourceNames.join(' / ')}</small>
                {/if}
              </button>
              <button
                class="icon del-btn"
                type="button"
                title={t('删除此缓存')}
                aria-label={`${t('删除')} ${entry.title}`}
                disabled={busyKey === `${entry.storageType}:${entry.key}`}
                onclick={() => void removeOne(entry)}
              >
                <Trash2 size={15} />
              </button>
            </div>
          {/each}
        {/if}
      </div>

      <div class="cached-preview">
        {#if !selectedEntry}
          <p class="empty-hint">{t('点击左侧任意歌曲，预览已缓存的原歌词、罗马音与译文。')}</p>
        {:else if previewLoading}
          <p class="empty-hint">{t('正在读取缓存内容…')}</p>
        {:else if !previewVersions.length}
          <p class="empty-hint">{t('未读取到缓存歌词内容。')}</p>
        {:else}
          {#each previewVersions as v (v.id)}
            <div class="preview-ver">
              <h4>{v.name} <small>({t(`${v.lines.length} 行`)})</small></h4>
              <div class="preview-lines">
                {#each v.lines.slice(0, 60) as line}
                  <div class="pline">
                    <span class="p-orig">{line.text}</span>
                    {#if line.romanization}<span class="p-rom">{line.romanization}</span>{/if}
                    {#if line.translation}<span class="p-trans">{line.translation}</span>{/if}
                  </div>
                {/each}
                {#if v.lines.length > 60}
                  <small class="more-hint">{t('仅展示前 60 行…')}</small>
                {/if}
              </div>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .cached-backdrop {
    position: fixed;
    inset: 0;
    z-index: 90;
    background: rgba(0, 0, 0, 0.65);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }
  .cached-modal {
    width: min(880px, 100%);
    height: min(640px, 86dvh);
    background: var(--card, #1c1c20);
    color: var(--ink, #fff);
    border: 1px solid var(--border);
    border-radius: 18px;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.6);
  }
  .cached-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 18px;
    border-bottom: 1px solid var(--border);
  }
  .head-title {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .head-title h2 {
    margin: 0;
    font-size: 16px;
  }
  .head-title small {
    color: var(--muted);
    font-size: 12px;
  }
  .head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .cached-toolbar {
    padding: 10px 18px;
    border-bottom: 1px solid var(--border);
  }
  .search-box {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 11px;
    border-radius: 10px;
    background: var(--surface, #141416);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .search-box input {
    flex: 1;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 13px;
  }
  .cached-msg {
    margin: 8px 18px 0;
    font-size: 12.5px;
    color: var(--accent);
  }
  .cached-body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
  }
  .cached-list {
    overflow-y: auto;
    border-right: 1px solid var(--border);
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cached-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    border-radius: 10px;
    border: 1px solid transparent;
  }
  .cached-row:hover {
    background: var(--hover);
  }
  .cached-row.selected {
    background: var(--selected);
    border-color: var(--accent);
  }
  .row-main {
    flex: 1;
    min-width: 0;
    text-align: left;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 4px;
  }
  .row-top {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .row-top strong {
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row-main small {
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--muted);
    flex: none;
  }
  .badge.next {
    color: #38bdf8;
    background: rgba(56, 189, 248, 0.14);
  }
  .badge.electron {
    color: #a78bfa;
    background: rgba(167, 139, 250, 0.14);
  }
  .del-btn {
    width: 30px;
    height: 30px;
    color: var(--muted);
  }
  .del-btn:hover:enabled {
    color: #f87171;
  }
  .cached-preview {
    overflow-y: auto;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .preview-ver h4 {
    margin: 0 0 8px;
    font-size: 13px;
    color: var(--accent);
  }
  .preview-lines {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .pline {
    display: flex;
    flex-direction: column;
    gap: 1px;
    font-size: 12.5px;
    padding-bottom: 4px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.05);
  }
  .p-rom, .p-trans {
    font-size: 11.5px;
    color: var(--muted);
  }
  .empty-hint, .more-hint {
    color: var(--muted);
    font-size: 13px;
    margin: 20px auto;
    text-align: center;
  }
  .pill-btn {
    padding: 5px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--ink);
    font-size: 12.5px;
  }
  .pill-btn.danger {
    background: #dc2626;
    border-color: #dc2626;
    color: #fff;
  }
  .pill-btn.danger-outline {
    color: #f87171;
    border-color: rgba(248, 113, 113, 0.35);
  }
  @media (max-width: 680px) {
    .cached-body {
      grid-template-columns: 1fr;
      grid-template-rows: 1fr 1fr;
    }
    .cached-list {
      border-right: 0;
      border-bottom: 1px solid var(--border);
    }
  }
</style>
