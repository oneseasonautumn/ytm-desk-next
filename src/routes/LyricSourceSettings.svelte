<script lang="ts">
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';
  import { flip } from 'svelte/animate';
  import { ArrowDown, ArrowUp, Database, RotateCcw, ShieldCheck } from '@lucide/svelte';
  import { defaultLyricSettings, lyricSources, type LyricSettings } from './lyrics-store';
  import type { Translate } from '../i18n';
  import CachedLyricsModal from './CachedLyricsModal.svelte';

  type NowWidgetSettings = {
    width: number;
    opacity: number;
    fontScale: number;
    bgOpacity: number;
    color: string;
    cover: boolean;
    showProgress: boolean;
    x: number | null;
    y: number | null;
  };

  type NowWidgetStatus = {
    enabled: boolean;
    editing: boolean;
    settings: NowWidgetSettings;
  };

  type OverlayStatus = {config: OverlayCfg; editing: boolean; gpuiAvailable: boolean; gpuiFallback: boolean};
  type OverlayCfg = {
    gpui: boolean;
    enabled: boolean;
    fontSize: number;
    opacity: number;
    bgOpacity: number;
    color: string;
    width: number;
    layout: 'horizontal' | 'vertical';
    align: 'left' | 'center' | 'right';
    showTranslation: boolean;
    showRomanization: boolean;
  };

  type AiStatus = {
    provider: 'auto' | 'ai';
    baseUrl: string;
    model: string;
    fallback: boolean;
    language: string;
    autoTranslate: boolean;
    neteaseEnabled: boolean;
    translationOrder?: string[];
    romanizationMode?: 'auto' | 'ja' | 'ko' | 'zh';
    hasKey: boolean;
  };

  let {
    settings,
    onchange,
    translate: t = (s: string) => s,
  }: {
    settings: LyricSettings;
    onchange: (next: LyricSettings) => void;
    translate?: Translate;
  } = $props();

  let gpuiAvailable = $state(false);
  let gpuiFallback = $state(false);
  let overlayCfg = $state<OverlayCfg>({
    gpui: false,
    enabled: false,
    fontSize: 32,
    opacity: 100,
    bgOpacity: 0,
    color: '#ffffff',
    width: 900,
    layout: 'horizontal',
    align: 'center',
    showTranslation: true,
    showRomanization: true,
  });
  let overlayEditing = $state(false);
  let overlayMsg = $state('');

  let nowWidget = $state<NowWidgetStatus>({
    enabled: false,
    editing: false,
    settings: {
      width: 340,
      opacity: 100,
      fontScale: 100,
      bgOpacity: 92,
      color: '#ffffff',
      cover: true,
      showProgress: true,
      x: null,
      y: null,
    },
  });
  let nowWidgetMsg = $state('');

  let aiCfg = $state<AiStatus>({
    provider: 'auto',
    baseUrl: 'https://api.openai.com/v1',
    model: '',
    fallback: true,
    language: 'zh-CN',
    autoTranslate: false,
    neteaseEnabled: true,
    translationOrder: ['netease', 'ai', 'google'],
    romanizationMode: 'auto',
    hasKey: false,
  });

  const translationNames: Record<string, string> = {
    netease: '网易云音乐译文',
    ai: 'AI 大模型翻译',
    google: 'Google 翻译（兜底）',
  };

  function moveTranslationPriority(idx: number, delta: -1 | 1) {
    const list = [...(aiCfg.translationOrder ?? ['netease', 'ai', 'google'])];
    const target = idx + delta;
    if (target < 0 || target >= list.length) return;
    [list[idx], list[target]] = [list[target], list[idx]];
    aiCfg = { ...aiCfg, translationOrder: list };
    void saveAi(false);
  }
  let aiKeyDraft = $state('');
  let aiMsg = $state('');
  let aiBusy = $state(false);
  let betterAuth = $state<{ authorized: boolean; expiresAtMs: number }>({ authorized: false, expiresAtMs: 0 });
  let betterBusy = $state(false);
  let cacheManagerOpen = $state(false);
  const orderedIds = $derived(settings.order.filter(id => Boolean(lyricSources[id])));

  onMount(() => {
    if (!isTauri()) return;
    void invoke<OverlayStatus>('overlay_config')
      .then(s => {
        if (s?.config) overlayCfg = s.config;
        gpuiAvailable = !!s?.gpuiAvailable;
        gpuiFallback = !!s?.gpuiFallback;
        overlayEditing = !!s?.editing;
      })
      .catch(() => {});
    void invoke<AiStatus>('ai_config')
      .then(s => {
        if (s) aiCfg = s;
      })
      .catch(() => {});
    void invoke<{ authorized: boolean; expiresAtMs: number }>('better_lyrics_status')
      .then(s => {
        if (s) betterAuth = s;
      })
      .catch(() => {});
    void invoke<NowWidgetStatus>('now_widget_status')
      .then(s => {
        if (s) nowWidget = s;
      })
      .catch(() => {});
    let unlistenOverlay: (() => void) | undefined;
    let unlistenWidget: (() => void) | undefined;
    void listen<OverlayStatus>('overlay-state-changed', e => {
      gpuiFallback = !!e.payload.gpuiFallback;
      gpuiAvailable = !!e.payload.gpuiAvailable;
      if (e.payload?.config) overlayCfg = e.payload.config;
      if (typeof e.payload?.editing === 'boolean') overlayEditing = e.payload.editing;
    }).then(fn => {
      unlistenOverlay = fn;
    });
    void listen<NowWidgetStatus>('now-widget-state-changed', e => {
      if (e.payload) nowWidget = e.payload;
    }).then(fn => {
      unlistenWidget = fn;
    });
    return () => {
      unlistenOverlay?.();
      unlistenWidget?.();
    };
  });

  async function saveOverlay(patch: Partial<OverlayCfg>) {
    overlayCfg = { ...overlayCfg, ...patch };
    overlayMsg = '';
    try {
      const res = await invoke<{ config: OverlayCfg; editing: boolean }>('overlay_config', {
        patch: overlayCfg,
      });
      overlayCfg = res.config;
      overlayEditing = res.editing;
    } catch (e) {
      overlayMsg = String(e);
    }
  }

  async function toggleOverlayEdit() {
    overlayMsg = '';
    try {
      const res = await invoke<{ config: OverlayCfg; editing: boolean }>(
        overlayEditing ? 'overlay_lock' : 'overlay_edit'
      );
      overlayCfg = res.config;
      overlayEditing = res.editing;
      overlayMsg = res.editing ? '桌面歌词已解锁，可直接在桌面上拖动调整位置。' : '已锁定位置并开启鼠标穿透。';
    } catch (e) {
      overlayMsg = String(e);
    }
  }

  async function resetOverlayPos() {
    overlayMsg = '';
    try {
      const res = await invoke<{ config: OverlayCfg; editing: boolean }>('overlay_reset');
      overlayCfg = res.config;
      overlayEditing = res.editing;
      overlayMsg = '已将悬浮歌词居中恢复到主屏幕工作区并解锁拖动。';
    } catch (e) {
      overlayMsg = String(e);
    }
  }

  async function toggleNowWidget() {
    nowWidgetMsg = '';
    try {
      nowWidget = await invoke<NowWidgetStatus>('now_widget_toggle');
    } catch (e) {
      nowWidgetMsg = String(e);
    }
  }

  async function toggleNowWidgetEdit() {
    nowWidgetMsg = '';
    try {
      nowWidget = await invoke<NowWidgetStatus>(nowWidget.editing ? 'now_widget_lock' : 'now_widget_edit');
      nowWidgetMsg = nowWidget.editing ? '已解锁拖动，可在桌面上移动或点击锁定穿透。' : '已锁定位置并开启鼠标穿透。';
    } catch (e) {
      nowWidgetMsg = String(e);
    }
  }

  async function saveNowWidget(patch: Partial<NowWidgetSettings>) {
    const next = { ...nowWidget.settings, ...patch };
    nowWidget = { ...nowWidget, settings: next };
    nowWidgetMsg = '';
    try {
      nowWidget = await invoke<NowWidgetStatus>('now_widget_config', {
        width: next.width,
        opacity: next.opacity,
        fontScale: next.fontScale,
        bgOpacity: next.bgOpacity,
        color: next.color,
        cover: next.cover,
        showProgress: next.showProgress,
      });
    } catch (e) {
      nowWidgetMsg = String(e);
    }
  }

  async function saveAi(testAfter = false, clearKey = false) {
    aiBusy = true;
    aiMsg = '';
    try {
      const saved = await invoke<AiStatus>('ai_save', {
        input: {
          provider: aiCfg.provider,
          baseUrl: aiCfg.baseUrl,
          model: aiCfg.model,
          fallback: aiCfg.fallback,
          language: aiCfg.language,
          autoTranslate: aiCfg.autoTranslate,
          neteaseEnabled: aiCfg.neteaseEnabled,
          translationOrder: aiCfg.translationOrder ?? ['netease', 'ai', 'google'],
          romanizationMode: aiCfg.romanizationMode ?? 'auto',
          apiKey: aiKeyDraft.trim() || null,
          clearKey,
        },
      });
      aiCfg = saved;
      aiKeyDraft = '';
      if (testAfter) {
        const res = await invoke<{ ok: boolean; model: string; elapsedMs: number }>('ai_test');
        aiMsg = `AI 测试成功（模型 ${res.model} · ${res.elapsedMs} ms）`;
      } else {
        aiMsg = clearKey ? '已清除保存的 API Key 并更新翻译设置' : '已保存翻译与 AI 设置';
      }
    } catch (e) {
      aiMsg = String(e);
    } finally {
      aiBusy = false;
    }
  }

  async function verifyBetterLyrics() {
    betterBusy = true;
    aiMsg = '已在系统默认浏览器打开 Better Lyrics 官方验证页，请在页面内完成验证后返回…';
    try {
      const res = await invoke<{ authorized: boolean; expiresAtMs: number }>('better_lyrics_auth');
      betterAuth = res;
      aiMsg = 'Better Lyrics 验证成功！已安全保存授权令牌并自动刷新高阶逐字歌词。';
      window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'));
    } catch (e) {
      aiMsg = String(e);
    } finally {
      betterBusy = false;
    }
  }

  function move(id: string, step: number) {
    const visible = [...orderedIds];
    const index = visible.indexOf(id);
    const target = index + step;
    if (index < 0 || target < 0 || target >= visible.length) return;
    [visible[index], visible[target]] = [visible[target], visible[index]];
    const rest = settings.order.filter(item => !visible.includes(item));
    onchange({ ...settings, order: [...visible, ...rest] });
  }

  function toggle(id: string, enabled: boolean) {
    const disabled = settings.disabled.filter(item => item !== id);
    if (!enabled) disabled.push(id);
    onchange({ ...settings, disabled });
  }

  function resetDefault() {
    onchange({
      ...settings,
      order: [...defaultLyricSettings.order],
      disabled: [...defaultLyricSettings.disabled],
      preferTimed: defaultLyricSettings.preferTimed,
      preferWord: defaultLyricSettings.preferWord,
      enhancedLyrics: defaultLyricSettings.enhancedLyrics,
    });
  }
