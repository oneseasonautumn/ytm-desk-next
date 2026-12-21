<script module lang="ts">
  export type Hotkey = { code: string; ctrl: boolean; alt: boolean; shift: boolean };
  export type HotkeyStatus = { enabled: boolean; bindings: (Hotkey | null)[]; error: string | null };
</script>

<script lang="ts">
  import { X } from '@lucide/svelte';
  import { shortcuts } from './shortcuts';
  import type { Translate } from '../i18n';

  let {
    status,
    busy,
    update,
    translate: t = (s: string) => s,
  }: {
    status: HotkeyStatus | undefined;
    busy: boolean;
    update: (enabled?: boolean, bindings?: (Hotkey | null)[]) => Promise<void>;
    translate?: Translate;
  } = $props();

  let recording = $state<number>();
  let hint = $state('');

  const actions = [
    { title: '播放 / 暂停', desc: '在播放与暂停之间切换。' },
    { title: '下一首', desc: '跳至待播清单中的下一首歌曲。' },
    { title: '上一首', desc: '返回待播清单中的上一首歌曲。' },
    { title: '快转', desc: '歌曲向前跳转 10 秒。' },
    { title: '倒转', desc: '歌曲向后倒转 10 秒。' },
    { title: '切换随机播放', desc: '开启或关闭待播清单的随机播放。' },
    { title: '切换循环模式', desc: '依序切换循环模式：关闭、全部循环、单曲循环。' },
  ] as const;

  const defaults: (Hotkey | null)[] = [
    { code: 'Space', ctrl: true, alt: true, shift: false },
    { code: 'ArrowRight', ctrl: true, alt: true, shift: false },
    { code: 'ArrowLeft', ctrl: true, alt: true, shift: false },
    { code: 'PageUp', ctrl: true, alt: true, shift: false },
    { code: 'PageDown', ctrl: true, alt: true, shift: false },
    null,
    null,
  ];

  const keyNames: Record<string, string> = {
    ArrowLeft: 'Left',
    ArrowRight: 'Right',
    ArrowUp: 'Up',
    ArrowDown: 'Down',
  };

  function labels(binding: Hotkey) {
    const key = keyNames[binding.code] ?? binding.code.replace(/^(Key|Digit)/, '');
    return [
      ...(binding.ctrl ? ['Ctrl'] : []),
      ...(binding.alt ? ['Alt'] : []),
      ...(binding.shift ? ['Shift'] : []),
      key,
    ];
  }

  function currentBindings(): (Hotkey | null)[] {
    if (status?.bindings?.length === actions.length) {
      return [...status.bindings];
    }
    return [...defaults];
  }

  function capture(event: KeyboardEvent, index: number) {
    if (recording !== index || event.key === 'Tab') return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape') {
      recording = undefined;
      hint = '';
      return;
    }
    if (event.repeat || event.isComposing || ['Control', 'Alt', 'Shift', 'Meta'].includes(event.key)) {
      return;
    }
    if (
      event.metaKey ||
      (!event.ctrlKey && !event.altKey) ||
      !/^(Key[A-Z]|Digit[0-9]|Arrow(Up|Down|Left|Right)|Space|PageUp|PageDown|Home|End|F([1-9]|1[01]))$/.test(
        event.code
      )
    ) {
      hint = '请选择含 Ctrl 或 Alt 的字母、数字、方向键、PageUp/PageDown、Home/End、空格或 F1–F11 组合。';
      return;
    }
    const bindings = currentBindings();
    bindings[index] = {
      code: event.code,
      ctrl: event.ctrlKey,
      alt: event.altKey,
      shift: event.shiftKey,
    };
    recording = undefined;
    hint = '';
    void update(undefined, bindings);
  }

  function clearBinding(index: number) {
    const bindings = currentBindings();
    bindings[index] = null;
    if (recording === index) recording = undefined;
    hint = '';
    void update(undefined, bindings);
  }

  async function toggle(input: HTMLInputElement) {
    await update(input.checked);
    input.checked = status?.enabled ?? false;
  }
</script>

<label class="setting-row">
  <span>
    <strong>{t('启用全局快捷键')}</strong>
    <small>{t('在系统任何角落均可控制的键盘快捷键。')}</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={status?.enabled ?? false}
    disabled={!status || busy}
    onchange={e => toggle(e.currentTarget)}
  />
</label>

