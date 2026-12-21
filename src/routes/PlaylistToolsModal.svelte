<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Check, Link2, ListChecks, Loader2, Play, RefreshCw, Sparkles, Trash2, X } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type Song = {
    id: string;
    title: string;
    detail: string;
    cover: string;
    duration?: number;
    artwork?: string;
    album?: string;
  };

  type LocalPlaylist = {
    id: string;
    name: string;
    tracks: Song[];
  };

  let {
    localPlaylists = [],
    translate: t = (s: string) => s,
    onSaveLocalPlaylist,
    onPlaySongs,
    onUpdateLocalPlaylist,
    onnotify = () => {},
    onclose,
  }: {
    localPlaylists: LocalPlaylist[];
    translate?: Translate;
    onSaveLocalPlaylist: (name: string, tracks: Song[]) => void;
    onPlaySongs: (tracks: Song[]) => void;
    onUpdateLocalPlaylist: (id: string, tracks: Song[]) => void;
    onnotify?: (msg: string) => void;
    onclose: () => void;
  } = $props();

  let tab = $state<'import' | 'doctor'>('import');
  let inputUrl = $state('');
  let parsing = $state(false);
  let matching = $state(false);
  let matchProgress = $state('');
  let parsedName = $state('');
  let parsedSource = $state('');
  let parsedItems = $state<{ title: string; artist: string }[]>([]);
  let matchedSongs = $state<Song[]>([]);
  let importError = $state('');

  // Doctor state
  let selectedPlaylistId = $state('');
  let diagReport = $state<{ duplicateIndices: number[]; invalidIndices: number[]; cleanCount: number } | null>(null);
  let healing = $state(false);

  $effect(() => {
    if (!selectedPlaylistId && localPlaylists.length) {
      selectedPlaylistId = localPlaylists[0].id;
    }
  });

  const activePlaylist = $derived(localPlaylists.find(p => p.id === selectedPlaylistId) ?? localPlaylists[0]);

  async function handleParse() {
    if (!inputUrl.trim() || parsing) return;
    parsing = true;
    importError = '';
    matchedSongs = [];
    try {
      const res = await invoke<{ source: string; name: string; tracks: { title: string; artist: string }[] }>(
        'parse_external_playlist',
        { url: inputUrl.trim() }
      );
      parsedSource = res.source;
      parsedName = res.name;
      parsedItems = res.tracks;
    } catch (e) {
      importError = String(e);
    } finally {
      parsing = false;
    }
  }

  async function handleMatchAll() {
    if (!parsedItems.length || matching) return;
    matching = true;
    matchedSongs = [];
    const results: Song[] = [];
    const seen = new Set<string>();
    try {
      for (let i = 0; i < parsedItems.length; i++) {
        const item = parsedItems[i];
        matchProgress = `${i + 1}/${parsedItems.length} · ${item.title}`;
        const q = item.artist ? `${item.title} ${item.artist}` : item.title;
        try {
          const found = await invoke<Song[]>('search_music', { query: q });
          const first = found?.find(s => s?.id && !seen.has(s.id));
          if (first) {
            seen.add(first.id);
            results.push(first);
            matchedSongs = [...results];
          }
        } catch {}
      }
      onnotify(t(`已成功匹配 ${results.length}/${parsedItems.length} 首歌曲`));
    } finally {
      matching = false;
      matchProgress = '';
    }
  }

  function handleImportSave() {
    if (!matchedSongs.length) return;
    onSaveLocalPlaylist(parsedName || t('导入歌单'), matchedSongs);
    onnotify(t(`已导入歌单「${parsedName || '导入歌单'}」（${matchedSongs.length} 首）`));
    onclose();
  }

  async function runDiagnose() {
    const pl = activePlaylist;
    if (!pl) return;
    diagReport = await invoke('diagnose_playlist_tracks', {
      tracks: pl.tracks.map(tr => ({ id: tr.id, title: tr.title, artist: tr.detail || '' })),
    });
  }

  $effect(() => {
    if (tab === 'doctor' && activePlaylist) {
      void runDiagnose();
    }
  });

  function cleanDuplicates() {
    const pl = activePlaylist;
    if (!pl || !diagReport) return;
    const drop = new Set(diagReport.duplicateIndices);
    const cleaned = pl.tracks.filter((_, idx) => !drop.has(idx));
    onUpdateLocalPlaylist(pl.id, cleaned);
    onnotify(t(`已清理 ${drop.size} 首重复曲目`));
    void runDiagnose();
  }

  async function replaceInvalidTracks() {
    const pl = activePlaylist;
    if (!pl || !diagReport || !diagReport.invalidIndices.length || healing) return;
    healing = true;
    let fixed = 0;
    const nextTracks = [...pl.tracks];
    try {
      for (const idx of diagReport.invalidIndices) {
        const broken = nextTracks[idx];
        if (!broken) continue;
        const q = `${broken.title} ${broken.detail || ''}`.trim();
        if (!q) continue;
        try {
          const found = await invoke<Song[]>('search_music', { query: q });
          if (found?.[0]) {
            nextTracks[idx] = found[0];
            fixed++;
          }
        } catch {}
      }
      onUpdateLocalPlaylist(pl.id, nextTracks);
      onnotify(t(`已自动替换 ${fixed} 首失效/灰歌曲目`));
      await runDiagnose();
    } finally {
      healing = false;
    }
  }
