<script lang="ts">
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);
  import { Download, FileText, Pause, Play, Plus, RotateCcw, Save, SkipBack, SkipForward, Trash2, Upload, X } from '@lucide/svelte';
  import { onMount, tick } from 'svelte';
  import type { LyricLine, LyricVersion } from './lyrics-store';

  type Row = {
    id: number;
    time: number;
    text: string;
    translation: string;
    voice: '' | 'v1' | 'v2';
    background: boolean;
  };

  let {
    song,
    initialLines = [],
    playing = false,
    getPosition,
    oncontrol,
    onsave,
    onclose,
  }: {
    song: { id: string; title: string; detail?: string };
    initialLines: LyricLine[];
    playing: boolean;
    getPosition: () => number;
    oncontrol: (command: any) => Promise<any>;
    onsave: (version: LyricVersion) => void;
    onclose: () => void;
  } = $props();

  let seq = 1;
  let rows = $state<Row[]>([]);
  let activeIndex = $state(0);
  let cursorTime = $state(0);
  let importOpen = $state(false);
  let rawDraft = $state('');
  let statusNote = $state('');
  let fileInput: HTMLInputElement;
  let listEl = $state<HTMLDivElement>();

  function toRows(lines: LyricLine[]): Row[] {
    if (!lines.length) {
      return [{ id: seq++, time: 0, text: '', translation: '', voice: '', background: false }];
    }
    return lines.map(l => ({
      id: seq++,
      time: Number.isFinite(l.time) && l.time >= 0 ? l.time : 0,
      text: l.text ?? '',
      translation: l.translation ?? '',
      voice: l.voice === 'v2' ? 'v2' : l.voice === 'v1' ? 'v1' : '',
      background: Boolean(l.background),
    }));
  }

  onMount(() => {
    rows = toRows(initialLines);
    const id = setInterval(() => {
      cursorTime = getPosition();
    }, 50);
    return () => clearInterval(id);
  });

  function formatStamp(sec: number): string {
    const clamped = Math.max(0, Number.isFinite(sec) ? sec : 0);
    const mins = Math.floor(clamped / 60);
    const rem = clamped - mins * 60;
    const whole = Math.floor(rem);
    const cs = Math.min(99, Math.round((rem - whole) * 100));
    return `${String(mins).padStart(2, '0')}:${String(whole).padStart(2, '0')}.${String(cs).padStart(2, '0')}`;
  }

  function parseStamp(input: string): number | null {
    const clean = input.trim().replace(/^\[|\]$/g, '');
    const match = clean.match(/^(\d{1,3}):(\d{1,2})(?:\.(\d{1,3}))?$/);
    if (!match) return null;
    const m = Number(match[1]);
    const s = Number(match[2]);
    const frac = match[3] ? Number('0.' + match[3]) : 0;
    if (s >= 60) return null;
    return m * 60 + s + frac;
  }

  function stampCurrentRow() {
    if (!rows.length) return;
    const idx = Math.max(0, Math.min(activeIndex, rows.length - 1));
    const t = Math.max(0, Math.round(getPosition() * 100) / 100);
    rows[idx].time = t;
    if (idx + 1 < rows.length) {
      activeIndex = idx + 1;
      void tick().then(() => {
        const el = listEl?.querySelector(`[data-row="${activeIndex}"]`);
        el?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
      });
    }
    statusNote = `已打轴第 ${idx + 1} 行 → ${formatStamp(t)}`;
  }

  function nudgeRow(index: number, delta: number) {
    rows[index].time = Math.max(0, Math.round((rows[index].time + delta) * 100) / 100);
  }

  function shiftAll(delta: number) {
    rows = rows.map(r => ({ ...r, time: Math.max(0, Math.round((r.time + delta) * 100) / 100) }));
    statusNote = `全部行时间已调整 ${delta > 0 ? '+' : ''}${delta.toFixed(1)} 秒`;
  }

  function cycleRole(index: number) {
    const r = rows[index];
    if (!r.background && r.voice !== 'v2') {
      r.voice = 'v2';
    } else if (r.voice === 'v2' && !r.background) {
      r.voice = '';
      r.background = true;
    } else {
      r.voice = '';
      r.background = false;
    }
  }

  function roleLabel(r: Row): string {
    if (r.background) return t('和声');
    if (r.voice === 'v2') return t('对唱');
    return t('主唱');
  }

  function insertAfter(index: number) {
    const baseTime = rows[index]?.time ?? 0;
    rows.splice(index + 1, 0, {
      id: seq++,
      time: baseTime + 1,
      text: '',
      translation: '',
      voice: '',
      background: false,
    });
    activeIndex = index + 1;
  }

  function removeRow(index: number) {
    if (rows.length <= 1) return;
    rows.splice(index, 1);
    if (activeIndex >= rows.length) activeIndex = rows.length - 1;
  }

  function importPlainOrLrc(raw: string) {
    const lines = raw.replace(/^\uFEFF/, '').split(/\r?\n/);
    const parsed: Row[] = [];
    for (const line of lines) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      const m = trimmed.match(/^\[(\d{1,3}:\d{1,2}(?:\.\d{1,3})?)\](.*)$/);
      if (m) {
        let rest = m[2].trim();
        let voice: '' | 'v1' | 'v2' = '';
        let background = false;
        if (rest.startsWith('v2:') || rest.startsWith('[v2:]')) {
          voice = 'v2';
          rest = rest.replace(/^(?:v2:|\[v2:\])\s*/, '');
        } else if (rest.startsWith('bg:') || rest.startsWith('[bg:]')) {
          background = true;
          rest = rest.replace(/^(?:bg:|\[bg:\])\s*/, '');
        }
        parsed.push({
          id: seq++,
          time: parseStamp(m[1]) ?? 0,
          text: rest,
          translation: '',
          voice,
          background,
        });
      } else if (!/^\[[a-z]+:.*\]$/i.test(trimmed)) {
        parsed.push({
          id: seq++,
          time: parsed.length ? parsed[parsed.length - 1].time + 2 : 0,
          text: trimmed,
          translation: '',
          voice: '',
          background: false,
        });
      }
    }
    if (!parsed.length) {
      statusNote = '未识别到有效歌词行';
      return;
    }
    rows = parsed;
    activeIndex = 0;
    importOpen = false;
    statusNote = `已导入 ${parsed.length} 行歌词，可按空格边听边打轴。`;
  }

  function buildLrcText(): string {
    const header = [
      `[ti:${song.title}]`,
      song.detail ? `[ar:${song.detail.split(' • ')[0]}]` : '',
    ].filter(Boolean);
    const body = [...rows]
      .filter(r => r.text.trim())
      .sort((a, b) => a.time - b.time)
      .map(r => {
        const prefix = r.background ? '[bg:] ' : r.voice === 'v2' ? '[v2:] ' : '';
        return `[${formatStamp(r.time)}]${prefix}${r.text.trim()}`;
      });
    return [...header, ...body].join('\n');
  }

  function exportLrcFile() {
    const text = buildLrcText();
    const blob = new Blob([text], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${(song.title || 'lyrics').replace(/[\\/:*?"<>|]/g, '_')}.lrc`;
    a.click();
    URL.revokeObjectURL(url);
  }

  function saveVersion() {
    const clean = [...rows]
      .filter(r => r.text.trim())
      .sort((a, b) => a.time - b.time)
      .map<LyricLine>(r => ({
        time: r.time,
        text: r.text.trim(),
        ...(r.translation.trim() ? { translation: r.translation.trim() } : {}),
        ...(r.voice ? { voice: r.voice } : {}),
        ...(r.background ? { background: true } : {}),
      }));
    if (!clean.length) {
      statusNote = '请至少填写一行歌词再保存。';
      return;
    }
    onsave({
      id: 'legacy',
      name: '时间轴打轴歌词',
      synced: true,
      lines: clean,
    });
    onclose();
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.isComposing) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (importOpen) importOpen = false;
      else onclose();
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target && target.closest('input, textarea')) return;
    if (e.code === 'Space' && !importOpen) {
      e.preventDefault();
      stampCurrentRow();
    }
  }

  onMount(() => {
    window.addEventListener('keydown', onWindowKeydown, true);
    return () => window.removeEventListener('keydown', onWindowKeydown, true);
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="te-backdrop" onclick={e => e.target === e.currentTarget && onclose()}>
  <div class="te-modal" role="dialog" aria-modal="true" aria-labelledby="te-title">
    <header class="te-head">
      <div>
        <h2 id="te-title">{t('可视化歌词打轴编辑器')}</h2>
        <p>{song.title} · {t('按「空格」键或在播放到对应位置时点击「打轴当前行」')}</p>
      </div>
      <button class="te-close" aria-label={t('关闭打轴编辑器')} onclick={onclose}><X size={18} /></button>
    </header>

    <div class="te-transport">
      <div class="te-left">
        <button class="te-btn" onclick={() => void oncontrol({ type: 'seek', value: Math.max(0, getPosition() - 2) })} title={t('快退 2 秒')}>
          <SkipBack size={14} /> −2s
        </button>
        <button class="te-btn primary" onclick={() => void oncontrol({ type: 'toggle' })}>
          {#if playing}<Pause size={14} /> {t('暂停')}{:else}<Play size={14} /> {t('播放')}{/if}
        </button>
        <button class="te-btn" onclick={() => void oncontrol({ type: 'seek', value: getPosition() + 2 })} title={t('快进 2 秒')}>
          +2s <SkipForward size={14} />
        </button>
        <span class="te-clock">{formatStamp(cursorTime)}</span>
      </div>
      <div class="te-right">
        <button class="te-btn accent" onclick={stampCurrentRow}>
          {t(`敲击打轴 第 ${activeIndex + 1} 行 (Space)`)}
        </button>
      </div>
    </div>

    <div class="te-tools">
      <button class="te-chip" onclick={() => { rawDraft = buildLrcText(); importOpen = !importOpen; }}>
        <FileText size={13} /> {t('粘贴文本 / LRC')}
      </button>
      <button class="te-chip" onclick={() => fileInput.click()}>
        <Upload size={13} /> {t('导入 .lrc 文件')}
      </button>
      <input
        hidden
        type="file"
        accept=".lrc,.txt"
        bind:this={fileInput}
        onchange={async e => {
          const input = e.currentTarget;
          const f = input.files?.[0];
          if (f) importPlainOrLrc(await f.text());
          input.value = '';
        }}
      />
      <button class="te-chip" onclick={() => shiftAll(-0.5)}><RotateCcw size={12} /> {t('整体 −0.5s')}</button>
      <button class="te-chip" onclick={() => shiftAll(0.5)}>{t('整体 +0.5s')}</button>
      <button class="te-chip" onclick={exportLrcFile}><Download size={13} /> {t('导出 .lrc')}</button>
      {#if statusNote}<span class="te-status">{t(statusNote)}</span>{/if}
    </div>

    {#if importOpen}
      <div class="te-import">
        <textarea bind:value={rawDraft} rows={7} placeholder={t('在此粘贴纯文本歌词（一行一句）或已有 LRC 内容…')}></textarea>
        <div class="te-import-actions">
          <button class="te-btn" onclick={() => (importOpen = false)}>{t('取消')}</button>
          <button class="te-btn primary" onclick={() => importPlainOrLrc(rawDraft)}>{t('解析并载入行列表')}</button>
        </div>
      </div>
    {:else}
      <div class="te-rows" bind:this={listEl}>
        {#each rows as row, i (row.id)}
          <div class="te-row" class:active={i === activeIndex} data-row={i}>
            <button
              class="te-idx"
              onclick={() => (activeIndex = i)}
              title={t('选中该行准备打轴')}
            >
              {i + 1}
            </button>
            <button
              class="te-stamp"
              onclick={() => {
                activeIndex = i;
                void oncontrol({ type: 'seek', value: Math.max(0, row.time - 0.5) });
              }}
              title={t('点击跳转到该句前 0.5 秒试听')}
            >
              {formatStamp(row.time)}
            </button>
            <button class="te-mini" onclick={() => nudgeRow(i, -0.1)} title={t('提前 0.1 秒')}>−0.1</button>
            <button class="te-mini" onclick={() => nudgeRow(i, 0.1)} title={t('延后 0.1 秒')}>+0.1</button>
            <button
              class="te-role"
              class:duet={row.voice === 'v2'}
              class:bg={row.background}
              onclick={() => cycleRole(i)}
              title={t('切换主唱 / 对唱(v2) / 和声(bg)')}
            >
              {roleLabel(row)}
            </button>
            <input
              class="te-text"
              type="text"
              placeholder={t('输入歌词文本…')}
              bind:value={row.text}
              onfocus={() => (activeIndex = i)}
            />
            <input
              class="te-trans"
              type="text"
              placeholder={t('译文（可选）')}
              bind:value={row.translation}
              onfocus={() => (activeIndex = i)}
            />
            <button class="te-icon" onclick={() => insertAfter(i)} title={t('下方插入一行')}><Plus size={14} /></button>
            <button class="te-icon danger" disabled={rows.length <= 1} onclick={() => removeRow(i)} title={t('删除此行')}><Trash2 size={14} /></button>
          </div>
        {/each}
      </div>
    {/if}

    <footer class="te-foot">
      <span>{t(`共 ${rows.filter(r => r.text.trim()).length} 句有效歌词`)}</span>
      <div class="te-foot-actions">
        <button class="te-btn" onclick={onclose}>{t('取消')}</button>
        <button class="te-btn primary" onclick={saveVersion}><Save size={14} /> {t('保存并固定为当前歌词')}</button>
      </div>
    </footer>
  </div>
</div>

<style>
  .te-backdrop { position: fixed; inset: 0; z-index: 95; background: rgba(6, 7, 12, 0.72); display: grid; place-items: center; padding: 18px; backdrop-filter: blur(8px); }
  .te-modal { width: min(900px, 100%); height: min(86vh, 720px); background: var(--card); color: var(--ink); border: 1px solid var(--border); border-radius: 18px; display: flex; flex-direction: column; overflow: hidden; box-shadow: 0 24px 64px rgba(0,0,0,0.45); }
  .te-head { display: flex; justify-content: space-between; align-items: flex-start; padding: 16px 20px 10px; border-bottom: 1px solid var(--border); }
  .te-head h2 { margin: 0; font-size: 17px; }
  .te-head p { margin: 3px 0 0; font-size: 12px; color: var(--muted); }
  .te-close { width: 32px; height: 32px; border-radius: 8px; display: grid; place-items: center; color: var(--muted); }
  .te-close:hover { background: var(--hover); color: var(--ink); }
  .te-transport { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 10px; padding: 10px 20px; background: var(--surface); border-bottom: 1px solid var(--border); }
  .te-left, .te-right { display: flex; align-items: center; gap: 8px; }
  .te-clock { font-variant-numeric: tabular-nums; font-weight: 700; font-size: 15px; color: var(--accent); padding: 4px 10px; background: var(--card); border-radius: 8px; border: 1px solid var(--border); }
  .te-tools { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; padding: 8px 20px; border-bottom: 1px solid var(--border); }
  .te-chip { display: inline-flex; align-items: center; gap: 5px; font-size: 12px; padding: 5px 9px; border-radius: 8px; background: var(--surface); border: 1px solid var(--border); color: var(--ink); }
  .te-chip:hover { background: var(--hover); }
  .te-status { margin-left: auto; font-size: 12px; color: var(--accent); }
  .te-btn { display: inline-flex; align-items: center; gap: 6px; padding: 7px 12px; border-radius: 9px; background: var(--card); border: 1px solid var(--border); color: var(--ink); font-size: 12.5px; }
  .te-btn:hover { background: var(--hover); }
  .te-btn.primary, .te-btn.accent { background: var(--accent); color: var(--on-accent, #16151a); border-color: var(--accent); font-weight: 600; }
  .te-rows { flex: 1; overflow-y: auto; padding: 12px 16px; display: flex; flex-direction: column; gap: 6px; }
  .te-row { display: grid; grid-template-columns: 32px 76px auto auto 50px minmax(180px, 1.4fr) minmax(110px, 0.9fr) 28px 28px; gap: 6px; align-items: center; padding: 6px 8px; border-radius: 10px; background: var(--surface); border: 1px solid transparent; }
  .te-row.active { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 10%, var(--surface)); }
  .te-idx { font-size: 11px; color: var(--muted); text-align: center; padding: 4px; border-radius: 6px; }
  .te-stamp { font-variant-numeric: tabular-nums; font-size: 12px; font-weight: 600; padding: 4px 6px; border-radius: 6px; background: var(--card); border: 1px solid var(--border); color: var(--accent); }
  .te-mini { font-size: 11px; padding: 4px 6px; border-radius: 6px; background: var(--card); border: 1px solid var(--border); color: var(--muted); }
  .te-mini:hover { color: var(--ink); }
  .te-role { font-size: 11px; padding: 4px 6px; border-radius: 6px; background: var(--card); border: 1px solid var(--border); color: var(--muted); }
  .te-role.duet { color: #38bdf8; border-color: #38bdf866; }
  .te-role.bg { color: #c084fc; border-color: #c084fc66; }
  .te-text, .te-trans { min-width: 0; padding: 5px 8px; border-radius: 7px; border: 1px solid var(--border); background: var(--card); color: var(--ink); font: inherit; font-size: 12.5px; }
  .te-text:focus, .te-trans:focus { outline: none; border-color: var(--accent); }
  .te-icon { width: 28px; height: 28px; border-radius: 6px; display: grid; place-items: center; color: var(--muted); }
  .te-icon:hover:enabled { background: var(--hover); color: var(--ink); }
  .te-icon.danger:hover:enabled { color: #f87171; }
  .te-import { flex: 1; padding: 14px 20px; display: flex; flex-direction: column; gap: 10px; }
  .te-import textarea { flex: 1; width: 100%; resize: none; padding: 10px; border-radius: 10px; border: 1px solid var(--border); background: var(--surface); color: var(--ink); font: inherit; font-size: 13px; }
  .te-import-actions { display: flex; justify-content: flex-end; gap: 8px; }
  .te-foot { display: flex; justify-content: space-between; align-items: center; padding: 12px 20px; border-top: 1px solid var(--border); background: var(--surface); font-size: 12px; color: var(--muted); }
  .te-foot-actions { display: flex; gap: 8px; }
</style>
