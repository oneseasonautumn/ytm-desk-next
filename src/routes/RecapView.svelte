<script lang="ts">
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { BarChart3, Calendar, Clock, CloudDownload, ListPlus, Music2, Play, Sparkles, UserRound } from '@lucide/svelte';
  import { periodStats, readStats, writeStats, yearlyRecap, type Day } from './listening-stats';
  import { safeSetItem } from './storage-quota';
  import type { Translate } from '../i18n';

  type Card = { id: string; title: string; detail: string; cover: string };
  let {
    onplay,
    onqueue,
    translate: t = (s: string) => s,
  }: {
    onplay: (song: Card) => void;
    onqueue: (songs: Card[], mode: 'play' | 'next' | 'append') => void;
    translate?: Translate;
  } = $props();

  let mode = $state<'7d' | '30d' | 'year'>('year');
  let statsRevision = $state(0);
  let syncingCloud = $state(false);
  let syncMessage = $state('');
  const days = $derived.by(() => {
    void statsRevision;
    return readStats();
  });

  async function pullListenBrainz() {
    if (!isTauri() || syncingCloud) return;
    syncingCloud = true;
    syncMessage = '';
    try {
      const listens = await invoke<{ listenedAt: number; title: string; artist: string; videoId: string }[]>(
        'listenbrainz_pull_recap',
        { count: 300 },
      );
      if (!listens.length) {
        syncMessage = '云端暂无可导入的 ListenBrainz 播放记录。';
        return;
      }
      const seenKey = 'next-lb-imported-ts';
      let seen = new Set<number>();
      try {
        const arr = JSON.parse(localStorage.getItem(seenKey) ?? '[]');
        if (Array.isArray(arr)) seen = new Set(arr.filter((n): n is number => typeof n === 'number'));
      } catch {}

      const existing = readStats();
      const byDate = new Map<string, Day>(existing.map(d => [d.date, { ...d, tracks: { ...d.tracks } }]));
      let added = 0;

      for (const item of listens) {
        if (seen.has(item.listenedAt)) continue;
        seen.add(item.listenedAt);
        const dt = new Date(item.listenedAt * 1000);
        const date = [dt.getFullYear(), dt.getMonth() + 1, dt.getDate()]
          .map((v, i) => String(v).padStart(i ? 2 : 4, '0'))
          .join('-');
        let day = byDate.get(date);
        if (!day) {
          day = { date, seconds: 0, starts: 0, tracks: {} };
          byDate.set(date, day);
        }
        day.starts += 1;
        day.seconds += 180;
        const tid = (item.videoId ? `song-${item.videoId}` : `lb-${item.title.toLowerCase()}-${item.artist.toLowerCase()}`).slice(0, 80);
        const prev = day.tracks[tid];
        day.tracks[tid] = {
          title: item.title.slice(0, 120),
          artist: item.artist.slice(0, 80),
          count: (prev?.count ?? 0) + 1,
        };
        added += 1;
      }

      if (added > 0) {
        const merged = [...byDate.values()].sort((a, b) => b.date.localeCompare(a.date)).slice(0, 366);
        const saved = writeStats(merged);
        if (!saved.ok) {
          syncMessage = '本地存储空间不足，无法保存云端播放记录。';
          return;
        }
        safeSetItem(seenKey, JSON.stringify([...seen].slice(-1000)));
        statsRevision += 1;
        syncMessage = `已从 ListenBrainz 合并 ${added} 条云端播放记录到本机 Recap。`;
      } else {
        syncMessage = '云端记录均已同步过，无需重复导入。';
      }
    } catch (e) {
      syncMessage = String(e);
    } finally {
      syncingCloud = false;
    }
  }
  const currentYear = new Date().getFullYear();
  const recap = $derived(yearlyRecap(days, currentYear));
  const stats7 = $derived(periodStats(days, 7));
  const stats30 = $derived(periodStats(days, 30));

  const activeSummary = $derived(
    mode === 'year'
      ? { starts: recap.starts, seconds: recap.seconds, days: recap.days, songs: recap.songs, artists: recap.artists }
      : mode === '30d'
        ? { ...stats30, songs: stats30.songs.map((s, i) => ({ ...s, id: `s30-${i}` })) }
        : { ...stats7, songs: stats7.songs.map((s, i) => ({ ...s, id: `s7-${i}` })) },
  );

  const maxMonthSec = $derived(Math.max(1, ...recap.months.map(m => m.seconds)));

  function formatDuration(sec: number): string {
    const mins = Math.floor(sec / 60);
    if (mins < 60) return `${mins} ${t('分钟')}`;
    const hours = (mins / 60).toFixed(1);
    return `${hours} ${t('小时')}`;
  }

  function toCard(song: { id?: string; title: string; artist: string }): Card {
    return {
      id: song.id && /^[\w-]{11}$/.test(song.id) ? song.id : '',
      title: song.title,
      detail: song.artist,
      cover: song.id && /^[\w-]{11}$/.test(song.id) ? `https://i.ytimg.com/vi/${song.id}/hqdefault.jpg` : '',
    };
  }
