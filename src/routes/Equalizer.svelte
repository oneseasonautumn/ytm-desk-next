<script module lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  export type Profile = {
    enabled: boolean;
    preamp: number;
    gains: number[];
    balance: number;
    headroom: boolean;
  };
  const storageKey = 'equalizer-profile';
  const flat = () => Array<number>(10).fill(0);
  const defaults = (): Profile => ({
    enabled: false,
    preamp: 0,
    gains: flat(),
    balance: 0,
    headroom: false
  });

  export function load(key = storageKey): Profile {
    try {
      const p = JSON.parse(localStorage.getItem(key) ?? 'null');
      if (
        typeof p?.enabled === 'boolean' &&
        Number.isFinite(p.preamp) &&
        Array.isArray(p.gains) &&
        p.gains.length === 10 &&
        p.gains.every(Number.isFinite)
      ) {
        return {
          ...p,
          balance: Number.isFinite(p.balance) ? p.balance : 0,
          headroom: p.headroom === true
        };
      }
    } catch {}
    return defaults();
  }

  export function apply(profile: Profile) {
    return invoke('control_playback', { command: { type: 'equalizer', value: profile } });
  }

  export function restoreEqualizer() {
    return apply(load());
  }
</script>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import { eqPresets as presets } from './eq-presets';
  import { readLocale, translate as rawTranslate } from '../i18n';
  const t = (s: string) => rawTranslate(readLocale(), s);

  let { fallback = false }: { fallback?: boolean } = $props();
  let profile = $state<Profile>(load());
  let message = $state('');
  let slot = $state(1);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let autoEqQuery = $state('');
  let autoEqResults = $state<{ name: string; source: string; path: string }[]>([]);
  let autoEqBusy = $state(false);
  let autoEqActive = $state('');

  const builtInAutoEq: { name: string; preamp: number; gains: number[] }[] = [
    { name: 'Sony WH-1000XM5', preamp: -4.2, gains: [-2.8, -4.1, -3.5, -1.6, 0.8, 2.4, 3.6, 2.9, 1.5, -0.5] },
    { name: 'Apple AirPods Pro 2', preamp: -3.5, gains: [0.4, -0.8, -1.2, -0.5, 0.9, 1.8, 2.5, 1.2, -1.1, 0.8] },
    { name: 'Sennheiser HD 600', preamp: -5.4, gains: [4.8, 2.9, 0.6, -0.4, -0.8, -1.1, -0.4, -2.1, 1.4, 2.2] },
    { name: 'Audio-Technica ATH-M50x', preamp: -4.8, gains: [1.5, -2.4, -3.2, -0.9, 1.2, 2.6, 1.8, -1.6, -2.8, 1.4] },
  ];

  function applyAutoEqValues(name: string, preamp: number, gains: number[]) {
    autoEqActive = name;
    commit({ ...profile, enabled: true, preamp, gains: [...gains] });
    message = `已套用 AutoEQ 耳机校准：${name}`;
  }

  async function searchAutoEq() {
    const q = autoEqQuery.trim();
    if (!q || autoEqBusy) return;
    autoEqBusy = true;
    message = '';
    try {
      autoEqResults = await invoke<{ name: string; source: string; path: string }[]>('autoeq_search', { query: q });
      if (!autoEqResults.length) message = '未在 AutoEQ 数据库找到匹配耳机型号。';
    } catch (e) {
      message = String(e);
    } finally {
      autoEqBusy = false;
    }
  }

  async function applyRemoteAutoEq(entry: { name: string; path: string }) {
    autoEqBusy = true;
    message = '';
    try {
      const res = await invoke<{ name: string; preamp: number; gains: number[] }>('autoeq_fetch', {
        name: entry.name,
        path: entry.path,
      });
      applyAutoEqValues(res.name, res.preamp, res.gains);
      autoEqResults = [];
    } catch (e) {
      message = String(e);
    } finally {
      autoEqBusy = false;
    }
  }

  const bands = [
    { freq: '31.25 Hz', label: '31', desc: '次重低音' },
    { freq: '62.5 Hz', label: '62', desc: '重低音' },
    { freq: '125 Hz', label: '125', desc: '低频' },
    { freq: '250 Hz', label: '250', desc: '中低频' },
    { freq: '500 Hz', label: '500', desc: '中频基频' },
    { freq: '1 kHz', label: '1k', desc: '中频人声' },
    { freq: '2 kHz', label: '2k', desc: '人声泛音' },
    { freq: '4 kHz', label: '4k', desc: '高频明亮' },
    { freq: '8 kHz', label: '8k', desc: '高频细节' },
    { freq: '16 kHz', label: '16k', desc: '极高频空气感' }
  ];

  function commit(next: Profile) {
    profile = next;
    try {
      localStorage.setItem(storageKey, JSON.stringify(next));
    } catch {}
    clearTimeout(timer);
    timer = setTimeout(() => {
      timer = undefined;
      void apply(next).then(
        () => {
          message = '';
        },
        error => {
          message = String(error);
        }
      );
    }, 80);
  }

  function updateBand(index: number, val: number) {
    const clamped = Math.max(-12, Math.min(12, Math.round(val * 2) / 2));
    const nextGains = profile.gains.map((g, i) => (i === index ? clamped : g));
    commit({ ...profile, gains: nextGains });
  }

  function resetBands() {
    commit({ ...profile, gains: flat(), preamp: 0 });
  }

  function applyPreset(preset: typeof presets[0]) {
    commit({
      ...profile,
      enabled: true,
      gains: [...preset.gains],
      preamp: preset.preamp
    });
  }

  function activePresetId(): string {
    for (const p of presets) {
      if (
        p.preamp === profile.preamp &&
        p.gains.every((g, idx) => Math.abs(g - profile.gains[idx]) < 0.1)
      ) {
        return p.id;
      }
    }
    return 'custom';
  }

  function saveSlot() {
    try {
      localStorage.setItem(storageKey + ':' + slot, JSON.stringify(profile));
      message = `已保存到自定义预设 ${slot}`;
    } catch {
      message = '无法保存预设';
    }
  }

  function loadSlot() {
    const key = storageKey + ':' + slot;
    const raw = localStorage.getItem(key);
    if (raw) {
      commit(load(key));
      message = `已载入自定义预设 ${slot}`;
    } else {
      message = `自定义预设 ${slot} 暂未保存`;
    }
  }

  // Generate smooth SVG curve through the 10 band points
  function getCurvePath(gains: number[]): string {
    const points = gains.map((g, i) => ({
      x: 25 + i * 50,
      y: 60 - (Math.max(-12, Math.min(12, g)) / 12) * 45
    }));
    let d = `M ${points[0].x} ${points[0].y}`;
    for (let i = 0; i < points.length - 1; i++) {
      const p0 = points[i === 0 ? 0 : i - 1];
      const p1 = points[i];
      const p2 = points[i + 1];
      const p3 = points[i + 2 < points.length ? i + 2 : i + 1];
      const cp1x = p1.x + (p2.x - p0.x) / 6;
      const cp1y = p1.y + (p2.y - p0.y) / 6;
      const cp2x = p2.x - (p3.x - p1.x) / 6;
      const cp2y = p2.y - (p3.y - p1.y) / 6;
      d += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${p2.x} ${p2.y}`;
    }
    return d;
  }

  function getAreaPath(gains: number[]): string {
    const linePath = getCurvePath(gains);
    const lastX = 25 + 9 * 50;
    const firstX = 25;
    return `${linePath} L ${lastX} 60 L ${firstX} 60 Z`;
  }

  onDestroy(() => {
    if (timer !== undefined) {
      clearTimeout(timer);
      void apply($state.snapshot(profile)).catch(() => {});
    }
  });

  const activeId = $derived(activePresetId());
  const curveD = $derived(getCurvePath(profile.gains));
  const areaD = $derived(getAreaPath(profile.gains));
</script>

<div class="eq-card" class:eq-active={profile.enabled} class:eq-bypass={!profile.enabled}>
  <!-- Header: Title, Power Switch, Headroom -->
  <div class="eq-header">
    <div class="eq-title-group">
      <div class="eq-icon-badge" class:badge-active={profile.enabled}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M4 12v3M8 8v11M12 4v16M16 10v7M20 7v10" stroke-linecap="round" />
        </svg>
      </div>
      <div>
        <div class="eq-title-row">
          <h4 class="eq-title">{t('10 频段专业均衡器')}</h4>
          <span class="eq-state-chip" class:chip-on={profile.enabled}>
            {t(profile.enabled ? '已启用' : '已旁通')}
          </span>
        </div>
        <p class="eq-subtitle">{t('31 Hz - 16 kHz 频段精细微调，支持实时频谱曲线')}</p>
      </div>
    </div>

    <div class="eq-header-actions">
      <label class="eq-switch-label" title={t('开启后增益过大时自动压缩避免数码爆音')}>
        <input
          type="checkbox"
          checked={profile.headroom}
          onchange={e => commit({ ...profile, headroom: e.currentTarget.checked })}
        />
        <span class="switch-title">{t('防破音余量')}</span>
      </label>

      <button
        type="button"
        class="eq-power-btn"
        class:power-on={profile.enabled}
        onclick={() => commit({ ...profile, enabled: !profile.enabled })}
        title={t(profile.enabled ? '点击旁通均衡器' : '点击启用均衡器')}
      >
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.4">
          <path d="M12 2v10M18.36 6.64A9 9 0 1 1 5.63 6.64" stroke-linecap="round" />
        </svg>
        <span>{t(profile.enabled ? '开' : '关')}</span>
      </button>
    </div>
  </div>

  {#if fallback}
    <div class="eq-fallback-banner" role="status">
      <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor">
        <path d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm1 15h-2v-2h2v2zm0-4h-2V7h2v6z"/>
      </svg>
      <span>{t('当前正在使用兼容播放，均衡器将在原生或 libmpv 音频恢复时生效。')}</span>
    </div>
  {/if}

  <!-- Master Controls: Preamp & Balance -->
  <div class="eq-master-bar">
    <div class="eq-master-item">
      <div class="master-label-row">
        <span class="master-name">{t('前级增益 (Preamp)')}</span>
        <button
          type="button"
          class="val-chip"
          class:chip-boost={profile.preamp > 0}
          class:chip-cut={profile.preamp < 0}
          title={t('双击恢复 0 dB')}
          ondblclick={() => commit({ ...profile, preamp: 0 })}
        >
          {profile.preamp > 0 ? '+' : ''}{profile.preamp} dB
        </button>
      </div>
      <input
        type="range"
        min="-24"
        max="24"
        step="1"
        value={profile.preamp}
        class="eq-h-slider"
        aria-label="前级增益"
        oninput={e => commit({ ...profile, preamp: e.currentTarget.valueAsNumber })}
        ondblclick={() => commit({ ...profile, preamp: 0 })}
      />
    </div>

    <div class="eq-master-item">
      <div class="master-label-row">
        <span class="master-name">{t('立体声平衡 (Balance)')}</span>
        <button
          type="button"
          class="val-chip"
          title={t('双击恢复居中')}
          ondblclick={() => commit({ ...profile, balance: 0 })}
        >
          {profile.balance === 0
            ? t('居中')
            : `${t(profile.balance < 0 ? '左' : '右')} ${Math.round(100 * Math.abs(profile.balance))}%`}
        </button>
      </div>
      <input
        type="range"
        min="-1"
        max="1"
        step="0.02"
        value={profile.balance}
        class="eq-h-slider"
        aria-label={t('立体声平衡')}
        oninput={e => commit({ ...profile, balance: e.currentTarget.valueAsNumber })}
        ondblclick={() => commit({ ...profile, balance: 0 })}
      />
    </div>
  </div>

  <!-- Realtime Response Curve Visualizer -->
  <div class="eq-curve-box" aria-hidden="true">
    <svg viewBox="0 0 500 120" preserveAspectRatio="none" class="eq-curve-svg">
      <defs>
        <linearGradient id="eqAreaGrad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="var(--accent, #a3efd8)" stop-opacity="0.32" />
          <stop offset="50%" stop-color="var(--accent, #a3efd8)" stop-opacity="0.06" />
          <stop offset="100%" stop-color="var(--accent, #a3efd8)" stop-opacity="0.0" />
        </linearGradient>
      </defs>

      <!-- Reference Grid Lines -->
      <line x1="15" y1="15" x2="485" y2="15" class="grid-line" />
      <line x1="15" y1="60" x2="485" y2="60" class="grid-line-center" />
      <line x1="15" y1="105" x2="485" y2="105" class="grid-line" />

      <!-- Response Area Fill & Line -->
      <path d={areaD} fill="url(#eqAreaGrad)" />
      <path d={curveD} fill="none" class="curve-line" class:curve-bypass={!profile.enabled} />

      <!-- Band Data Points -->
      {#each profile.gains as gain, i}
        {@const px = 25 + i * 50}
        {@const py = 60 - (Math.max(-12, Math.min(12, gain)) / 12) * 45}
        <circle
          cx={px}
          cy={py}
          r="3.5"
          class="curve-point"
          class:point-active={gain !== 0}
          class:point-bypass={!profile.enabled}
        />
      {/each}
    </svg>
    <div class="curve-labels">
      <span>+12 dB</span>
      <span>0 dB</span>
      <span>-12 dB</span>
    </div>
  </div>

  <!-- Presets Bar -->
  <div class="eq-presets-row">
    <div class="presets-scroll">
      {#each presets as p}
        <button
          type="button"
          class="preset-pill"
          class:active={activeId === p.id}
          onclick={() => applyPreset(p)}
        >
          {t(p.label)}
        </button>
      {/each}
      <button
        type="button"
        class="preset-pill reset-pill"
        title={t('复位所有频段增益')}
        onclick={resetBands}
      >
        {t('平直复位')}
      </button>
    </div>

  <!-- AutoEQ Headphone Calibration -->
  <div class="autoeq-box">
    <div class="autoeq-head">
      <strong>{t('AutoEQ 耳机频响校准')}</strong>
      <div class="autoeq-quick">
        {#each builtInAutoEq as hp (hp.name)}
          <button
            type="button"
            class="preset-pill"
            class:active={autoEqActive === hp.name}
            onclick={() => applyAutoEqValues(hp.name, hp.preamp, hp.gains)}
          >
            {hp.name}
          </button>
        {/each}
      </div>
    </div>
    <form class="autoeq-form" onsubmit={e => { e.preventDefault(); void searchAutoEq(); }}>
      <input
        type="text"
        placeholder={t('在线搜索 AutoEQ 耳机型号（如 HD 650 / IE 600 / AirPods）...')}
        bind:value={autoEqQuery}
      />
      <button type="submit" class="preset-pill" disabled={autoEqBusy || !autoEqQuery.trim()}>
        {t(autoEqBusy ? '检索中…' : '搜索 AutoEQ')}
      </button>
    </form>
    {#if autoEqResults.length}
      <ul class="autoeq-results">
        {#each autoEqResults as item (`${item.name}-${item.path}`)}
          <li>
            <button type="button" onclick={() => void applyRemoteAutoEq(item)}>
              <strong>{item.name}</strong>
              <small>{item.source}</small>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>

    <!-- Custom Slot Selector -->
    <div class="slot-group">
      <span class="slot-title">{t('用户槽位:')}</span>
      {#each [1, 2, 3] as s}
        <button
          type="button"
          class="slot-num-btn"
          class:active={slot === s}
          onclick={() => { slot = s; loadSlot(); }}
        >
          {s}
        </button>
      {/each}
      <button type="button" class="slot-action-btn" onclick={saveSlot} title={t('保存当前设置到该槽位')}>
        {t('保存')}
      </button>
    </div>
  </div>

  <!-- 10 Vertical Faders Grid -->
  <div class="eq-faders-deck">
    {#each bands as band, index}
      {@const gain = profile.gains[index]}
      <div class="fader-col" class:fader-boost={gain > 0} class:fader-cut={gain < 0}>
        <!-- Top Gain Value Badge (Click to reset to 0) -->
        <button
          type="button"
          class="fader-val"
          class:val-active={gain !== 0}
          title={t('双击恢复 0 dB')}
          ondblclick={() => updateBand(index, 0)}
          onclick={() => updateBand(index, 0)}
        >
          {gain > 0 ? '+' : ''}{gain}
        </button>

        <!-- Vertical Slider Track Container -->
        <div class="fader-track-wrap">
          <div class="fader-center-mark" title={t('0 dB 中心线')}></div>
          <input
            type="range"
            min="-12"
            max="12"
            step="0.5"
            value={gain}
            class="v-slider"
            aria-label={`${band.freq} 增益`}
            oninput={e => updateBand(index, e.currentTarget.valueAsNumber)}
            ondblclick={() => updateBand(index, 0)}
          />
        </div>

        <!-- Frequency & Description Label -->
        <div class="fader-label-wrap" title={`${band.freq} (${band.desc})`}>
          <span class="fader-freq">{band.label}</span>
          <span class="fader-unit">{band.label.includes('k') ? '' : 'Hz'}</span>
        </div>
      </div>
    {/each}
  </div>

  {#if message}
    <div class="eq-toast" role="status">
      <span>{t(message)}</span>
    </div>
  {/if}
</div>

<style>
  .eq-card {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
    background: var(--card, #24232b);
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    border-radius: var(--card-corner, 14px);
    transition: border-color 0.2s ease, box-shadow 0.2s ease;
  }
  .eq-card.eq-active {
    border-color: color-mix(in srgb, var(--accent, #a3efd8) 36%, var(--border, #333));
    box-shadow: 0 4px 20px rgba(0, 0, 0, 0.16);
  }
  .eq-card.eq-bypass {
    opacity: 0.88;
  }

  /* Header */
  .eq-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .eq-title-group {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .eq-icon-badge {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--surface, #1e1d24);
    color: var(--muted, #999);
    border: 1px solid var(--border, rgba(255, 255, 255, 0.06));
    transition: all 0.2s ease;
  }
  .eq-icon-badge.badge-active {
    background: color-mix(in srgb, var(--accent, #a3efd8) 18%, var(--surface, #1e1d24));
    color: var(--accent, #a3efd8);
    border-color: color-mix(in srgb, var(--accent, #a3efd8) 40%, transparent);
  }
  .eq-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .eq-title {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
    color: var(--ink, #fff);
  }
  .eq-subtitle {
    margin: 2px 0 0;
    font-size: 12px;
    color: var(--muted, #8e8d98);
  }
  .eq-state-chip {
    font-size: 11px;
    font-weight: 500;
    padding: 1px 7px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.06);
    color: var(--muted, #888);
  }
  .eq-state-chip.chip-on {
    background: color-mix(in srgb, var(--accent, #a3efd8) 20%, transparent);
    color: var(--accent, #a3efd8);
  }

  .eq-header-actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .eq-switch-label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted, #aaa);
    cursor: pointer;
    user-select: none;
  }
  .eq-switch-label input {
    accent-color: var(--accent, #a3efd8);
    cursor: pointer;
  }
  .eq-power-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 5px 12px;
    font-size: 12px;
    font-weight: 600;
    border-radius: 8px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
    background: var(--surface, #1a1920);
    color: var(--muted, #888);
    cursor: pointer;
    transition: all 0.2s ease;
  }
  .eq-power-btn.power-on {
    background: var(--accent, #a3efd8);
    color: var(--on-accent, #16151a);
    border-color: var(--accent, #a3efd8);
    box-shadow: 0 2px 8px color-mix(in srgb, var(--accent, #a3efd8) 35%, transparent);
  }

  /* Fallback banner */
  .eq-fallback-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    background: rgba(234, 179, 8, 0.12);
    border: 1px solid rgba(234, 179, 8, 0.28);
    border-radius: 8px;
    font-size: 12px;
    color: #facc15;
  }

  /* Master Controls */
  .eq-master-bar {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
    padding: 10px 14px;
    background: var(--surface, #1e1d24);
    border-radius: 10px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.05));
  }
  @media (max-width: 600px) {
    .eq-master-bar {
      grid-template-columns: 1fr;
    }
  }
  .eq-master-item {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .master-label-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .master-name {
    font-size: 12px;
    font-weight: 500;
    color: var(--muted, #aaa);
  }
  .val-chip {
    font-size: 11px;
    font-family: inherit;
    font-weight: 600;
    padding: 2px 6px;
    border-radius: 5px;
    border: 1px solid transparent;
    background: rgba(255, 255, 255, 0.06);
    color: var(--ink, #fff);
    cursor: pointer;
  }
  .val-chip.chip-boost {
    background: color-mix(in srgb, var(--accent, #a3efd8) 18%, transparent);
    color: var(--accent, #a3efd8);
  }
  .val-chip.chip-cut {
    background: rgba(244, 63, 94, 0.16);
    color: #fb7185;
  }
  .eq-h-slider {
    width: 100%;
    height: 4px;
    accent-color: var(--accent, #a3efd8);
    cursor: pointer;
    margin: 4px 0;
  }

  /* Response Curve */
  .eq-curve-box {
    position: relative;
    height: 84px;
    background: color-mix(in srgb, var(--surface, #1e1d24) 85%, #000);
    border: 1px solid var(--border, rgba(255, 255, 255, 0.07));
    border-radius: 10px;
    overflow: hidden;
  }
  .eq-curve-svg {
    width: 100%;
    height: 100%;
    display: block;
  }
  .grid-line {
    stroke: rgba(255, 255, 255, 0.05);
    stroke-width: 1;
    stroke-dasharray: 3 3;
  }
  .grid-line-center {
    stroke: rgba(255, 255, 255, 0.12);
    stroke-width: 1;
  }
  .curve-line {
    stroke: var(--accent, #a3efd8);
    stroke-width: 2.2;
    stroke-linecap: round;
    stroke-linejoin: round;
    filter: drop-shadow(0 0 5px color-mix(in srgb, var(--accent, #a3efd8) 45%, transparent));
    transition: d 0.15s ease;
  }
  .curve-line.curve-bypass {
    stroke: var(--muted, #666);
    filter: none;
  }
  .curve-point {
    fill: var(--accent, #a3efd8);
    stroke: #18171d;
    stroke-width: 1.5;
    transition: cy 0.15s ease;
  }
  .curve-point.point-bypass {
    fill: var(--muted, #666);
  }
  .curve-labels {
    position: absolute;
    left: 8px;
    top: 4px;
    bottom: 4px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    pointer-events: none;
    font-size: 9px;
    color: rgba(255, 255, 255, 0.25);
    font-family: monospace;
  }

  /* Presets Bar */
  .eq-presets-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    padding-bottom: 2px;
  }
  .presets-scroll {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    align-items: center;
  }
  .preset-pill {
    padding: 4px 10px;
    font-size: 12px;
    font-weight: 500;
    border-radius: 999px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    background: var(--surface, #1e1d24);
    color: var(--muted, #b0aebc);
    cursor: pointer;
    transition: all 0.15s ease;
  }
  .preset-pill:hover {
    background: var(--hover, #2c2b36);
    color: var(--ink, #fff);
  }
  .preset-pill.active {
    background: var(--accent, #a3efd8);
    color: var(--on-accent, #16151a);
    border-color: var(--accent, #a3efd8);
    font-weight: 600;
  }
  .reset-pill {
    border-style: dashed;
  }

  .slot-group {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .slot-title {
    font-size: 11px;
    color: var(--muted, #888);
  }
  .slot-num-btn {
    width: 24px;
    height: 24px;
    padding: 0;
    font-size: 11px;
    font-weight: 600;
    border-radius: 6px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    background: var(--surface, #1e1d24);
    color: var(--muted, #aaa);
    cursor: pointer;
  }
  .slot-num-btn.active {
    background: color-mix(in srgb, var(--accent, #a3efd8) 25%, var(--surface, #1e1d24));
    color: var(--accent, #a3efd8);
    border-color: var(--accent, #a3efd8);
  }
  .slot-action-btn {
    padding: 3px 8px;
    font-size: 11px;
    border-radius: 6px;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    background: var(--surface, #1e1d24);
    color: var(--ink, #fff);
    cursor: pointer;
  }
  .slot-action-btn:hover {
    background: var(--hover, #2c2b36);
  }

  /* 10 Vertical Faders Deck */
  .eq-faders-deck {
    display: grid;
    grid-template-columns: repeat(10, 1fr);
    gap: 6px;
    padding: 12px 6px;
    background: var(--surface, #1e1d24);
    border: 1px solid var(--border, rgba(255, 255, 255, 0.05));
    border-radius: 10px;
    overflow-x: auto;
  }
  .fader-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    min-width: 32px;
  }
  .fader-val {
    font-size: 11px;
    font-family: inherit;
    font-weight: 600;
    padding: 2px 4px;
    border-radius: 4px;
    border: none;
    background: transparent;
    color: var(--muted, #777);
    cursor: pointer;
    transition: all 0.15s ease;
  }
  .fader-val.val-active {
    color: var(--accent, #a3efd8);
    background: color-mix(in srgb, var(--accent, #a3efd8) 12%, transparent);
  }
  .fader-col.fader-cut .fader-val.val-active {
    color: #fb7185;
    background: rgba(244, 63, 94, 0.12);
  }

  /* Vertical Slider Track */
  .fader-track-wrap {
    position: relative;
    height: 140px;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .fader-center-mark {
    position: absolute;
    top: 50%;
    left: 4px;
    right: 4px;
    height: 1px;
    background: rgba(255, 255, 255, 0.18);
    pointer-events: none;
  }
  .v-slider {
    -webkit-appearance: slider-vertical;
    appearance: slider-vertical;
    writing-mode: vertical-lr;
    direction: rtl;
    width: 24px;
    height: 140px;
    cursor: pointer;
    accent-color: var(--accent, #a3efd8);
    background: transparent;
    margin: 0;
  }
  .fader-col.fader-cut .v-slider {
    accent-color: #fb7185;
  }

  /* Frequency Label */
  .fader-label-wrap {
    display: flex;
    flex-direction: column;
    align-items: center;
    line-height: 1;
    cursor: default;
  }
  .fader-freq {
    font-size: 11px;
    font-weight: 600;
    color: var(--ink, #fff);
  }
  .fader-unit {
    font-size: 9px;
    color: var(--muted, #777);
    margin-top: 1px;
  }

  /* Toast */
  .eq-toast {
    padding: 6px 12px;
    font-size: 12px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent, #a3efd8) 14%, var(--surface, #1e1d24));
    color: var(--accent, #a3efd8);
    border: 1px solid color-mix(in srgb, var(--accent, #a3efd8) 30%, transparent);
    text-align: center;
  }
  .autoeq-box { display: flex; flex-direction: column; gap: 8px; padding: 10px 12px; border-radius: 10px; border: 1px solid var(--border); background: color-mix(in srgb, var(--surface) 72%, transparent); }
  .autoeq-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; }
  .autoeq-head strong { font-size: 12px; color: var(--muted); }
  .autoeq-quick { display: flex; flex-wrap: wrap; gap: 6px; }
  .autoeq-form { display: flex; gap: 8px; }
  .autoeq-form input { flex: 1; min-width: 0; padding: 6px 10px; border-radius: 8px; border: 1px solid var(--border); background: var(--card); color: var(--ink); font-size: 12px; }
  .autoeq-results { list-style: none; margin: 0; padding: 0; max-height: 180px; overflow-y: auto; display: flex; flex-direction: column; gap: 4px; }
  .autoeq-results button { display: flex; align-items: center; justify-content: space-between; width: 100%; padding: 6px 10px; border-radius: 7px; border: 1px solid var(--border); background: var(--card); color: var(--ink); font-size: 12px; cursor: pointer; text-align: left; }
  .autoeq-results button:hover { background: var(--hover); }
  .autoeq-results small { color: var(--muted); font-size: 11px; }
</style>
