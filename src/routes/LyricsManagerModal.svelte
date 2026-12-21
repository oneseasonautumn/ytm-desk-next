<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import type { LyricVersion } from './lyrics-store';
  import {
    Check,
    ExternalLink,
    Link2,
    RotateCcw,
    Search,
    ShieldCheck,
    Sparkles,
    X,
  } from '@lucide/svelte';

  type Candidate = {
    id: string;
    provider: string;
    name: string;
    title: string;
    artist: string;
    album: string;
    duration: number;
    synced: boolean;
    wordSynced: boolean;
  };

  type SourceCandidateInfo = {
    key: string;
    name: string;
    lines: number | null;
    synced: boolean;
    wordSynced: boolean;
  };

  type SourceErrorInfo = {
    name: string;
    reason: string;
    message: string;
  };

  type TrackSourcesReport = {
    videoId: string;
    selected: string;
    needsAuthorization: boolean;
    sources: SourceCandidateInfo[];
    errors: SourceErrorInfo[];
  };

  let {
    song,
    duration = null,
    boundManual,
    enrichmentNote = '',
    onbind,
    onclearbind,
    onneteasechanged,
    ontimingeditor,
    onopensettings,
    onclose,
  }: {
    song: { id: string; title: string; detail: string; cover?: string };
    duration?: number | null;
    boundManual?: LyricVersion | null;
    enrichmentNote?: string;
    onbind: (version: LyricVersion) => void;
    onclearbind: () => void;
    onneteasechanged: () => void;
    ontimingeditor?: () => void;
    onopensettings?: () => void;
    onclose: () => void;
  } = $props();

  const initialArtist = $derived((song.detail ?? '').split(' • ')[0]?.trim() || '');
  let queryTitle = $state('');
  let queryArtist = $state('');
  let searching = $state(false);
  let searchError = $state('');
  let results = $state<Candidate[]>([]);
  let bindingId = $state('');

  let neteaseInput = $state('');
  let neteaseStatus = $state('');
  let neteaseBusy = $state(false);
  let authStatus = $state('');
  let betterAuth = $state<{ authorized: boolean; expiresAtMs: number }>({ authorized: false, expiresAtMs: 0 });
  let betterBusy = $state(false);
  let sourcesLoading = $state(false);
  let sourcesError = $state('');
  let sourcesReport = $state<TrackSourcesReport | null>(null);
  let selectingSourceKey = $state('');
  let savedSourceKey = $state('');

  function cleanQueryTitle(raw: string): string {
    return raw
      .replace(/[\[(（【]([^\])）】]*)[\])）】]/g, (all, inside) =>
        /\b(?:official|music video|lyrics?|audio|video|mv|pv|hd|4k|cover)\b|歌詞|歌词|公式|カバー/i.test(inside)
          ? ' '
          : all
      )
      .replace(/\s*[-|]\s*(?:official\s*)?(?:music\s*video|lyrics?|audio|mv|pv)(?:\s+.*)?$/i, '')
      .replace(/\s+/g, ' ')
      .trim();
  }

  onMount(() => {
    queryTitle = cleanQueryTitle(song.title);
    queryArtist = initialArtist.replace(/\s*-\s*Topic$/i, '').replace(/VEVO$/i, '').trim();
    void invoke<{ authorized: boolean; expiresAtMs: number }>('better_lyrics_status')
      .then(s => { if (s) betterAuth = s; })
      .catch(() => {});
    if (/^[\w-]{11}$/.test(song.id)) {
      void invoke<string>('get_netease_link', { videoId: song.id })
        .then(id => {
          if (id) neteaseInput = id;
        })
        .catch(() => {});
      void invoke<string>('get_track_source_choice', { videoId: song.id })
        .then(key => {
          savedSourceKey = key || '';
        })
        .catch(() => {});
    }
    if (queryTitle) void runSearch();
  });

  async function runSearch() {
    if (!queryTitle.trim()) return;
    searching = true;
    searchError = '';
    try {
      results = await invoke<Candidate[]>('manual_lyrics_search', {
        title: queryTitle.trim(),
        artist: queryArtist.trim(),
      });
      if (!results.length) searchError = '未找到匹配的候选歌词，请尝试简化歌名。';
    } catch (e) {
      searchError = String(e);
    } finally {
      searching = false;
    }
  }

  async function pickCandidate(cand: Candidate) {
    bindingId = `${cand.provider}:${cand.id}`;
    searchError = '';
    try {
      const version = await invoke<LyricVersion>('manual_lyrics_fetch', {
        provider: cand.provider,
        id: cand.id,
      });
      onbind(version);
    } catch (e) {
      searchError = String(e);
    } finally {
      bindingId = '';
    }
  }

  async function saveNetease(clear = false) {
    neteaseBusy = true;
    neteaseStatus = '';
    try {
      const savedId = await invoke<string>('set_netease_link', {
        videoId: song.id,
        value: clear ? '' : neteaseInput.trim(),
      });
      if (clear || !savedId) {
        neteaseInput = '';
        neteaseStatus = '已取消当前歌曲的网易云关联';
      } else {
        neteaseInput = savedId;
        neteaseStatus = `已关联网易云 ID ${savedId}，正在重新匹配译文…`;
      }
      onneteasechanged();
    } catch (e) {
      neteaseStatus = String(e);
    } finally {
      neteaseBusy = false;
    }
  }

  async function openBetterAuth() {
    betterBusy = true;
    authStatus = '已打开系统浏览器验证页，请完成 Better Lyrics Turnstile 验证后返回…';
    try {
      betterAuth = await invoke<{ authorized: boolean; expiresAtMs: number }>('better_lyrics_auth');
      authStatus = 'Better Lyrics 验证成功！正在刷新当前歌曲高阶逐字歌词…';
      window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'));
    } catch (e) {
      authStatus = String(e);
    } finally {
      betterBusy = false;
    }
  }

  function formatDur(sec: number): string {
    if (!Number.isFinite(sec) || sec <= 0) return '';
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    return `${m}:${String(s).padStart(2, '0')}`;
  }

  function songPayload() {
    return {
      id: song.id,
      title: song.title,
      detail: song.detail ?? '',
      cover: song.cover ?? '',
    };
  }

  async function inspectSources() {
    if (!/^[\w-]{11}$/.test(song.id)) return;
    sourcesLoading = true;
    sourcesError = '';
    try {
      const report = await invoke<TrackSourcesReport>('list_track_sources', {
        song: songPayload(),
        duration: typeof duration === 'number' && Number.isFinite(duration) ? duration : null,
      });
      sourcesReport = report;
      savedSourceKey = report.selected || '';
    } catch (e) {
      sourcesError = String(e);
    } finally {
      sourcesLoading = false;
    }
  }

  async function chooseTrackSource(key: string) {
    selectingSourceKey = key || '__clear__';
    sourcesError = '';
    try {
      const version = await invoke<LyricVersion | null>('select_track_source', {
        song: songPayload(),
        key,
        duration: typeof duration === 'number' && Number.isFinite(duration) ? duration : null,
      });
      savedSourceKey = key;
      if (sourcesReport) sourcesReport = { ...sourcesReport, selected: key };
      window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'));
      if (version) onbind(version);
    } catch (e) {
      sourcesError = String(e);
    } finally {
      selectingSourceKey = '';
    }
  }