{#if status?.error}
  <p class="settings-message" role="alert">{status.error}</p>
{/if}

<div class="section-head">
  <h3 class="settings-group-title">{t('播放控制')}</h3>
  <button
    class="pill"
    disabled={busy || !status}
    onclick={() => {
      recording = undefined;
      hint = '';
      void update(undefined, defaults);
    }}
  >
    {t('恢复默认组合键')}
  </button>
</div>

<div class="hotkey-card" role="list" aria-label={t('播放控制全局快捷键')}>
  {#each actions as action, index (action.title)}
    {@const binding = (status?.bindings?.length === actions.length ? status.bindings[index] : defaults[index])}
    <div class="hotkey-row" role="listitem">
      <div class="hotkey-info">
        <strong>{t(action.title)}</strong>
        <small>{t(action.desc)}</small>
      </div>
      <div class="hotkey-controls">
        {#if recording === index}
          <span class="hotkey-recording">{t('请按下新组合键…')}</span>
        {:else if binding}
          <span class="hotkey-keys">
            {#each labels(binding) as key}
              <kbd>{key}</kbd>
            {/each}
          </span>
        {:else}
          <span class="hotkey-off">{t('关闭')}</span>
        {/if}

        <button
          class="pill reassign-btn"
          class:recording={recording === index}
          disabled={busy || !status}
          aria-label={t('重新指派') + ' ' + t(action.title) + ' ' + t('快捷键')}
          onclick={() => {
            recording = recording === index ? undefined : index;
            hint = '';
          }}
          onkeydown={event => capture(event, index)}
          onblur={() => {
            if (recording === index) {
              recording = undefined;
              hint = '';
            }
          }}
        >
          {t(recording === index ? '按下快捷键…' : '重新指派')}
        </button>

        {#if binding}
          <button
            class="clear-btn"
            disabled={busy || !status}
            aria-label={'清除' + action.title + '快捷键'}
            title={t('清除快捷键')}
            onclick={() => clearBinding(index)}
          >
            <X size={14} />
          </button>
        {/if}
      </div>
    </div>
  {/each}
</div>

{#if hint}
  <p class="settings-message" role="status">{t(hint)}</p>
{/if}

<h3 class="settings-group-title in-window-title">{t('桌面悬浮窗全局快捷键')}</h3>
<dl class="shortcut-list">
  <div>
    <dt>{t('开启 / 关闭悬浮当前页面')}</dt>
    <dd><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>W</kbd></dd>
  </div>
  <div>
    <dt>{t('开启 / 锁定悬浮当前页面设置')}</dt>
    <dd><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Shift</kbd><kbd>W</kbd></dd>
  </div>
  <div>
    <dt>{t('开启 / 关闭桌面悬浮歌词')}</dt>
    <dd><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>L</kbd></dd>
  </div>
  <div>
    <dt>{t('开启 / 锁定桌面悬浮歌词设置')}</dt>
    <dd><kbd>Ctrl</kbd><kbd>Alt</kbd><kbd>Shift</kbd><kbd>L</kbd></dd>
  </div>
</dl>

<h3 class="settings-group-title in-window-title">{t('窗口内')}</h3>
<dl class="shortcut-list">
  {#each shortcuts as shortcut (shortcut.action)}
    <div>
      <dt>{t(shortcut.label)}</dt>
      <dd>
        {#each shortcut.keys as key}
          <kbd>{key}</kbd>
        {/each}
      </dd>
    </div>
  {/each}
  <div><dt>{t('关闭设置或退出剧院')}</dt><dd><kbd>Esc</kbd></dd></div>
</dl>

<style>
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin: 16px 0 8px;
  }
  .section-head .settings-group-title {
    margin: 0;
  }
  .in-window-title {
    margin-top: 18px;
  }
  .hotkey-card {
    border: 1px solid var(--border);
    border-radius: var(--card-corner, 12px);
    background: var(--surface);
    overflow: hidden;
  }
  .hotkey-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 13px 16px;
    border-bottom: 1px solid var(--border);
  }
  .hotkey-row:last-child {
    border-bottom: none;
  }
  .hotkey-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .hotkey-info strong {
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
  }
  .hotkey-info small {
    font-size: 12px;
    color: var(--muted);
  }
  .hotkey-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    flex-wrap: wrap;
    justify-content: flex-end;
  }
  .hotkey-keys {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .hotkey-keys kbd {
    min-width: 28px;
    padding: 3px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--ink);
    font-size: 12px;
    font-family: inherit;
    text-align: center;
  }
  .hotkey-off {
    font-size: 12px;
    color: var(--muted);
    padding: 0 4px;
  }
  .hotkey-recording {
    font-size: 12px;
    color: var(--accent);
    font-weight: 500;
  }
  .reassign-btn {
    border-radius: 999px;
    padding: 5px 12px;
    font-size: 12px;
  }
  .reassign-btn.recording {
    border-color: var(--accent);
    color: var(--accent);
  }
  .clear-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 999px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    transition: background-color 0.15s ease, color 0.15s ease;
  }
  .clear-btn:hover:not(:disabled) {
    background: var(--hover);
    color: var(--ink);
  }
  .clear-btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }
  dd {
    align-items: center;
    flex-wrap: wrap;
    justify-content: flex-end;
  }
</style>