</script>

<div class="recap-page">
  <header class="recap-head">
    <div class="recap-title">
      <BarChart3 size={22} />
      <div>
        <h2>{t('听歌统计与年度 Recap')}</h2>
        <p>{t('本机累计播放记录、常听歌曲排行与年度音乐回顾')}</p>
      </div>
    </div>
    <div class="recap-tabs" role="tablist">
      <button class="pill" class:active={mode === '7d'} onclick={() => (mode = '7d')}>{t('近 7 天')}</button>
      <button class="pill" class:active={mode === '30d'} onclick={() => (mode = '30d')}>{t('近 30 天')}</button>
      <button class="pill" class:active={mode === 'year'} onclick={() => (mode = 'year')}>
        <Sparkles size={14} /> {currentYear} {t('年度 Recap')}
      </button>
      <button class="pill" disabled={syncingCloud} onclick={() => void pullListenBrainz()}>
        <CloudDownload size={14} /> {syncingCloud ? t('同步中…') : t('同步云端记录')}
      </button>
    </div>
  </header>

  {#if syncMessage}
    <p class="recap-sync-msg" role="status">{t(syncMessage)}</p>
  {/if}

  <div class="recap-cards">
    <div class="stat-card">
      <span class="stat-label"><Music2 size={14} /> {t('播放次数')}</span>
      <strong>{activeSummary.starts}</strong>
    </div>
    <div class="stat-card">
      <span class="stat-label"><Clock size={14} /> {t('听歌时长')}</span>
      <strong>{formatDuration(activeSummary.seconds)}</strong>
    </div>
    <div class="stat-card">
      <span class="stat-label"><Calendar size={14} /> {t('活跃天数')}</span>
      <strong>{activeSummary.days} {t('天')}</strong>
    </div>
    <div class="stat-card">
      <span class="stat-label"><UserRound size={14} /> {t('上榜艺人')}</span>
      <strong>{activeSummary.artists.length}</strong>
    </div>
  </div>

  {#if mode === 'year'}
    <section class="recap-section">
      <h3>{currentYear} {t('各月听歌时长分布')}</h3>
      <div class="month-bars">
        {#each recap.months as m (m.month)}
          <div class="month-col" title={`${m.month} · ${formatDuration(m.seconds)} · ${t(`${m.starts} 次`)}`}>
            <div class="month-track">
              <div class="month-fill" style:height={`${Math.max(4, Math.round((m.seconds / maxMonthSec) * 100))}%`}></div>
            </div>
            <span>{m.month}</span>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <div class="recap-columns">
    <section class="recap-section">
      <div class="section-head">
        <h3>{t('Top 歌曲榜单')}</h3>
        {#if mode === 'year' && recap.songs.some(s => /^[\w-]{11}$/.test(s.id))}
          <button
            class="pill"
            onclick={() => onqueue(recap.songs.filter(s => /^[\w-]{11}$/.test(s.id)).map(toCard), 'play')}
          >
            <ListPlus size={14} /> {t('播放全部')}
          </button>
        {/if}
      </div>
      {#if !activeSummary.songs.length}
        <p class="recap-empty">{t('暂无播放统计数据，播放几首歌曲后将自动生成。')}</p>
      {:else}
        <ol class="rank-list">
          {#each activeSummary.songs as song, idx (`${song.title}-${idx}`)}
            {@const card = toCard(song)}
            <li>
              <span class="rank-num">{idx + 1}</span>
              <div class="rank-info">
                <strong>{song.title}</strong>
                <small>{song.artist || t('未知艺人')}</small>
              </div>
              <span class="rank-count">{t(`${song.count} 次`)}</span>
              {#if card.id}
                <button class="icon" title={t('播放')} onclick={() => onplay(card)}><Play size={14} /></button>
              {/if}
            </li>
          {/each}
        </ol>
      {/if}
    </section>

    <section class="recap-section">
      <h3>{t('Top 艺人榜单')}</h3>
      {#if !activeSummary.artists.length}
        <p class="recap-empty">{t('暂无艺人统计数据。')}</p>
      {:else}
        <ol class="rank-list">
          {#each activeSummary.artists as [artist, count], idx (`${artist}-${idx}`)}
            <li>
              <span class="rank-num">{idx + 1}</span>
              <div class="rank-info">
                <strong>{artist}</strong>
              </div>
              <span class="rank-count">{t(`${count} 次`)}</span>
            </li>
          {/each}
        </ol>
      {/if}
    </section>
  </div>
</div>

<style>
  .recap-page { height: 100%; overflow: auto; padding: 18px var(--pad) 34px; display: flex; flex-direction: column; gap: 18px; }
  .recap-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 12px; }
  .recap-title { display: flex; align-items: center; gap: 12px; }
  .recap-title h2 { margin: 0; font-size: 20px; }
  .recap-title p { margin: 2px 0 0; font-size: 12px; color: var(--muted); }
  .recap-tabs { display: flex; flex-wrap: wrap; gap: 8px; }
  .recap-tabs .pill.active { background: var(--accent); color: var(--on-accent); border-color: transparent; }
  .recap-cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(145px, 1fr)); gap: 12px; }
  .stat-card {
    padding: 14px; border-radius: var(--card-corner); border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface) 82%, transparent); display: flex; flex-direction: column; gap: 6px;
  }
  .stat-label { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .stat-card strong { font-size: 22px; }
  .recap-section {
    padding: 14px; border-radius: var(--card-corner); border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface) 74%, transparent);
  }
  .recap-section h3 { margin: 0 0 12px; font-size: 15px; }
  .section-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px; }
  .section-head h3 { margin: 0; }
  .month-bars { display: grid; grid-template-columns: repeat(12, 1fr); gap: 8px; height: 110px; align-items: end; }
  .month-col { display: flex; flex-direction: column; align-items: center; gap: 4px; height: 100%; }
  .month-track { flex: 1; width: 100%; max-width: 24px; display: flex; align-items: flex-end; background: color-mix(in srgb, var(--border) 45%, transparent); border-radius: 6px; overflow: hidden; }
  .month-fill { width: 100%; background: var(--accent); border-radius: 6px; min-height: 4px; }
  .month-col span { font-size: 10px; color: var(--muted); }
  .recap-columns { display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 14px; }
  .recap-empty { color: var(--muted); font-size: 13px; margin: 8px 0; }
  .rank-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .rank-list li { display: flex; align-items: center; gap: 10px; padding: 6px 8px; border-radius: 8px; background: color-mix(in srgb, var(--card) 60%, transparent); }
  .rank-num { width: 22px; text-align: center; font-weight: 700; font-size: 12px; color: var(--accent); }
  .rank-info { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .rank-info strong, .rank-info small { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .rank-info strong { font-size: 13px; }
  .rank-info small { font-size: 11px; color: var(--muted); }
  .rank-count { font-size: 11px; color: var(--muted); flex-shrink: 0; }
</style>