</script>

<svelte:window
  onkeydown={e => {
    if (e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }}
/>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="lm-backdrop" onclick={e => e.target === e.currentTarget && onclose()}>
  <div class="lm-modal" role="dialog" aria-modal="true" aria-labelledby="lm-title">
    <header class="lm-head">
      <div>
        <h2 id="lm-title">{t('歌词管理与手动搜词')}</h2>
        <p>{song.title}{initialArtist ? ` · ${initialArtist}` : ''}</p>
      </div>
      <button class="lm-close" aria-label={t('关闭歌词管理')} onclick={onclose}><X size={18} /></button>
    </header>

    <div class="lm-body">
      <div class="lm-status-bar">
        <div>
          <strong>{boundManual ? t(`已手动绑定：${boundManual.name}`) : t('当前模式：自动匹配最佳歌词来源')}</strong>
          {#if enrichmentNote}<small>{t(enrichmentNote)}</small>{/if}
        </div>
        <div class="lm-status-actions">
          {#if boundManual}
            <button class="lm-btn" onclick={onclearbind}>
              <RotateCcw size={13} />
              <span>{t('恢复自动匹配')}</span>
            </button>
          {/if}
          {#if ontimingeditor}
            <button class="lm-btn primary" onclick={() => { onclose(); ontimingeditor(); }}>
              <span>{t('时间轴打轴编辑器')}</span>
            </button>
          {/if}
          {#if onopensettings}
            <button class="lm-btn" onclick={() => { onclose(); onopensettings(); }}>
              <Sparkles size={13} />
              <span>{t('AI / 桌面歌词设置')}</span>
            </button>
          {/if}
        </div>
      </div>

      <!-- Manual Lyrics Search (LRCLIB / Unison) -->
      <section class="lm-sec">
        <div class="lm-sec-head">
          <h3>{t('手动搜索原歌词（LRCLIB · Unison）')}</h3>
          <button class="lm-link-btn" disabled={betterBusy} onclick={openBetterAuth}>
            <ShieldCheck size={13} />
            <span>{betterBusy ? t('等待浏览器验证…') : betterAuth.authorized ? t('Better Lyrics 已验证 ✓') : t('在浏览器验证 Better Lyrics')}</span>
            <ExternalLink size={12} />
          </button>
        </div>
        {#if authStatus}<p class="lm-note">{t(authStatus)}</p>{/if}

        <form
          class="lm-search-row"
          onsubmit={e => {
            e.preventDefault();
            void runSearch();
          }}
        >
          <input
            type="text"
            placeholder={t('歌名')}
            bind:value={queryTitle}
            maxlength="250"
            aria-label={t('歌名')}
          />
          <input
            type="text"
            placeholder={t('歌手（可留空）')}
            bind:value={queryArtist}
            maxlength="180"
            aria-label={t('歌手')}
          />
          <button class="lm-btn primary" type="submit" disabled={searching || !queryTitle.trim()}>
            <Search size={14} />
            <span>{t(searching ? '搜索中…' : '搜索原词')}</span>
          </button>
        </form>

        {#if searchError}<p class="lm-note">{t(searchError)}</p>{/if}

        {#if results.length}
          <ul class="lm-results">
            {#each results as item (`${item.provider}:${item.id}`)}
              {@const key = `${item.provider}:${item.id}`}
              <li>
                <div class="cand-info">
                  <div class="cand-top">
                    <strong>{item.title}</strong>
                    <span class="cand-badge">{item.name}</span>
                    {#if item.wordSynced}
                      <span class="cand-badge accent">{t('逐字同步')}</span>
                    {:else if item.synced}
                      <span class="cand-badge">{t('逐行同步')}</span>
                    {:else}
                      <span class="cand-badge">{t('纯文本')}</span>
                    {/if}
                    {#if formatDur(item.duration)}<small>{formatDur(item.duration)}</small>{/if}
                  </div>
                  <small>{item.artist}{item.album ? ` · ${item.album}` : ''}</small>
                </div>
                <button
                  class="lm-btn"
                  disabled={!!bindingId}
                  onclick={() => void pickCandidate(item)}
                >
                  {#if bindingId === key}
                    <span>{t('载入中…')}</span>
                  {:else if boundManual?.id === `manual:${key}`}
                    <Check size={13} />
                    <span>{t('已绑定')}</span>
                  {:else}
                    <span>{t('使用此版本')}</span>
                  {/if}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </section>

      <!-- NetEase Chinese Translation Linking -->
      <section class="lm-sec">
        <h3>{t('网易云中文译文关联')}</h3>
        <p class="lm-hint">{t('自动匹配不到正确译文时，可粘贴该歌曲的网易云链接或纯数字 ID，仅补全中文翻译并保留当前原词时间轴。')}</p>
        <div class="lm-search-row">
          <input
            type="text"
            placeholder={t('粘贴 https://music.163.com/#/song?id=... 或歌曲 ID')}
            bind:value={neteaseInput}
            aria-label={t('网易云歌曲链接或ID')}
          />
          <button
            class="lm-btn primary"
            disabled={neteaseBusy || !/^[\w-]{11}$/.test(song.id)}
            onclick={() => void saveNetease(false)}
          >
            <Link2 size={14} />
            <span>{t('关联译文')}</span>
          </button>
          <button
            class="lm-btn"
            disabled={neteaseBusy || !/^[\w-]{11}$/.test(song.id)}
            onclick={() => void saveNetease(true)}
          >
            {t('取消关联')}
          </button>
        </div>
        {#if neteaseStatus}<p class="lm-note">{t(neteaseStatus)}</p>{/if}
      </section>

      <!-- Track Available Sources (Unison Variants / Better Lyrics / LRCLIB / YouTube) -->
      {#if /^[\w-]{11}$/.test(song.id)}
        <section class="lm-sec">
          <div class="lm-sec-head">
            <h3>{t('查看本曲可用来源')}{savedSourceKey ? t(`（已锁定：${savedSourceKey}）`) : ''}</h3>
            <div style="display:flex;gap:6px;flex-wrap:wrap">
              {#if savedSourceKey}
                <button
                  class="lm-btn"
                  disabled={!!selectingSourceKey}
                  onclick={() => void chooseTrackSource('')}
                >
                  <RotateCcw size={13} />
                  <span>{t('恢复自动')}</span>
                </button>
              {/if}
              <button
                class="lm-btn"
                disabled={sourcesLoading}
                onclick={() => void inspectSources()}
              >
                <Search size={13} />
                <span>{t(sourcesLoading ? '探测中…' : sourcesReport ? '重新探测来源' : '查看本曲可用来源')}</span>
              </button>
            </div>
          </div>
          <p class="lm-hint">{t('实时探测 Unison Variants (#ID)、Better Lyrics (Portato / Legato / Musixmatch / BiniLyrics)、LRCLIB 与 YouTube 原生原词，按曲目永久锁定所选来源。')}</p>

          {#if sourcesError}<p class="lm-note">{t(sourcesError)}</p>{/if}

          {#if sourcesReport}
            {#if sourcesReport.errors.length}
              {#each sourcesReport.errors as err (err.name + err.reason)}
                <p class="lm-note">
                  <strong>{err.name}</strong>：{err.message}
                  {#if err.reason === 'auth_required'}
                    <button class="lm-link-btn" style="margin-left:8px" disabled={betterBusy} onclick={openBetterAuth}>
                      {t('立即验证')}
                    </button>
                  {/if}
                </p>
              {/each}
            {/if}

            {#if sourcesReport.sources.length}
              <ul class="lm-results">
                {#each sourcesReport.sources as src (src.key)}
                  <li>
                    <div class="cand-info">
                      <div class="cand-top">
                        <strong>{src.name}</strong>
                        {#if src.wordSynced}
                          <span class="cand-badge accent">{t('逐字/音节')}</span>
                        {:else if src.synced}
                          <span class="cand-badge">{t('逐行同步')}</span>
                        {:else}
                          <span class="cand-badge">{t('纯文本')}</span>
                        {/if}
                        {#if src.lines != null}<small>{t(`${src.lines} 行`)}</small>{/if}
                      </div>
                      <small>{src.key}</small>
                    </div>
                    <button
                      class="lm-btn"
                      disabled={!!selectingSourceKey}
                      onclick={() => void chooseTrackSource(src.key)}
                    >
                      {#if selectingSourceKey === src.key}
                        <span>{t('切换中…')}</span>
                      {:else if savedSourceKey === src.key}
                        <Check size={13} />
                        <span>{t('当前已锁定')}</span>
                      {:else}
                        <span>{t('使用并锁定')}</span>
                      {/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {:else if !sourcesLoading}
              <p class="lm-note">{t('暂未探测到可用来源，可尝试上方手动搜索。')}</p>
            {/if}
          {/if}
        </section>
      {/if}
    </div>
  </div>
</div>

<style>
  .lm-backdrop {
    position: fixed;
    inset: 0;
    z-index: 65;
    display: grid;
    place-items: center;
    padding: 16px;
    background: rgba(8, 8, 14, 0.72);
    backdrop-filter: blur(8px);
  }
  .lm-modal {
    width: min(640px, 100%);
    max-height: 88dvh;
    display: flex;
    flex-direction: column;
    border-radius: 18px;
    background: var(--surface, #1d1c24);
    border: 1px solid var(--border);
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.58);
    padding: 18px 20px;
    color: var(--ink);
  }
  .lm-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 14px;
  }
  .lm-head h2 {
    margin: 0;
    font-size: 16px;
  }
  .lm-head p {
    margin: 3px 0 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .lm-close {
    width: 30px;
    height: 30px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
  .lm-close:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .lm-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding-right: 4px;
  }
  .lm-status-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    padding: 11px 14px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .lm-status-bar strong {
    display: block;
    font-size: 13px;
  }
  .lm-status-bar small {
    display: block;
    margin-top: 2px;
    font-size: 11.5px;
    color: var(--accent);
  }
  .lm-status-actions {
    display: flex;
    gap: 7px;
  }
  .lm-sec {
    padding: 14px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .lm-sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 10px;
  }
  .lm-sec h3 {
    margin: 0 0 6px;
    font-size: 13.5px;
  }
  .lm-sec-head h3 {
    margin: 0;
  }
  .lm-hint {
    margin: 0 0 10px;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.45;
  }
  .lm-search-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .lm-search-row input {
    flex: 1;
    min-width: 140px;
    padding: 7px 11px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    font-size: 13px;
    outline: none;
  }
  .lm-search-row input:focus {
    border-color: var(--accent);
  }
  .lm-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 12px;
    border-radius: 9px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--ink);
    font-size: 12.5px;
    white-space: nowrap;
  }
  .lm-btn:hover:enabled {
    background: var(--hover);
  }
  .lm-btn.primary {
    background: var(--accent);
    color: var(--on-accent, #16151a);
    border-color: var(--accent);
    font-weight: 600;
  }
  .lm-btn:disabled {
    opacity: 0.5;
  }
  .lm-link-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--accent);
    padding: 4px 8px;
    border-radius: 8px;
  }
  .lm-link-btn:hover {
    background: var(--hover);
  }
  .lm-note {
    margin: 8px 0 0;
    font-size: 12px;
    color: var(--muted);
  }
  .lm-results {
    list-style: none;
    margin: 12px 0 0;
    padding: 0;
    max-height: 240px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .lm-results li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 10px;
    background: var(--surface);
    border: 1px solid var(--border);
  }
  .cand-info {
    min-width: 0;
    flex: 1;
  }
  .cand-top {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
  .cand-top strong {
    font-size: 13px;
  }
  .cand-badge {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--card);
    color: var(--muted);
  }
  .cand-badge.accent {
    background: color-mix(in srgb, var(--accent) 20%, var(--card));
    color: var(--accent);
  }
  .cand-info small {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
