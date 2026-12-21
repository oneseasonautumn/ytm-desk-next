<script lang="ts">
  import { onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { apply as applyEq, load as loadEq, type Profile as EqProfile } from './Equalizer.svelte';
  import { eqPresets, flatGains } from './eq-presets';
  import { AudioWaveform, RotateCcw, SlidersHorizontal, Sparkles, X } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  export type AudioEffectsValue = {
    speed: number;
    pitch: number;
    reverb: 'off' | 'room' | 'hall';
    vocalRemoval?: boolean;
    loudnessNormalization?: boolean;
    crossfadeSeconds?: number;
  };

  let {
    effects,
    disabled = false,
    mpvActive = true,
    translate: t = (s: string) => s,
    onapply,
    onclose,
  }: {
    effects: AudioEffectsValue;
    disabled?: boolean;
    mpvActive?: boolean;
    translate?: Translate;
    onapply: (value: AudioEffectsValue) => void;
    onclose: () => void;
  } = $props();

  const bands = [
    { label: '31', freq: '31.25 Hz' },
    { label: '62', freq: '62.5 Hz' },
    { label: '125', freq: '125 Hz' },
    { label: '250', freq: '250 Hz' },
    { label: '500', freq: '500 Hz' },
    { label: '1k', freq: '1 kHz' },
    { label: '2k', freq: '2 kHz' },
    { label: '4k', freq: '4 kHz' },
    { label: '8k', freq: '8 kHz' },
    { label: '16k', freq: '16 kHz' },
  ];

  const presets: { label: string; value: AudioEffectsValue }[] = [
    { label: '预设', value: { speed: 1, pitch: 0, reverb: 'off' } },
    { label: '降速混响', value: { speed: 0.85, pitch: -2, reverb: 'hall' } },
    { label: 'Nightcore', value: { speed: 1.25, pitch: 3, reverb: 'off' } },
    { label: '练习模式', value: { speed: 0.75, pitch: 0, reverb: 'off' } },
    { label: '音乐厅效果', value: { speed: 1, pitch: 0, reverb: 'hall' } },
    { label: '房间混响', value: { speed: 1, pitch: 0, reverb: 'room' } },
  ];

  let eq = $state<EqProfile>(loadEq());
  let eqError = $state('');
  let eqTimer: ReturnType<typeof setTimeout> | undefined;
  let autoEqQuery = $state('');
  let autoEqResults = $state<{ name: string; source: string; path: string }[]>([]);
  let autoEqBusy = $state(false);
  let autoEqActive = $state('');
  let autoEqMsg = $state('');

  const builtInAutoEq: { name: string; preamp: number; gains: number[] }[] = [
    { name: 'Sony WH-1000XM5', preamp: -4.2, gains: [-2.8, -4.1, -3.5, -1.6, 0.8, 2.4, 3.6, 2.9, 1.5, -0.5] },
    { name: 'Apple AirPods Pro 2', preamp: -3.5, gains: [0.4, -0.8, -1.2, -0.5, 0.9, 1.8, 2.5, 1.2, -1.1, 0.8] },
    { name: 'Sennheiser HD 600', preamp: -5.4, gains: [4.8, 2.9, 0.6, -0.4, -0.8, -1.1, -0.4, -2.1, 1.4, 2.2] },
    { name: 'Audio-Technica ATH-M50x', preamp: -4.8, gains: [1.5, -2.4, -3.2, -0.9, 1.2, 2.6, 1.8, -1.6, -2.8, 1.4] },
  ];

  function applyAutoEqValues(name: string, preamp: number, gains: number[]) {
    autoEqActive = name;
    autoEqMsg = t(`已套用 AutoEQ：${name}`);
    commitEq({ ...eq, enabled: true, preamp, gains: [...gains] });
  }

  async function searchAutoEq() {
    const q = autoEqQuery.trim();
    if (!q || autoEqBusy) return;
    autoEqBusy = true;
    autoEqMsg = '';
    try {
      autoEqResults = await invoke<{ name: string; source: string; path: string }[]>('autoeq_search', { query: q });
      if (!autoEqResults.length) autoEqMsg = t('未在 AutoEQ 数据库找到匹配耳机型号。');
    } catch (e) {
      autoEqMsg = String(e);
    } finally {
      autoEqBusy = false;
    }
  }

  async function applyRemoteAutoEq(entry: { name: string; path: string }) {
    autoEqBusy = true;
    autoEqMsg = '';
    try {
      const res = await invoke<{ name: string; preamp: number; gains: number[] }>('autoeq_fetch', {
        name: entry.name,
        path: entry.path,
      });
      applyAutoEqValues(res.name, res.preamp, res.gains);
      autoEqResults = [];
    } catch (e) {
      autoEqMsg = String(e);
    } finally {
      autoEqBusy = false;
    }
  }

  function commitEq(next: EqProfile) {
    eq = next;
    try {
      localStorage.setItem('equalizer-profile', JSON.stringify(next));
    } catch {}
    clearTimeout(eqTimer);
    eqTimer = setTimeout(() => {
      eqTimer = undefined;
      void applyEq(next).then(
        () => {
          eqError = '';
        },
        err => {
          eqError = String(err);
        }
      );
    }, 60);
  }

  onDestroy(() => {
    if (eqTimer !== undefined) {
      clearTimeout(eqTimer);
      void applyEq($state.snapshot(eq)).catch(() => {});
    }
  });

  function updateBand(index: number, value: number) {
    const clamped = Math.max(-12, Math.min(12, Math.round(value * 2) / 2));
    const gains = eq.gains.map((g, i) => (i === index ? clamped : g));
    commitEq({ ...eq, enabled: true, gains });
  }

  function applyEqPreset(id: string) {
    const preset = eqPresets.find(p => p.id === id);
    if (!preset) return;
    commitEq({ ...eq, enabled: true, preamp: preset.preamp, gains: [...preset.gains] });
  }

  const activeEqPresetId = $derived.by(() => {
    for (const p of eqPresets) {
      if (p.preamp === eq.preamp && p.gains.every((g, i) => Math.abs(g - eq.gains[i]) < 0.1)) {
        return p.id;
      }
    }
    return 'custom';
  });

  // Compute points combining EQ bands + overall Preamp gain offset for visual curve preview
  function getPoints(gains: number[], preamp: number) {
    return gains.map((g, i) => {
      const effective = Math.max(-16, Math.min(16, g + preamp * 0.45));
      return {
        x: 26 + i * 50,
        y: 66 - (effective / 16) * 48,
      };
    });
  }

  function getCurvePath(gains: number[], preamp: number): string {
    const pts = getPoints(gains, preamp);
    let d = `M ${pts[0].x} ${pts[0].y}`;
    for (let i = 0; i < pts.length - 1; i++) {
      const p0 = pts[i === 0 ? 0 : i - 1];
      const p1 = pts[i];
      const p2 = pts[i + 1];
      const p3 = pts[i + 2 < pts.length ? i + 2 : i + 1];
      const cp1x = p1.x + (p2.x - p0.x) / 6;
      const cp1y = p1.y + (p2.y - p0.y) / 6;
      const cp2x = p2.x - (p3.x - p1.x) / 6;
      const cp2y = p2.y - (p3.y - p1.y) / 6;
      d += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${p2.x} ${p2.y}`;
    }
    return d;
  }

  const eqPoints = $derived(getPoints(eq.gains, eq.preamp));
  const eqCurveD = $derived(getCurvePath(eq.gains, eq.preamp));
  const eqAreaD = $derived(`${eqCurveD} L ${26 + 9 * 50} 66 L 26 66 Z`);

  function matchesPreset(p: AudioEffectsValue): boolean {
    return (
      Math.abs(effects.speed - p.speed) < 0.01 &&
      effects.pitch === p.pitch &&
      effects.reverb === p.reverb
    );
  }

  function updateEffects(patch: Partial<AudioEffectsValue>) {
    onapply({ ...effects, ...patch });
  }

  function resetAll() {
    onapply({
      speed: 1,
      pitch: 0,
      reverb: 'off',
      vocalRemoval: false,
      loudnessNormalization: false,
      crossfadeSeconds: 0,
    });
    commitEq({ enabled: false, preamp: 0, gains: flatGains(), balance: 0, headroom: false });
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
<div class="fx-backdrop" onclick={e => e.target === e.currentTarget && onclose()}>
  <div class="fx-modal" role="dialog" aria-modal="true" aria-labelledby="fx-title">
    <header class="fx-head">
      <div class="fx-head-left">
        <span class="fx-icon"><SlidersHorizontal size={18} /></span>
        <div>
          <h2 id="fx-title">{t('音效控制台 · 速度、音高、混响与均衡器')}</h2>
          <p>{t('实时调整音频效果与 10 频段曲线，当前仅在关闭或重设前持久生效。')}</p>
        </div>
      </div>
      <button class="fx-close" aria-label={t('关闭音效设置')} onclick={onclose}>
        <X size={18} />
      </button>
    </header>

    <div class="fx-body">
      {#if !mpvActive}
        <p class="fx-warn" role="status">
          {t('当前音频输出未启用 libmpv 引擎，请先在「设置 → 播放」中确认使用 libmpv。')}
        </p>
      {/if}
      {#if eqError}
        <p class="fx-warn" role="alert">{eqError}</p>
      {/if}

      <section class="fx-section">
        <h3>{t('风格预设')}</h3>
        <div class="fx-presets">
          {#each presets as preset (preset.label)}
            <button
              class="fx-preset"
              class:active={matchesPreset(preset.value)}
              {disabled}
              onclick={() => onapply({ ...effects, ...preset.value })}
            >
              <Sparkles size={13} />
              <span>{t(preset.label)}</span>
            </button>
          {/each}
        </div>
      </section>

      <section class="fx-section">
        <h3>{t('速度、音高与空间混响')}</h3>
        <div class="fx-card">
          <div class="fx-duo">
            <div>
              <div class="fx-row-top">
                <strong>{t('播放速度 (Tempo)')}</strong>
                <span class="fx-val">
                  {Math.abs(effects.speed - 1) < 0.01 ? t('正常') : `${effects.speed.toFixed(2)}×`}
                </span>
              </div>
              <input
                class="fx-range"
                type="range"
                min={0.5}
                max={1.75}
                step={0.05}
                aria-label={t('播放速度')}
                {disabled}
                value={effects.speed}
                ondblclick={() => updateEffects({ speed: 1 })}
                oninput={e => updateEffects({ speed: e.currentTarget.valueAsNumber })}
              />
              <div class="fx-scale">
                <span>0.50×</span>
                <span>{t('正常')}</span>
                <span>1.75×</span>
              </div>
            </div>

            <div>
              <div class="fx-row-top">
                <strong>{t('音高 (Pitch / Key)')}</strong>
                <span class="fx-val">
                  {effects.pitch === 0 ? t('正常') : `${effects.pitch > 0 ? '+' : ''}${effects.pitch} ${t('半音')}`}
                </span>
              </div>
              <input
                class="fx-range"
                type="range"
                min={-12}
                max={12}
                step={1}
                aria-label={t('音高')}
                {disabled}
                value={effects.pitch}
                ondblclick={() => updateEffects({ pitch: 0 })}
                oninput={e => updateEffects({ pitch: e.currentTarget.valueAsNumber })}
              />
              <div class="fx-scale">
                <span>-12</span>
                <span>0</span>
                <span>+12</span>
              </div>
            </div>
          </div>

          <hr class="fx-divider" />

          <div class="fx-reverb-row">
            <div>
              <strong>{t('空间混响')}</strong>
              <small>{t('营造出声音在室内或音乐厅播放的环绕空间感。')}</small>
            </div>
            <div class="fx-reverb-controls">
              {#if effects.reverb !== 'off'}
                <button
                  class="reverb-kind"
                  {disabled}
                  onclick={() => updateEffects({ reverb: effects.reverb === 'hall' ? 'room' : 'hall' })}
                >
                  {t(effects.reverb === 'hall' ? '音乐厅' : '房间')}
                </button>
              {/if}
              <button
                type="button"
                role="switch"
                aria-checked={effects.reverb !== 'off'}
                aria-label={t('混响开关')}
                class="fx-switch"
                class:on={effects.reverb !== 'off'}
                {disabled}
                onclick={() => updateEffects({ reverb: effects.reverb === 'off' ? 'hall' : 'off' })}
              >
                <i></i>
              </button>
            </div>
          </div>

          <div class="fx-reverb-row">
            <div>
              <strong>{t('卡拉 OK · 人声消除')}</strong>
              <small>{t('削弱中置人声保留立体声伴奏（libmpv 实时滤镜）。')}</small>
            </div>
            <div class="fx-reverb-controls">
              <button
                type="button"
                role="switch"
                aria-checked={Boolean(effects.vocalRemoval)}
                aria-label={t('人声消除开关')}
                class="fx-switch"
                class:on={Boolean(effects.vocalRemoval)}
                {disabled}
                onclick={() => updateEffects({ vocalRemoval: !effects.vocalRemoval })}
              >
                <i></i>
              </button>
            </div>
          </div>

          <div class="fx-reverb-row">
            <div>
              <strong>{t('响度均衡（Loudness Normalization）')}</strong>
              <small>{t('基于 EBU R128 平衡不同歌曲间的音量落差。')}</small>
            </div>
            <div class="fx-reverb-controls">
              <button
                type="button"
                role="switch"
                aria-checked={Boolean(effects.loudnessNormalization)}
                aria-label={t('响度均衡开关')}
                class="fx-switch"
                class:on={Boolean(effects.loudnessNormalization)}
                {disabled}
                onclick={() => updateEffects({ loudnessNormalization: !effects.loudnessNormalization })}
              >
                <i></i>
              </button>
            </div>
          </div>
        </div>
      </section>

      <!-- 10-Band Equalizer + Master Gain + Balance + SVG Curve Graph -->
      <section class="fx-section">
        <div class="eq-sec-head">
          <div class="eq-sec-title">
            <AudioWaveform size={15} />
            <h3>{t('10 频段均衡器 · 整体增益与左右平衡')}</h3>
            <span class="eq-state-pill" class:active={eq.enabled}>
              {t(eq.enabled ? '已开启' : '已旁通')}
            </span>
          </div>
          <div class="eq-sec-tools">
            <select
              class="eq-preset-select"
              aria-label={t('均衡器预设')}
              value={activeEqPresetId}
              onchange={e => applyEqPreset(e.currentTarget.value)}
            >
              {#if activeEqPresetId === 'custom'}
                <option value="custom">{t('自定义曲线')}</option>
              {/if}
              {#each eqPresets as p (p.id)}
                <option value={p.id}>{t(p.label)}</option>
              {/each}
            </select>
            <label class="eq-headroom-chk" title={t('开启后增益过高时自动限制峰值避免爆音')}>
              <input
                type="checkbox"
                checked={eq.headroom}
                onchange={e => commitEq({ ...eq, headroom: e.currentTarget.checked })}
              />
              <span>{t('防爆音')}</span>
            </label>
            <button
              type="button"
              role="switch"
              aria-checked={eq.enabled}
              aria-label={t('均衡器总开关')}
              class="fx-switch"
              class:on={eq.enabled}
              onclick={() => commitEq({ ...eq, enabled: !eq.enabled })}
            >
              <i></i>
            </button>
          </div>
        </div>

        <div class="fx-card" class:eq-bypassed={!eq.enabled}>
          <!-- Quick Clickable EQ Preset Chips -->
          <div class="eq-chip-strip" role="group" aria-label={t('快速均衡器预设')}>
            {#each eqPresets as p (p.id)}
              <button
                type="button"
                class="eq-chip"
                class:active={activeEqPresetId === p.id}
                onclick={() => applyEqPreset(p.id)}
              >
                {t(p.label)}
              </button>
            {/each}
          </div>

          <!-- AutoEQ Open-Source Headphone Calibration -->
          <div class="autoeq-inline">
            <div class="autoeq-inline-head">
              <strong>{t('AutoEQ 开源耳机校准')}</strong>
              <div class="autoeq-inline-chips">
                {#each builtInAutoEq as hp (hp.name)}
                  <button
                    type="button"
                    class="eq-chip"
                    class:active={autoEqActive === hp.name}
                    onclick={() => applyAutoEqValues(hp.name, hp.preamp, hp.gains)}
                  >
                    {hp.name}
                  </button>
                {/each}
              </div>
            </div>
            <form class="autoeq-inline-form" onsubmit={e => { e.preventDefault(); void searchAutoEq(); }}>
              <input
                type="search"
                placeholder={t('在线搜索 AutoEQ 耳机型号（如 HD 650 / IE 600 / AirPods）...')}
                bind:value={autoEqQuery}
              />
              <button type="submit" class="eq-chip" disabled={autoEqBusy || !autoEqQuery.trim()}>
                {t(autoEqBusy ? '检索中…' : '搜索 AutoEQ')}
              </button>
            </form>
            {#if autoEqMsg}
              <p class="autoeq-inline-msg">{t(autoEqMsg)}</p>
            {/if}
            {#if autoEqResults.length}
              <ul class="autoeq-inline-results">
                {#each autoEqResults as item (`${item.name}-${item.path}`)}
                  <li>
                    <button type="button" onclick={() => void applyRemoteAutoEq(item)}>
                      <span>{item.name}</span>
                      <small>{item.source}</small>
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>

          <!-- Overall Preamp Gain + Left/Right Stereo Balance -->
          <div class="fx-duo">
            <div>
              <div class="fx-row-top">
                <strong>{t('整体增益 (Preamp)')}</strong>
                <button
                  type="button"
                  class="fx-val clickable"
                  title={t('点击恢复 0 dB')}
                  onclick={() => commitEq({ ...eq, preamp: 0 })}
                >
                  {eq.preamp > 0 ? '+' : ''}{eq.preamp} dB
                </button>
              </div>
              <input
                class="fx-range"
                type="range"
                min={-24}
                max={24}
                step={1}
                aria-label={t('整体增益')}
                value={eq.preamp}
                ondblclick={() => commitEq({ ...eq, preamp: 0 })}
                oninput={e => commitEq({ ...eq, enabled: true, preamp: e.currentTarget.valueAsNumber })}
              />
              <div class="fx-scale">
                <span>-24 dB</span>
                <span>0 dB</span>
                <span>+24 dB</span>
              </div>
            </div>

            <div>
              <div class="fx-row-top">
                <strong>{t('左右平衡 (Balance)')}</strong>
                <button
                  type="button"
                  class="fx-val clickable"
                  title={t('点击恢复居中')}
                  onclick={() => commitEq({ ...eq, balance: 0 })}
                >
                  {eq.balance === 0
                    ? t('居中')
                    : `${t(eq.balance < 0 ? '左声道' : '右声道')} ${Math.round(Math.abs(eq.balance) * 100)}%`}
                </button>
              </div>
              <input
                class="fx-range"
                type="range"
                min={-1}
                max={1}
                step={0.02}
                aria-label={t('左右声道平衡')}
                value={eq.balance}
                ondblclick={() => commitEq({ ...eq, balance: 0 })}
                oninput={e => commitEq({ ...eq, enabled: true, balance: e.currentTarget.valueAsNumber })}
              />
              <div class="fx-scale">
                <span>{t('L 左')}</span>
                <span>{t('居中')}</span>
                <span>{t('右 R')}</span>
              </div>
            </div>
          </div>

          <!-- Real-Time SVG Response Curve Graph -->
          <div class="eq-graph-wrap" aria-label={t('均衡器响应曲线图')}>
            <svg viewBox="0 0 502 132" preserveAspectRatio="none" class="eq-graph-svg">
              <defs>
                <linearGradient id="fxEqGrad" x1="0" x2="0" y1="0" y2="1">
                  <stop offset="0%" stop-color="var(--accent)" stop-opacity="0.38" />
                  <stop offset="100%" stop-color="var(--accent)" stop-opacity="0.02" />
                </linearGradient>
              </defs>
              <!-- Reference horizontal dB lines (+12, +6, 0, -6, -12) -->
              <line x1="16" y1="18" x2="486" y2="18" class="grid-line" />
              <line x1="16" y1="42" x2="486" y2="42" class="grid-line faint" />
              <line x1="16" y1="66" x2="486" y2="66" class="grid-zero" />
              <line x1="16" y1="90" x2="486" y2="90" class="grid-line faint" />
              <line x1="16" y1="114" x2="486" y2="114" class="grid-line" />

              <!-- Filled Curve Area & Smooth Spline -->
              <path d={eqAreaD} fill="url(#fxEqGrad)" />
              <path d={eqCurveD} fill="none" stroke="var(--accent)" stroke-width="2.4" stroke-linecap="round" />

              <!-- Band Nodes -->
              {#each eqPoints as pt, idx}
                <circle
                  cx={pt.x}
                  cy={pt.y}
                  r={eq.gains[idx] !== 0 ? 4 : 3}
                  class="graph-node"
                  class:boosted={eq.gains[idx] !== 0}
                />
              {/each}
            </svg>
            <div class="graph-labels">
              <span>+12dB</span>
              <span>0dB</span>
              <span>-12dB</span>
            </div>
          </div>

          <!-- 10 Frequency Sliders -->
          <div class="eq-bands-row">
            {#each bands as band, idx (band.label)}
              <div class="eq-band-col" title={`${band.freq}: ${eq.gains[idx] > 0 ? '+' : ''}${eq.gains[idx]} dB`}>
                <span class="band-val" class:nonzero={eq.gains[idx] !== 0}>
                  {eq.gains[idx] > 0 ? `+${eq.gains[idx]}` : eq.gains[idx]}
                </span>
                <div class="vslider-box">
                  <input
                    class="vslider"
                    type="range"
                    min={-12}
                    max={12}
                    step={0.5}
                    aria-label={`${band.freq} 增益`}
                    value={eq.gains[idx]}
                    ondblclick={() => updateBand(idx, 0)}
                    oninput={e => updateBand(idx, e.currentTarget.valueAsNumber)}
                  />
                </div>
                <small class="band-freq">{band.label}</small>
              </div>
            {/each}
          </div>
        </div>
      </section>
    </div>

    <footer class="fx-footer">
      <button class="fx-reset" {disabled} onclick={resetAll}>
        <RotateCcw size={14} />
        <span>{t('重设全部音效与均衡器')}</span>
      </button>
      <button class="fx-done" onclick={onclose}>{t('完成')}</button>
    </footer>
  </div>
</div>

<style>
  .fx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: grid;
    place-items: center;
    padding: 16px;
    background: rgba(8, 8, 14, 0.72);
    backdrop-filter: blur(8px);
  }
  .fx-modal {
    width: min(700px, 100%);
    max-height: 90dvh;
    display: flex;
    flex-direction: column;
    border-radius: 18px;
    background: var(--surface, #1d1c24);
    border: 1px solid var(--border);
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.58);
    padding: 18px 22px 16px;
    color: var(--ink);
  }
  .fx-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 12px;
    flex-shrink: 0;
  }
  .fx-head-left {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .fx-icon {
    width: 38px;
    height: 38px;
    border-radius: 10px;
    flex-shrink: 0;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 18%, var(--card));
    color: var(--accent);
  }
  .fx-head h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .fx-head p {
    margin: 3px 0 0;
    font-size: 12px;
    color: var(--muted);
  }
  .fx-close {
    width: 30px;
    height: 30px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
  .fx-close:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .fx-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-right: 4px;
    scrollbar-width: thin;
  }
  .fx-warn {
    margin: 0 0 10px;
    padding: 8px 12px;
    border-radius: 9px;
    font-size: 12px;
    background: color-mix(in srgb, var(--accent) 14%, var(--card));
    color: var(--ink);
  }
  .fx-section {
    margin-bottom: 14px;
  }
  .fx-section h3 {
    margin: 0 0 8px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--muted);
  }
  .fx-presets {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(100px, 1fr));
    gap: 7px;
  }
  .fx-preset {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 7px 10px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 12px;
  }
  .fx-preset:hover:enabled {
    color: var(--ink);
    background: var(--hover);
  }
  .fx-preset.active {
    color: var(--ink);
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 16%, var(--card));
  }
  .fx-card {
    padding: 13px 15px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--border);
    transition: opacity 0.16s ease;
  }
  .fx-card.eq-bypassed {
    opacity: 0.78;
  }
  .eq-chip-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 12px;
  }
  .eq-chip {
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--muted);
    font-size: 11.5px;
  }
  .eq-chip:hover {
    color: var(--ink);
    background: var(--hover);
  }
  .eq-chip.active {
    background: var(--accent);
    color: var(--on-accent, #16151a);
    border-color: var(--accent);
    font-weight: 600;
  }
  .fx-duo {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }
  @media (max-width: 560px) {
    .fx-duo {
      grid-template-columns: 1fr;
    }
  }
  .fx-row-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
  }
  .fx-row-top strong {
    font-size: 13px;
  }
  .fx-val {
    font-size: 11px;
    padding: 2px 9px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--ink);
  }
  .fx-val.clickable:hover {
    border-color: var(--accent);
  }
  .fx-range {
    width: 100%;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .fx-scale {
    display: flex;
    justify-content: space-between;
    margin-top: 2px;
    font-size: 10.5px;
    color: var(--muted);
  }
  .fx-divider {
    border: 0;
    border-top: 1px solid var(--border);
    margin: 11px 0;
  }
  .fx-reverb-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .fx-reverb-row strong {
    display: block;
    font-size: 13px;
  }
  .fx-reverb-row small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .fx-reverb-controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .reverb-kind {
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 11.5px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--ink);
  }
  .fx-switch {
    position: relative;
    width: 38px;
    height: 21px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    flex-shrink: 0;
    transition: background-color 0.16s ease;
  }
  .fx-switch.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .fx-switch i {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 15px;
    height: 15px;
    border-radius: 999px;
    background: #fff;
    transition: transform 0.16s ease;
  }
  .fx-switch.on i {
    transform: translateX(17px);
  }

  /* Equalizer Header & Graph & Sliders */
  .eq-sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 8px;
  }
  .eq-sec-title {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--muted);
  }
  .eq-sec-title h3 {
    margin: 0;
  }
  .eq-state-pill {
    font-size: 10.5px;
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--muted);
  }
  .eq-state-pill.active {
    background: color-mix(in srgb, var(--accent) 20%, var(--card));
    border-color: var(--accent);
    color: var(--accent);
  }
  .eq-sec-tools {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .eq-preset-select {
    font: inherit;
    font-size: 12px;
    padding: 4px 10px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
  }
  .eq-headroom-chk {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--muted);
    cursor: pointer;
  }
  .eq-headroom-chk input {
    accent-color: var(--accent);
  }
  .eq-graph-wrap {
    position: relative;
    margin: 12px 0 10px;
    height: 112px;
    border-radius: 11px;
    background: color-mix(in srgb, var(--surface) 75%, transparent);
    border: 1px solid var(--border);
    overflow: hidden;
  }
  .eq-graph-svg {
    width: 100%;
    height: 100%;
    display: block;
  }
  .grid-line {
    stroke: var(--border);
    stroke-width: 1;
    stroke-dasharray: 3 4;
  }
  .grid-line.faint {
    opacity: 0.45;
  }
  .grid-zero {
    stroke: color-mix(in srgb, var(--muted) 45%, transparent);
    stroke-width: 1;
  }
  .graph-node {
    fill: var(--surface);
    stroke: var(--accent);
    stroke-width: 2;
  }
  .graph-node.boosted {
    fill: var(--accent);
  }
  .graph-labels {
    position: absolute;
    left: 6px;
    top: 6px;
    bottom: 6px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    font-size: 9.5px;
    color: var(--muted);
    pointer-events: none;
  }
  .eq-bands-row {
    display: grid;
    grid-template-columns: repeat(10, minmax(0, 1fr));
    gap: 4px;
    margin-top: 6px;
  }
  .eq-band-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
  }
  .band-val {
    font-size: 10px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .band-val.nonzero {
    color: var(--accent);
    font-weight: 600;
  }
  .vslider-box {
    height: 92px;
    display: grid;
    place-items: center;
  }
  .vslider {
    width: 86px;
    transform: rotate(-90deg);
    accent-color: var(--accent);
    cursor: pointer;
    margin: 0;
  }
  .band-freq {
    font-size: 10.5px;
    color: var(--muted);
  }

  .fx-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-top: 10px;
    flex-shrink: 0;
  }
  .fx-reset {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--muted);
    padding: 6px 10px;
    border-radius: 8px;
  }
  .fx-reset:hover:enabled {
    color: var(--ink);
    background: var(--hover);
  }
  .fx-done {
    padding: 7px 22px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    font-size: 13px;
    font-weight: 600;
  }
  .fx-done:hover {
    filter: brightness(1.07);
  }

  .autoeq-inline {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 9px 11px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--surface) 58%, transparent);
  }
  .autoeq-inline-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px 10px;
  }
  .autoeq-inline-head strong {
    font-size: 11.5px;
    color: var(--muted);
  }
  .autoeq-inline-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .autoeq-inline-form {
    display: flex;
    gap: 8px;
  }
  .autoeq-inline-form input {
    flex: 1;
    min-width: 0;
    padding: 5px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font-size: 12px;
  }
  .autoeq-inline-msg {
    margin: 0;
    font-size: 11.5px;
    color: var(--muted);
  }
  .autoeq-inline-results {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 150px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .autoeq-inline-results button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    padding: 6px 10px;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font-size: 12px;
    text-align: left;
  }
  .autoeq-inline-results button:hover {
    background: var(--hover);
  }
  .autoeq-inline-results small {
    color: var(--muted);
    font-size: 11px;
  }
</style>