</script>

<div class="pt-backdrop" role="presentation" onclick={onclose}>
  <div class="pt-modal" role="dialog" aria-modal="true" tabindex="-1" aria-label={t('歌单工具箱')} onclick={e => e.stopPropagation()} onkeydown={e => { if (e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) { e.preventDefault(); e.stopPropagation(); onclose(); } }}>
    <header class="pt-head">
      <div class="pt-tabs">
        <button type="button" class="pt-tab" class:active={tab === 'import'} onclick={() => (tab = 'import')}>
          <Link2 size={14} /> {t('跨平台歌单导入')}
        </button>
        <button type="button" class="pt-tab" class:active={tab === 'doctor'} onclick={() => (tab = 'doctor')}>
          <ListChecks size={14} /> {t('歌单去重与灰歌替换')}
        </button>
      </div>
      <button type="button" class="pt-close" onclick={onclose} aria-label={t('关闭')}>
        <X size={16} />
      </button>
    </header>

    <div class="pt-body">
      {#if tab === 'import'}
        <p class="pt-hint">
          {t('支持粘贴 Spotify、网易云音乐、QQ 音乐、Apple Music 公开歌单链接，或直接粘贴多行「歌名 - 歌手」文本。')}
        </p>
        <div class="pt-input-row">
          <textarea
            rows="3"
            bind:value={inputUrl}
            placeholder={t('粘贴歌单链接（如 https://music.163.com/playlist?id=... 或 Spotify 链接）')}
          ></textarea>
          <button type="button" class="pt-btn primary" disabled={parsing || !inputUrl.trim()} onclick={() => void handleParse()}>
            {#if parsing}<Loader2 size={14} class="spin" />{:else}<Sparkles size={14} />{/if}
            <span>{parsing ? t('解析中…') : t('解析歌单')}</span>
          </button>
        </div>

        {#if importError}
          <div class="pt-err">{importError}</div>
        {/if}

        {#if parsedItems.length}
          <div class="pt-summary">
            <div>
              <strong>{parsedName}</strong>
              <small>{parsedSource} · {t(`共 ${parsedItems.length} 首曲目`)}</small>
            </div>
            <div class="pt-summary-actions">
              <button type="button" class="pt-btn primary" disabled={matching} onclick={() => void handleMatchAll()}>
                <RefreshCw size={14} />
                <span>{matching ? matchProgress : t('自动匹配 YouTube 音源')}</span>
              </button>
              {#if matchedSongs.length}
                <button type="button" class="pt-btn" onclick={handleImportSave}>
                  <Check size={14} /> {t(`保存歌单 (${matchedSongs.length})`)}
                </button>
                <button type="button" class="pt-btn" onclick={() => { onPlaySongs(matchedSongs); onclose(); }}>
                  <Play size={14} /> {t('立即播放')}
                </button>
              {/if}
            </div>
          </div>

          <div class="pt-list">
            {#each parsedItems.slice(0, 80) as item, i (i)}
              <div class="pt-row">
                <span class="pt-num">{i + 1}</span>
                <span class="pt-name">{item.title}</span>
                <span class="pt-art">{item.artist}</span>
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        {#if !localPlaylists.length}
          <div class="pt-empty">{t('当前还没有本地歌单，先创建或导入一个歌单吧。')}</div>
        {:else}
          <div class="pt-doc-bar">
            <select bind:value={selectedPlaylistId}>
              {#each localPlaylists as pl (pl.id)}
                <option value={pl.id}>{pl.name} ({pl.tracks.length})</option>
              {/each}
            </select>
            <button type="button" class="pt-btn" onclick={() => void runDiagnose()}>
              <RefreshCw size={14} /> {t('重新体检')}
            </button>
          </div>

          {#if diagReport}
            <div class="pt-stats">
              <div class="pt-stat">
                <span>{t('正常曲目')}</span>
                <strong>{diagReport.cleanCount}</strong>
              </div>
              <div class="pt-stat warn">
                <span>{t('重复曲目')}</span>
                <strong>{diagReport.duplicateIndices.length}</strong>
              </div>
              <div class="pt-stat danger">
                <span>{t('失效 / 灰歌')}</span>
                <strong>{diagReport.invalidIndices.length}</strong>
              </div>
            </div>

            <div class="pt-doc-actions">
              <button
                type="button"
                class="pt-btn primary"
                disabled={!diagReport.duplicateIndices.length}
                onclick={cleanDuplicates}
              >
                <Trash2 size={14} /> {t('一键清理重复曲目')}
              </button>
              <button
                type="button"
                class="pt-btn"
                disabled={!diagReport.invalidIndices.length || healing}
                onclick={() => void replaceInvalidTracks()}
              >
                <Sparkles size={14} /> {healing ? t('正在匹配可播音源…') : t('自动替换失效灰歌')}
              </button>
            </div>
          {/if}
        {/if}
      {/if}
    </div>
  </div>
</div>

<style>
  .pt-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    background: rgba(0, 0, 0, 0.65);
    backdrop-filter: blur(10px);
    display: grid;
    place-items: center;
    padding: 20px;
  }
  .pt-modal {
    width: min(760px, 95vw);
    max-height: 86vh;
    background: var(--surface, #16181f);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 18px;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .pt-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 16px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }
  .pt-tabs { display: flex; gap: 8px; }
  .pt-tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: transparent;
    color: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .pt-tab.active {
    background: var(--accent, #1ed760);
    color: #08170c;
    border-color: transparent;
    font-weight: 700;
  }
  .pt-close {
    border: 0;
    background: transparent;
    color: inherit;
    cursor: pointer;
    padding: 6px;
    border-radius: 8px;
  }
  .pt-body {
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    overflow-y: auto;
  }
  .pt-hint { margin: 0; font-size: 12.5px; opacity: 0.72; }
  .pt-input-row { display: flex; flex-direction: column; gap: 10px; }
  .pt-input-row textarea {
    width: 100%;
    border-radius: 12px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.04);
    color: inherit;
    padding: 10px 12px;
    font: inherit;
    resize: vertical;
  }
  .pt-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 8px 14px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.06);
    color: inherit;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  .pt-btn.primary {
    background: var(--accent, #1ed760);
    color: #08170c;
    border-color: transparent;
  }
  .pt-btn:disabled { opacity: 0.45; cursor: not-allowed; }
  .pt-err {
    padding: 10px 12px;
    border-radius: 10px;
    background: rgba(239, 68, 68, 0.16);
    color: #fca5a5;
    font-size: 12.5px;
  }
  .pt-summary {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 12px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.05);
  }
  .pt-summary small { display: block; opacity: 0.68; font-size: 12px; }
  .pt-summary-actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .pt-list {
    max-height: 240px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .pt-row {
    display: grid;
    grid-template-columns: 32px 1fr 1fr;
    gap: 8px;
    font-size: 12.5px;
    padding: 6px 10px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
  }
  .pt-num { opacity: 0.5; }
  .pt-art { opacity: 0.68; text-align: right; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pt-doc-bar { display: flex; gap: 10px; }
  .pt-doc-bar select {
    flex: 1;
    padding: 8px 12px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.06);
    color: inherit;
  }
  .pt-stats { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; }
  .pt-stat {
    padding: 14px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.05);
    text-align: center;
  }
  .pt-stat span { display: block; font-size: 12px; opacity: 0.7; }
  .pt-stat strong { font-size: 24px; }
  .pt-stat.warn strong { color: #fbbf24; }
  .pt-stat.danger strong { color: #f87171; }
  .pt-doc-actions { display: flex; gap: 10px; }
  .pt-empty { text-align: center; padding: 36px 16px; opacity: 0.65; }
</style>
