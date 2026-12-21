<script module lang="ts">
  export type OfflineBatchProgress = {
    done: number;
    total: number;
    skipped: number;
    failed: number;
    currentId: string;
    currentTitle: string;
    active: boolean;
    cancelled: boolean;
    failedIds?: string[];
  };
</script>

<script lang="ts">
  import { readLocale, translate as rawTranslate, type Translate } from '../i18n';
  import { CheckCircle2, Download, ListPlus, Play, Shuffle, SkipForward, X } from '@lucide/svelte';
  let {
    busy,
    downloading,
    play,
    shuffle,
    next,
    append,
    download,
    batchProgress = null,
    onCancelDownload,
    offlineOnly = false,
    onToggleOfflineOnly,
    offlineCount,
    totalCount,
    isOffline = false,
    translate: t = (s: string) => rawTranslate(readLocale(), s),
  }: {
    busy: boolean;
    downloading: boolean;
    play: () => void;
    shuffle: () => void;
    next: () => void;
    append: () => void;
    download: () => void;
    batchProgress?: OfflineBatchProgress | null;
    onCancelDownload?: () => void;
    offlineOnly?: boolean;
    onToggleOfflineOnly?: () => void;
    offlineCount?: number;
    totalCount?: number;
    isOffline?: boolean;
    translate?: Translate;
  } = $props();
  const showBatchInline = $derived(Boolean(batchProgress?.active && batchProgress.total > 0));
</script>

<div class="collection-actions" role="group" aria-label={t('合辑操作')}>
  <button class="primary" disabled={busy} onclick={play}><Play size={16}/> {t('播放全部')}</button>
  <button class="pill" disabled={busy} onclick={shuffle}><Shuffle size={16}/> {t('随机播放')}</button>
  <button class="pill" disabled={busy} onclick={next}><SkipForward size={16}/> {t('接下来播放')}</button>
  <button class="pill" disabled={busy} onclick={append}><ListPlus size={16}/> {t('加入队列')}</button>
  {#if showBatchInline && batchProgress}
    <span class="batch-inline-pill" role="status">
      <Download size={14} />
      <span>{t(`正在离线下载 ${batchProgress.done} / ${batchProgress.total}`)}</span>
      {#if onCancelDownload}
        <button type="button" class="batch-cancel-btn" disabled={batchProgress.cancelled} onclick={onCancelDownload} title={t('取消下载')}>
          <X size={13} /> {t('取消')}
        </button>
      {/if}
    </span>
  {:else}
    <button class="pill" disabled={downloading || isOffline} onclick={download}>
      <Download size={16}/> {t('全部下载离线')}
    </button>
  {/if}
  {#if onToggleOfflineOnly}
    <button
      type="button"
      class="pill offline-filter-pill"
      aria-pressed={offlineOnly}
      onclick={onToggleOfflineOnly}
    >
      <CheckCircle2 size={15} />
      <span>{t('仅看已离线')}{#if typeof offlineCount === 'number' && typeof totalCount === 'number'} ({offlineCount}/{totalCount}){/if}</span>
    </button>
  {/if}
</div>

<style>
  .collection-actions {display:flex; flex-wrap:wrap; align-items:center; gap:7px; margin:12px 0}
  button {display:inline-flex; align-items:center; gap:6px}
  .batch-inline-pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 5px 10px 5px 12px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, var(--border));
    background: color-mix(in srgb, var(--accent) 12%, var(--card));
    font-size: 13px;
    font-weight: 600;
  }
  .batch-cancel-btn {
    padding: 3px 8px;
    border-radius: 999px;
    font-size: 12px;
    border: 1px solid var(--border);
    background: var(--card);
    color: inherit;
    cursor: pointer;
  }
  .offline-filter-pill[aria-pressed="true"] {
    background: var(--accent);
    color: var(--on-accent);
    border-color: transparent;
  }
</style>
