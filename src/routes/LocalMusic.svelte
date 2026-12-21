<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { FolderPlus, Music2, RefreshCw, Search, X } from '@lucide/svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';

  let { busy, onplay }: {
    busy: boolean;
    onplay: (paths: string[], index: number, shuffle: boolean) => void;
  } = $props();

  type Track = { path: string; title: string; artist: string; album: string };
  type Scan = { tracks: Track[]; unavailable: string[]; limited: boolean };
  const key = 'next-local-music-roots';
  let roots = $state<string[]>([]);
  let response = $state<Scan>({ tracks: [], unavailable: [], limited: false });
  let scanning = $state(false);
  let message = $state('');
  let query = $state('');
  let album = $state('');
  let visible = $state(100);

  const term = $derived(query.trim().toLocaleLowerCase());
  const albums = $derived([...new Set(response.tracks.map(track => track.album).filter(Boolean))].sort((a, b) => a.localeCompare(b)));
  const matching = $derived(response.tracks.filter(track =>
    (!album || album === track.album) && (!term || [track.title, track.artist, track.album].some(value => value.toLocaleLowerCase().includes(term)))));
  const enqueue = (index: number, shuffle = false) => {
    const start = Math.max(0, Math.min(index, matching.length - 2000));
    onplay(matching.slice(start, start + 2000).map(track => track.path), index - start, shuffle);
  };

  onMount(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
      if (Array.isArray(saved)) roots = saved.filter((root): root is string => typeof root === 'string').slice(0, 20);
    } catch {}
    if (roots.length) void refresh();
  });

  async function refresh() {
    scanning = true;
    message = '';
    try {
      response = roots.length ? await invoke<Scan>('scan_local_music', { roots }) : { tracks: [], unavailable: [], limited: false };
      if (album && !response.tracks.some(track => track.album === album)) album = '';
      visible = 100;
    } catch (error) {
      message = String(error);
    } finally {
      scanning = false;
    }
  }

  async function setRoots(next: string[]) {
    try {
      localStorage.setItem(key, JSON.stringify(next));
      roots = next;
      await refresh();
    } catch {
      message = '无法保存音乐目录设置。';
    }
  }

  async function chooseFolder() {
    try {
      const folder = await open({ directory: true, title: '选择本地音乐目录' });
      if (typeof folder === 'string' && !roots.some(root => root.toLowerCase() === folder.toLowerCase())) {
        await setRoots([...roots, folder]);
      }
    } catch (error) {
      message = String(error);
    }
  }
</script>

<section aria-label={t('本地音乐目录')}>
  <div class="actions">
    <button onclick={chooseFolder} disabled={scanning || roots.length >= 20}><FolderPlus size={18}/> {t('添加音乐目录')}</button>
    <button onclick={refresh} disabled={scanning || !roots.length}><RefreshCw size={16}/> {t('重新扫描')}</button>
  </div>
  {#each roots as root (root)}
    <div class="root">
      <span title={root}>{root}</span>
      {#if response.unavailable.includes(root)}<small>{t('目录不可用')}</small>{/if}
      <button class="remove" aria-label={`移除目录 ${root}`} disabled={scanning} onclick={() => setRoots(roots.filter(item => item !== root))}><X size={16}/></button>
    </div>
  {/each}
  {#if scanning}<p role="status">{t('正在扫描音乐目录…')}</p>{/if}
  {#if message}<p role="alert">{t(message)}</p>{/if}
  {#if response.limited}<p>{t('目录超出单次扫描范围，仅显示已扫描到的音乐。')}</p>{/if}
  {#if !scanning && !response.tracks.length}<p>{t(roots.length ? '目录里没有找到可播放的音频。' : '添加目录后，可以按专辑浏览和播放现有音乐文件。')}</p>{/if}
  {#if response.tracks.length}
    <div class="filters">
      <label><Search size={17}/><input type="search" aria-label={t('搜索本地音乐')} placeholder={t('搜索歌曲、艺人或专辑')} bind:value={query} oninput={() => visible = 100}/></label>
      <select aria-label={t('按专辑筛选')} bind:value={album} onchange={() => visible = 100}>
        <option value="">{t('所有专辑')}</option>
        {#each albums as name (name)}<option value={name}>{name}</option>{/each}
      </select>
    </div>
    <div class="actions">
      <button disabled={busy || scanning || !matching.length} onclick={() => enqueue(0)}>{t('播放全部')}</button>
      <button disabled={busy || scanning || !matching.length} onclick={() => enqueue(Math.floor(Math.random() * Math.min(matching.length, 2000)), true)}>{t('随机播放')}</button>
      <small>{t(`${matching.length} 首`)}{matching.length > 2000 ? ` · ${t('单次队列最多 2,000 首')}` : ''}</small>
    </div>
    <ul>
      {#each matching.slice(0, visible) as track, index (track.path)}
        <li><button disabled={busy || scanning} title={track.path} onclick={() => enqueue(index)}>
          <span class="icon"><Music2 size={17}/></span>
          <span><strong>{track.title}</strong><small>{[track.artist, track.album].filter(Boolean).join(' · ')}</small></span>
        </button></li>
      {/each}
    </ul>
    {#if matching.length > visible}<button onclick={() => visible += 100}>{t('显示更多')}</button>{/if}
  {/if}
</section>

<style>
  section { display:grid; gap:10px; }
  p,ul { margin:0; }
  p,small { color:var(--muted); }
  .actions,.filters { display:flex; gap:8px; align-items:center; flex-wrap:wrap; }
  button,.root,.filters label,select { border-radius:10px; background:var(--card); color:var(--ink); }
  button,.root { display:flex; align-items:center; gap:9px; padding:8px 12px; min-height:35px; text-align:left; }
  button:enabled:hover { background:var(--hover); }
  .root span { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .root small { white-space:nowrap; }
  .remove { min-height:30px; padding:6px; }
  .filters label { flex:1; display:flex; align-items:center; padding:0 10px; min-width:min(100%,210px); gap:7px; }
  input,select { min-height:38px; border:1px solid var(--border); color:var(--ink); }
  input { width:100%; border:0; background:transparent; }
  select { padding-inline:9px; max-width:100%; }
  ul { padding:0; list-style:none; display:grid; gap:3px; }
  li button { width:100%; min-height:49px; }
  li button > span:last-child { min-width:0; display:grid; }
  li strong,li small { overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
  .icon { flex:none; color:var(--accent); }
</style>