</script>

<div class="lyric-priority-section">
  <div class="section-header">
    <div class="header-titles">
      <h3 class="settings-group-title">{t('歌词来源优先级')}</h3>
      <p class="settings-message">{t('从上至下依序查询，缓存歌词默认最高优先级；已关闭的来源将不会进行查询。')}</p>
    </div>
    <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap">
      <button class="reset-btn" type="button" onclick={() => (cacheManagerOpen = true)} title={t('管理缓存歌词')}>
        <Database size={14} />
        <span>{t('管理缓存歌词')}</span>
      </button>
      <button class="reset-btn" type="button" onclick={resetDefault} title={t('恢复预设排序')}>
        <RotateCcw size={14} />
        <span>{t('恢复预设排序')}</span>
      </button>
    </div>
  </div>

  <div class="sources-list" role="list">
    {#each orderedIds as id, index (id)}
      {@const def = lyricSources[id]}
      {@const isEnabled = !settings.disabled.includes(id)}
      <div class="source-row" class:is-disabled={!isEnabled} role="listitem" animate:flip={{ duration: 160 }}>
        <label class="source-label">
          <input
            type="checkbox"
            checked={isEnabled}
            onchange={e => toggle(id, e.currentTarget.checked)}
          />
          <span class="source-name">{t(def.name)}</span>
        </label>
        <div class="source-controls">
          <span class={`kind-tag kind-${def.kind}`}>{t(def.kindLabel)}</span>
          <div class="move-btns">
            <button
              class="icon move-btn"
              type="button"
              aria-label={`${t('上移')} ${t(def.name)}`}
              title={t('上移')}
              disabled={index === 0}
              onclick={() => move(id, -1)}
            >
              <ArrowUp size={15} />
            </button>
            <button
              class="icon move-btn"
              type="button"
              aria-label={`${t('下移')} ${t(def.name)}`}
              title={t('下移')}
              disabled={index === orderedIds.length - 1}
              onclick={() => move(id, 1)}
            >
              <ArrowDown size={15} />
            </button>
          </div>
        </div>
      </div>
    {/each}
  </div>
</div>

{#if cacheManagerOpen}
  <CachedLyricsModal
    onclose={() => (cacheManagerOpen = false)}
    onchanged={() => window.dispatchEvent(new CustomEvent('ytm-lyrics-refresh'))}
  />
{/if}

<label class="setting-row">
  <span>
    <strong>{t('強化歌詞')} <span class="exp-badge">{t('實驗性功能')}</span></strong>
    <small>{t('歌詞會隨著演唱逐字呈現動態與發光效果。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.enhancedLyrics}
    onchange={e => onchange({ ...settings, enhancedLyrics: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span>
    <strong>{t('優先使用逐字歌詞')}</strong>
    <small>{t('無論歌詞來源為何，逐字歌詞的優先順序都高於較高順位來源提供的逐行歌詞。歌曲首次播放時，歌詞可能需要多花幾秒才會顯示。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.preferWord}
    onchange={e => onchange({ ...settings, preferWord: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span>
    <strong>{t('優先顯示同步歌词')}</strong>
    <small>{t('逐字／音節優先，其次逐行同步，再顯示文本。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.preferTimed}
    onchange={e => onchange({ ...settings, preferTimed: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span>
    <strong>{t('顯示譯文')}</strong>
    <small>{t('歌詞來源提供翻譯時顯示。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.translation}
    onchange={e => onchange({ ...settings, translation: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span>
    <strong>{t('顯示羅馬音')}</strong>
    <small>{t('歌詞來源提供羅馬音或自动转写时顯示。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.romanization}
    onchange={e => onchange({ ...settings, romanization: e.currentTarget.checked })}
  />
</label>

<!-- 桌面悬浮歌词 · 游戏覆盖 -->
<h3 class="settings-group-title extra-group-title">{t('桌面悬浮歌词 · 游戏覆盖')}</h3>
<label class="setting-row">
  <span>
    <strong>{t('显示全透明桌面歌词')}</strong>
    <small>{t('置顶悬浮显示，锁定后鼠标自动穿透到游戏或桌面（快捷键 Ctrl+Alt+L）')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={overlayCfg.enabled}
    onchange={e => void saveOverlay({ enabled: e.currentTarget.checked })}
  />
</label>

{#if gpuiAvailable}
  <label class="setting-row">
    <span>
      <strong>{t('GPUI 悬浮歌词（预览）')}</strong>
      <small>{t(gpuiFallback && overlayCfg.gpui ? 'GPUI 未能启动，已切回 WebView2。关闭再开启可重试。' : '锁定后使用 GPUI 显示歌词，调整时使用原有面板。')}</small>
    </span>
    <input type="checkbox" role="switch" checked={overlayCfg.gpui}
      onchange={e => void saveOverlay({ gpui: e.currentTarget.checked })} />
  </label>
{/if}

<div class="setting-row">
  <span>
    <strong>{t(overlayEditing ? '正在调整位置（已暂停穿透）' : '预览并调整歌词位置')}</strong>
    <small>{t('快捷键 Ctrl+Alt+Shift+L 可随时解锁或锁定位置')}</small>
  </span>
  <div style="display:flex;gap:8px;flex-wrap:wrap;justify-content:flex-end">
    <button class="pill-btn" type="button" onclick={() => void resetOverlayPos()}>
      <RotateCcw size={14} /> {t('找回悬浮歌词窗口')}
    </button>
    <button class="pill-btn primary" type="button" onclick={() => void toggleOverlayEdit()}>
      {t(overlayEditing ? '完成并锁定穿透' : '解锁拖动位置')}
    </button>
  </div>
</div>
{#if overlayMsg}<p class="settings-message" role="status">{t(overlayMsg)}</p>{/if}

<div class="extra-card">
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('字号')}</strong>
      <small>{overlayCfg.fontSize} px</small>
    </div>
    <input
      type="range"
      min={18}
      max={64}
      step={2}
      value={overlayCfg.fontSize}
      oninput={e => void saveOverlay({ fontSize: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('文字不透明度')}</strong>
      <small>{overlayCfg.opacity}%</small>
    </div>
    <input
      type="range"
      min={25}
      max={100}
      step={5}
      value={overlayCfg.opacity}
      oninput={e => void saveOverlay({ opacity: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('背景底色透明度')}</strong>
      <small>{overlayCfg.bgOpacity ?? 0}%</small>
    </div>
    <input
      type="range"
      min={0}
      max={90}
      step={5}
      value={overlayCfg.bgOpacity ?? 0}
      oninput={e => void saveOverlay({ bgOpacity: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('歌词跨度')}</strong>
      <small>{overlayCfg.width} px</small>
    </div>
    <input
      type="range"
      min={240}
      max={1400}
      step={20}
      value={overlayCfg.width}
      oninput={e => void saveOverlay({ width: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('歌词颜色')}</strong>
      <small>{overlayCfg.color}</small>
    </div>
    <div class="color-pair">
      <input
        type="color"
        value={overlayCfg.color}
        aria-label={t('悬浮歌词颜色')}
        onchange={e => void saveOverlay({ color: e.currentTarget.value })}
      />
      <input
        type="text"
        maxlength="7"
        value={overlayCfg.color}
        onchange={e => void saveOverlay({ color: e.currentTarget.value })}
      />
    </div>
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('歌词排列方向')}</strong>
    </div>
    <select
      value={overlayCfg.layout}
      onchange={e => void saveOverlay({ layout: e.currentTarget.value === 'vertical' ? 'vertical' : 'horizontal' })}
    >
      <option value="horizontal">{t('横排（从左向右）')}</option>
      <option value="vertical">{t('竖排（从上向下）')}</option>
    </select>
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('歌词对齐方式')}</strong>
    </div>
    <select
      value={overlayCfg.align ?? 'center'}
      onchange={e => {
        const val = e.currentTarget.value;
        void saveOverlay({ align: val === 'left' || val === 'right' ? val : 'center' });
      }}
    >
      <option value="left">{t('靠左')}</option>
      <option value="center">{t('居中')}</option>
      <option value="right">{t('靠右')}</option>
    </select>
  </div>
</div>

<label class="setting-row">
  <span><strong>{t('桌面歌词显示译文')}</strong><small>{t('跟随主程序译文开关')}</small></span>
  <input
    type="checkbox"
    role="switch"
    checked={overlayCfg.showTranslation}
    onchange={e => void saveOverlay({ showTranslation: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span><strong>{t('桌面歌词显示罗马音')}</strong><small>{t('跟随主程序罗马音开关')}</small></span>
  <input
    type="checkbox"
    role="switch"
    checked={overlayCfg.showRomanization}
    onchange={e => void saveOverlay({ showRomanization: e.currentTarget.checked })}
  />
</label>

<!-- 当前歌曲悬浮窗 · 桌面迷你组件 -->
<h3 class="settings-group-title extra-group-title">{t('悬浮当前页面（Now Playing Widget）')}</h3>
<label class="setting-row">
  <span>
    <strong>{t('开启悬浮当前页面')}</strong>
    <small>{t('点击即启动透明置顶小窗展示封面、歌名与进度条，自动鼠标穿透（快捷键 Ctrl+Alt+W）')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={nowWidget.enabled}
    onchange={() => void toggleNowWidget()}
  />
</label>

<label class="setting-row">
  <span>
    <strong>{t('开启悬浮当前页面设置')}</strong>
    <small>{t(nowWidget.editing ? '已解锁拖动与外观设置面板（已暂停穿透）' : '解锁拖动位置并展开尺寸、字体、透明度设置（快捷键 Ctrl+Alt+Shift+W）')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={nowWidget.editing}
    onchange={() => void toggleNowWidgetEdit()}
  />
</label>
{#if nowWidgetMsg}<p class="settings-message" role="status">{t(nowWidgetMsg)}</p>{/if}

<div class="extra-card">
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('悬浮窗宽度')}</strong>
      <small>{nowWidget.settings.width} px</small>
    </div>
    <input
      type="range"
      min={260}
      max={620}
      step={10}
      value={nowWidget.settings.width}
      oninput={e => void saveNowWidget({ width: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('文字与尺寸缩放')}</strong>
      <small>{nowWidget.settings.fontScale ?? 100}%</small>
    </div>
    <input
      type="range"
      min={80}
      max={150}
      step={5}
      value={nowWidget.settings.fontScale ?? 100}
      oninput={e => void saveNowWidget({ fontScale: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('整体不透明度')}</strong>
      <small>{nowWidget.settings.opacity ?? 100}%</small>
    </div>
    <input
      type="range"
      min={25}
      max={100}
      step={5}
      value={nowWidget.settings.opacity ?? 100}
      oninput={e => void saveNowWidget({ opacity: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('背景底色浓度')}</strong>
      <small>{nowWidget.settings.bgOpacity ?? 92}%</small>
    </div>
    <input
      type="range"
      min={0}
      max={100}
      step={5}
      value={nowWidget.settings.bgOpacity ?? 92}
      oninput={e => void saveNowWidget({ bgOpacity: e.currentTarget.valueAsNumber })}
    />
  </div>
  <div class="extra-row">
    <div class="extra-label">
      <strong>{t('文字颜色')}</strong>
      <small>{nowWidget.settings.color ?? '#ffffff'}</small>
    </div>
    <div class="color-pair">
      <input
        type="color"
        value={nowWidget.settings.color ?? '#ffffff'}
        aria-label={t('当前歌曲悬浮窗文字颜色')}
        onchange={e => void saveNowWidget({ color: e.currentTarget.value })}
      />
      <input
        type="text"
        maxlength="7"
        value={nowWidget.settings.color ?? '#ffffff'}
        onchange={e => void saveNowWidget({ color: e.currentTarget.value })}
      />
    </div>
  </div>
</div>

<label class="setting-row">
  <span><strong>{t('悬浮窗显示专辑封面')}</strong><small>{t('关闭后仅保留歌名、歌手与进度条')}</small></span>
  <input
    type="checkbox"
    role="switch"
    checked={nowWidget.settings.cover}
    onchange={e => void saveNowWidget({ cover: e.currentTarget.checked })}
  />
</label>

<label class="setting-row">
  <span><strong>{t('悬浮窗显示播放进度条')}</strong><small>{t('底部细进度条实时跟随当前曲目进度')}</small></span>
  <input
    type="checkbox"
    role="switch"
    checked={nowWidget.settings.showProgress !== false}
    onchange={e => void saveNowWidget({ showProgress: e.currentTarget.checked })}
  />
</label>

<!-- 网易云译文、自动翻译与 AI API -->
<h3 class="settings-group-title extra-group-title">{t('网易云译文、自动翻译与 AI API')}</h3>

<label class="setting-row">
  <span>
    <strong>{t('优先匹配网易云中文译文')}</strong>
    <small>{t('保留 Better Lyrics / Unison 原词和时间轴，自动补齐匹配的网易云中文翻译')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={aiCfg.neteaseEnabled}
    onchange={e => {
      aiCfg = { ...aiCfg, neteaseEnabled: e.currentTarget.checked };
      void saveAi(false);
    }}
  />
</label>

<div class="extra-card">
  <div class="extra-row">
    <div class="extra-label"><strong>{t('目标翻译语言')}</strong></div>
    <select
      value={aiCfg.language}
      onchange={e => {
        aiCfg = { ...aiCfg, language: e.currentTarget.value };
        void saveAi(false);
      }}
    >
      <option value="zh-CN">{t('简体中文')}</option>
      <option value="zh-TW">繁體中文</option>
      <option value="en">English</option>
      <option value="ja">日本語</option>
      <option value="ko">한국어</option>
    </select>
  </div>

  <div class="extra-row">
    <div class="extra-label"><strong>{t('罗马音生成规则')}</strong></div>
    <select
      value={aiCfg.romanizationMode ?? 'auto'}
      onchange={e => {
        aiCfg = { ...aiCfg, romanizationMode: e.currentTarget.value as AiStatus['romanizationMode'] };
        void saveAi(false);
      }}
    >
      <option value="auto">{t('自动识别（日 / 韩 / 中）')}</option>
      <option value="ja">{t('仅日语假名 / 罗马音')}</option>
      <option value="ko">{t('仅韩语谚文罗马音')}</option>
      <option value="zh">{t('包含中文拼音')}</option>
    </select>
  </div>

  <div class="extra-row">
    <div class="extra-label"><strong>{t('翻译源优先级')}</strong></div>
    <div class="trans-priority-list">
      {#each aiCfg.translationOrder ?? ['netease', 'ai', 'google'] as prov, idx (prov)}
        <div class="trans-priority-chip">
          <span>{idx + 1}. {t(translationNames[prov] ?? prov)}</span>
          <button type="button" class="order-btn" disabled={idx === 0} onclick={() => moveTranslationPriority(idx, -1)}><ArrowUp size={12} /></button>
          <button type="button" class="order-btn" disabled={idx === (aiCfg.translationOrder?.length ?? 3) - 1} onclick={() => moveTranslationPriority(idx, 1)}><ArrowDown size={12} /></button>
        </div>
      {/each}
    </div>
  </div>

  <div class="extra-row">
    <div class="extra-label"><strong>{t('翻译与罗马音引擎')}</strong></div>
    <select
      value={aiCfg.provider}
      onchange={e => {
        aiCfg = { ...aiCfg, provider: e.currentTarget.value === 'ai' ? 'ai' : 'auto' };
      }}
    >
      <option value="auto">{t('自动：Unison + Google 免费备用')}</option>
      <option value="ai">{t('AI API：OpenAI 兼容接口')}</option>
    </select>
  </div>

  <div class="extra-field">
    <label>
      <span>API Base URL</span>
      <input type="url" bind:value={aiCfg.baseUrl} placeholder="https://api.openai.com/v1" />
    </label>
  </div>
  <div class="extra-field">
    <label>
      <span>API Key {t(aiCfg.hasKey ? '（已加密保存于 Windows 凭据库）' : '（未保存）')}</span>
      <input type="password" bind:value={aiKeyDraft} placeholder={t('输入新 Key；留空保留已保存 Key')} autocomplete="new-password" />
    </label>
  </div>
  <div class="extra-field">
    <label>
      <span>{t('模型名称 (Model ID)')}</span>
      <input type="text" bind:value={aiCfg.model} placeholder={t('例如 gpt-4o-mini / gemini-2.5-flash')} />
    </label>
  </div>

  <label class="extra-switch-inline">
    <input type="checkbox" bind:checked={aiCfg.fallback} />
    <span>{t('AI 请求失败时自动回退免费翻译服务')}</span>
  </label>

  <div class="extra-btn-row">
    <button class="pill-btn primary" type="button" disabled={aiBusy} onclick={() => void saveAi(false)}>
      {t('保存翻译设置')}
    </button>
    <button class="pill-btn" type="button" disabled={aiBusy} onclick={() => void saveAi(true)}>
      {t('保存并测试 AI')}
    </button>
    {#if aiCfg.hasKey}
      <button class="pill-btn" type="button" disabled={aiBusy} onclick={() => void saveAi(false, true)}>
        {t('清除 Key')}
      </button>
    {/if}
    <button class="pill-btn" type="button" disabled={betterBusy} onclick={() => void verifyBetterLyrics()}>
      <ShieldCheck size={14} />
      <span>{t(betterBusy ? '等待浏览器验证…' : betterAuth.authorized ? 'Better Lyrics 已验证 ✓（重验）' : '在浏览器验证 Better Lyrics')}</span>
    </button>
  </div>
  {#if aiMsg}<p class="settings-message" role="status">{t(aiMsg)}</p>{/if}
</div>

<style>
  .lyric-priority-section {
    margin: 18px 0 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .section-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
  }
  .header-titles h3 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .header-titles p {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--muted);
    line-height: 1.4;
  }
  .reset-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: transparent;
    border: 0;
    color: var(--muted);
    font-size: 13px;
    cursor: pointer;
    padding: 4px 8px;
    border-radius: 8px;
    white-space: nowrap;
    transition: color 0.15s, background 0.15s;
  }
  .reset-btn:hover {
    color: var(--accent);
    background: var(--hover);
  }
  .sources-list {
    display: flex;
    flex-direction: column;
    background: var(--surface, #141416);
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    border-radius: 12px;
    overflow: hidden;
  }
  .source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border, rgba(255, 255, 255, 0.05));
    transition: background 0.12s;
  }
  .source-row:last-child {
    border-bottom: 0;
  }
  .source-row:hover {
    background: var(--hover, rgba(255, 255, 255, 0.03));
  }
  .source-row.is-disabled {
    opacity: 0.55;
  }
  .source-label {
    display: flex;
    align-items: center;
    gap: 12px;
    cursor: pointer;
    user-select: none;
    flex: 1;
    min-width: 0;
  }
  .source-label input[type='checkbox'] {
    width: 17px;
    height: 17px;
    accent-color: var(--accent, #6366f1);
    cursor: pointer;
  }
  .source-name {
    font-size: 14px;
    font-weight: 500;
    color: var(--ink, #fff);
  }
  .source-controls {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .kind-tag {
    font-size: 12px;
    font-weight: 500;
    padding: 2px 7px;
    border-radius: 5px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--muted, #aaa);
    letter-spacing: 0.5px;
  }
  .kind-tag.kind-syllable {
    color: #a78bfa;
    background: rgba(167, 139, 250, 0.12);
  }
  .kind-tag.kind-word {
    color: #38bdf8;
    background: rgba(56, 189, 248, 0.12);
  }
  .kind-tag.kind-line {
    color: #4ade80;
    background: rgba(74, 222, 128, 0.12);
  }
  .kind-tag.kind-text {
    color: #94a3b8;
    background: rgba(148, 163, 184, 0.1);
  }
  .move-btns {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .move-btn {
    width: 28px;
    height: 28px;
    flex: 0 0 28px;
    position: relative;
    z-index: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 6px;
    border: 0;
    background: transparent;
    color: var(--muted, #888);
    cursor: pointer;
    transition: background 0.15s, color 0.15s;
  }
  .move-btn :global(svg) {
    pointer-events: none;
  }
  .move-btn:hover:not(:disabled) {
    background: var(--hover, rgba(255, 255, 255, 0.1));
    color: var(--ink, #fff);
  }
  .move-btn:disabled {
    opacity: 0.25;
    cursor: not-allowed;
  }
  .exp-badge {
    display: inline-block;
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 4px;
    background: rgba(147, 51, 234, 0.2);
    color: #c084fc;
    margin-left: 6px;
    font-weight: normal;
  }
  .extra-group-title {
    margin: 22px 2px 8px;
    font-size: 14px;
  }
  .extra-card {
    padding: 14px;
    border-radius: 12px;
    background: var(--surface, #141416);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 11px;
    margin-bottom: 10px;
  }
  .extra-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .extra-label strong {
    display: block;
    font-size: 13.5px;
  }
  .extra-label small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .extra-row input[type='range'] {
    width: 190px;
    accent-color: var(--accent);
  }
  .extra-row select,
  .extra-field input,
  .color-pair input[type='text'] {
    padding: 6px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font: inherit;
    font-size: 12.5px;
  }
  .color-pair {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .color-pair input[type='color'] {
    width: 34px;
    height: 28px;
    border: 0;
    background: transparent;
    padding: 0;
    cursor: pointer;
  }
  .color-pair input[type='text'] {
    width: 82px;
  }
  .extra-field label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--muted);
  }
  .extra-switch-inline {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    cursor: pointer;
  }
  .extra-switch-inline input {
    accent-color: var(--accent);
  }
  .extra-btn-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 2px;
  }
  .pill-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 6px 13px;
    border-radius: 9px;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--ink);
    font-size: 12.5px;
  }
  .pill-btn:hover:enabled {
    background: var(--hover);
  }
  .pill-btn.primary {
    background: var(--accent);
    color: var(--on-accent, #16151a);
    border-color: var(--accent);
    font-weight: 600;
  }
</style>
