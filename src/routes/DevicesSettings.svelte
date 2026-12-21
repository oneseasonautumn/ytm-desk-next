<script lang="ts">
  import { Monitor, Pause, Play, Radio, RefreshCw, SkipBack, SkipForward, Smartphone, Volume2 } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type PhoneStatus = {
    type?: string;
    message?: string;
    request?: number;
    name?: string;
    code?: string;
  };

  export type DiscoveredDevice = {
    id: string;
    name: string;
    address: string;
    pairing: boolean;
    paired?: boolean;
    kind?: 'phone' | 'desktop';
  };

  export type RemoteStatus = {
    connectedHost: DiscoveredDevice | null;
    code: string | null;
    busy: boolean;
    error: string | null;
    warning: string | null;
    snapshot: {
      id?: string;
      title?: string;
      artist?: string;
      playing?: boolean;
      volume?: number;
      positionMs?: number;
      durationMs?: number;
    } | null;
    queue: {
      items?: Array<{ id: string; title: string; artist?: string; index: number; selected?: boolean }>;
    } | null;
  };

  let {
    phoneStatus = null,
    remoteStatus = null,
    discovered = [],
    discovering = false,
    listenTogetherRole = 'none',
    autoStartPhone = false,
    setAutoStartPhone,
    pairPhone,
    decidePhone,
    discoverRemote,
    connectRemote,
    disconnectRemote,
    commandRemote,
    transferToRemote,
    transferToPc,
    openListenTogether,
    translate: t = (s: string) => s,
  }: {
    phoneStatus?: PhoneStatus | null;
    remoteStatus?: RemoteStatus | null;
    discovered?: DiscoveredDevice[];
    discovering?: boolean;
    listenTogetherRole?: string;
    autoStartPhone?: boolean;
    setAutoStartPhone?: (enabled: boolean) => Promise<void> | void;
    pairPhone: () => Promise<void> | void;
    decidePhone: (request: number, allow: boolean) => Promise<void> | void;
    discoverRemote: () => Promise<void> | void;
    connectRemote: (device: DiscoveredDevice) => Promise<void> | void;
    disconnectRemote: () => Promise<void> | void;
    commandRemote: (action: string, id?: string, value?: number) => Promise<void> | void;
    transferToRemote: () => Promise<void> | void;
    transferToPc: () => Promise<void> | void;
    openListenTogether: () => void;
    translate?: Translate;
  } = $props();

  const connected = $derived(remoteStatus?.connectedHost ?? null);
  const snap = $derived(remoteStatus?.snapshot ?? null);
  let pairInput = $state('');
  let pairMismatch = $state(false);
  let lastConfirmReq: number | undefined = undefined;
  $effect(() => {
    const req = phoneStatus?.type === 'confirm' ? phoneStatus.request : undefined;
    if (req !== lastConfirmReq) {
      lastConfirmReq = req;
      pairInput = '';
      pairMismatch = false;
    }
  });
</script>

<div class="devices-page">
  <div class="devices-hero">
    <div class="hero-icons" aria-hidden="true">
      <span class="device-circle"><Monitor size={18} /></span>
      <span class="device-link-dots">····</span>
      <span class="device-circle"><Smartphone size={18} /></span>
    </div>
    <div>
      <strong>{t('音乐不中断 · 双向跨端遥控')}</strong>
      <small>{t('电脑与手机互相发现配对，随意接力或远程控制任意设备，并可与好友「共同收听」。')}</small>
    </div>
  </div>

  <!-- Host mode: let phones or other PCs control THIS PC -->
  <div class="devices-card">
    <div class="card-header">
      <strong>{t('允许其他设备控制此电脑')}</strong>
      <button
        class="connect-btn"
        onclick={pairPhone}
        disabled={phoneStatus?.type === 'confirm'}
      >
        {t('生成配对码 (90秒)')}
      </button>
    </div>
    <p class="devices-desc">
      {t('在手机或另一台电脑上扫描局域网设备后，即可发现本机并请求配对控制播放。')}
    </p>
    {#if setAutoStartPhone}
      <div class="auto-phone-row">
        <span>
          <strong>{t('启动时自动开启手机连接')}</strong>
          <small>{t('打开电脑端后自动启动局域网被控服务，已配对手机可直接发现并连接。')}</small>
        </span>
        <label class="switch">
          <input
            type="checkbox"
            checked={autoStartPhone}
            onchange={e => void setAutoStartPhone?.(e.currentTarget.checked)}
          />
          <span></span>
        </label>
      </div>
    {/if}

    {#if phoneStatus?.type === 'confirm' && phoneStatus.request !== undefined}
      {@const request = phoneStatus.request}
      <div class="confirm-box" role="status">
        <p>
          {t('请输入「%s」屏幕上显示的 6 位数字配对码以完成验证：').replace('%s', phoneStatus.name || t('远程设备'))}
        </p>
        <div class="confirm-btns" style="align-items:center;flex-wrap:wrap;gap:8px">
          <input
            type="text"
            inputmode="numeric"
            maxlength="6"
            placeholder={t('6 位数字')}
            value={pairInput}
            oninput={e => {
              pairInput = e.currentTarget.value.replace(/\D+/g, '').slice(0, 6);
              pairMismatch = false;
            }}
            style="width:128px;padding:7px 10px;border-radius:8px;border:1px solid var(--border);background:var(--surface);color:var(--ink);font-size:15px;letter-spacing:3px;text-align:center;font-weight:700"
          />
          <button
            class="connect-btn"
            disabled={pairInput.length !== 6}
            onclick={() => {
              if (pairInput === String(phoneStatus?.code ?? '')) {
                decidePhone(request, true);
              } else {
                pairMismatch = true;
              }
            }}
          >{t('验证并允许')}</button>
          <button class="pill" onclick={() => decidePhone(request, false)}>{t('拒绝配对')}</button>
        </div>
        {#if pairMismatch}
          <p class="phone-notice" style="color:#ff7b8a;margin-top:6px">{t('配对码不匹配，请核对对方设备上的 6 位数字。')}</p>
        {/if}
      </div>
    {:else if phoneStatus?.code}
      <div class="confirm-box" role="status">
        <p>{t(phoneStatus.message || '90 秒内可在手机端输入下方 6 位配对码连接此电脑')}</p>
        <strong class="pair-code">{phoneStatus.code}</strong>
      </div>
    {:else if phoneStatus?.message}
      <p class="phone-notice" role="status">{t(phoneStatus.message)}</p>
    {/if}
  </div>

  <!-- Controller mode: PC discovers & controls a Phone (or another PC) -->
  <div class="devices-card">
    <div class="card-header">
      <strong>{t('控制附近的手机 / 其他电脑')}</strong>
      {#if !connected}
        <button class="pill scan-btn" disabled={discovering || remoteStatus?.busy} onclick={() => void discoverRemote()}>
          <RefreshCw size={14} class={discovering ? 'spin' : ''} />
          {t(discovering ? '正在扫描…' : '扫描设备')}
        </button>
      {:else}
        <button class="pill" onclick={() => void disconnectRemote()}>{t('断开连接')}</button>
      {/if}
    </div>

    {#if remoteStatus?.code}
      <div class="confirm-box" role="status">
        <p>
          {t('请在目标设备核对并确认相同配对码：')}
          <strong class="pair-code">{remoteStatus.code}</strong>
        </p>
      </div>
    {/if}

    {#if remoteStatus?.error || remoteStatus?.warning}
      <p class="remote-err" role="alert">{remoteStatus.error || remoteStatus.warning}</p>
    {/if}

    {#if connected}
      <div class="remote-active">
        <div class="remote-head">
          <span class="device-chip">
            {#if connected.kind === 'phone'}<Smartphone size={14} />{:else}<Monitor size={14} />{/if}
            {t(`正在控制：${connected.name}`)}
          </span>
          <small>{connected.address}</small>
        </div>

        {#if snap?.title || snap?.id}
          <div class="remote-now">
            <strong>{snap.title || t('未知曲目')}</strong>
            <small>{snap.artist || t('未知歌手')}</small>
          </div>
        {:else}
          <p class="devices-desc">{t('目标设备当前空闲，点选曲库歌曲或下方控制即可远程播放。')}</p>
        {/if}

        <div class="remote-transport">
          <button class="pill" onclick={() => void commandRemote('previous')}><SkipBack size={15} /></button>
          <button class="connect-btn" onclick={() => void commandRemote(snap?.playing ? 'pause' : 'resume')}>
            {#if snap?.playing}<Pause size={15} />{:else}<Play size={15} />{/if}
          </button>
          <button class="pill" onclick={() => void commandRemote('next')}><SkipForward size={15} /></button>

          <label class="vol-wrap" title={t('远程设备音量')}>
            <Volume2 size={15} />
            <input
              type="range"
              min="0"
              max="100"
              value={snap?.volume ?? 100}
              onchange={e => void commandRemote('volume-set', undefined, Number(e.currentTarget.value))}
            />
          </label>
        </div>

        <div class="handoff-row">
          <button class="pill" onclick={() => void transferToRemote()}>{t('把电脑当前歌曲转到该设备')}</button>
          <button class="pill" onclick={() => void transferToPc()}>{t('接力回本电脑续播')}</button>
        </div>

        {#if remoteStatus?.queue?.items && remoteStatus.queue.items.length > 0}
          <div class="remote-queue">
            <small class="queue-label">{t(`远程播放队列 (${remoteStatus.queue.items.length})`)}</small>
            {#each remoteStatus.queue.items.slice(0, 8) as entry (`${entry.index}:${entry.id}`)}
              <button
                class="queue-row"
                class:selected={entry.selected}
                onclick={() => void commandRemote('queue-play', entry.id, entry.index)}
              >
                <span class="q-title">{entry.title}</span>
                {#if entry.artist}<small class="q-artist">{entry.artist}</small>{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {:else if discovered.length === 0}
      <p class="devices-desc">
        {t(discovering
          ? '正在局域网寻找可连接的手机与电脑…'
          : '点击「扫描设备」查找同一 Wi-Fi / 局域网中开启「被控服务」的手机或电脑。')}
      </p>
    {:else}
      <div class="device-list">
        {#each discovered as dev (dev.id)}
          <div class="device-item">
            <div class="device-item-info">
              <span class="device-chip">
                {#if dev.kind === 'phone'}<Smartphone size={14} /> {t('手机')}{:else}<Monitor size={14} /> {t('电脑')}{/if}
              </span>
              <div>
                <strong>{dev.name}</strong>
                <small>{t(dev.paired ? '已配对 · 可直接连接' : dev.pairing ? '可以配对' : '请在对方设备生成配对码')}</small>
              </div>
            </div>
            <button
              class="connect-btn"
              disabled={remoteStatus?.busy || (!dev.paired && !dev.pairing)}
              onclick={() => void connectRemote(dev)}
            >
              {t('连接')}
            </button>
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Listen Together shortcut card -->
  <div class="devices-card">
    <div class="card-header">
      <div>
        <strong>{t('共同收听')}</strong>
        <p class="devices-desc">
          {t(listenTogetherRole === 'host'
            ? '正在主持共同收听房间，可管理成员或复制邀请码。'
            : listenTogetherRole === 'guest'
              ? '正在同步收听好友播放的音乐。'
              : '无论身在何处，创建或凭邀请码加入好友房间即时同步听歌。')}
        </p>
      </div>
      <button class="connect-btn" onclick={openListenTogether}>
        <Radio size={14} style="vertical-align:-2px;margin-right:4px" />
        {t(listenTogetherRole !== 'none' ? '查看房间' : '进入共同收听')}
      </button>
    </div>
  </div>
</div>

<style>
  .devices-page {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .devices-hero {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 4px 2px;
  }
  .hero-icons {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  .device-circle {
    width: 38px;
    height: 38px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--accent);
  }
  .device-link-dots {
    color: var(--muted);
    letter-spacing: 2px;
    font-weight: 700;
  }
  .devices-hero strong {
    display: block;
    font-size: 15px;
    color: var(--ink);
  }
  .devices-hero small {
    display: block;
    font-size: 13px;
    color: var(--muted);
  }
  .devices-card {
    padding: 16px 18px;
    border-radius: var(--card-corner, 14px);
    border: 1px solid var(--border);
    background: var(--surface);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .card-header strong {
    font-size: 14px;
    color: var(--ink);
  }
  .devices-desc {
    margin: 0;
    font-size: 13px;
    line-height: 1.55;
    color: var(--muted);
  }
  .scan-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .connect-btn {
    padding: 8px 16px;
    border-radius: 999px;
    border: 1px solid transparent;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    font: inherit;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
  }
  .connect-btn:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }
  .confirm-box {
    padding: 12px 14px;
    border-radius: 10px;
    border: 1px solid color-mix(in srgb, var(--accent) 40%, var(--border));
    background: var(--card);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .confirm-box p {
    margin: 0;
    font-size: 13px;
  }
  .pair-code {
    margin-left: 6px;
    font-size: 16px;
    color: var(--accent);
    letter-spacing: 1px;
  }
  .confirm-btns {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .phone-notice {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
  .auto-phone-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 12px;
    background: var(--surface-soft, rgba(255, 255, 255, 0.04));
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    cursor: pointer;
  }
  .auto-phone-row span {
    display: grid;
    gap: 2px;
  }
  .auto-phone-row strong {
    font-size: 13.5px;
    font-weight: 600;
  }
  .auto-phone-row small {
    font-size: 12px;
    color: var(--muted);
  }
  .auto-phone-row .switch {
    position: relative;
    display: inline-block;
    width: 40px;
    height: 22px;
    flex: 0 0 auto;
    cursor: pointer;
  }
  .auto-phone-row .switch input {
    opacity: 0;
    width: 0;
    height: 0;
  }
  .auto-phone-row .switch span {
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.16);
    border: 1px solid rgba(255, 255, 255, 0.14);
    transition: background 0.18s ease, border-color 0.18s ease;
  }
  .auto-phone-row .switch span::before {
    content: '';
    position: absolute;
    left: 2px;
    top: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
    transition: transform 0.18s ease;
  }
  .auto-phone-row .switch input:checked + span {
    background: var(--accent, #1ed760);
    border-color: transparent;
  }
  .auto-phone-row .switch input:checked + span::before {
    transform: translateX(18px);
  }
  .remote-err {
    margin: 0;
    font-size: 13px;
    color: #ff7b72;
  }
  .device-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .device-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .device-item-info {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .device-item-info strong {
    display: block;
    font-size: 13.5px;
  }
  .device-item-info small {
    display: block;
    font-size: 12px;
    color: var(--muted);
  }
  .device-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 11.5px;
    font-weight: 600;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    white-space: nowrap;
  }
  .remote-active {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--border));
  }
  .remote-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .remote-head small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .remote-now strong {
    display: block;
    font-size: 14px;
  }
  .remote-now small {
    display: block;
    font-size: 12px;
    color: var(--muted);
  }
  .remote-transport {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .vol-wrap {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .vol-wrap input {
    width: 96px;
    accent-color: var(--accent);
  }
  .handoff-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .remote-queue {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 180px;
    overflow-y: auto;
  }
  .queue-label {
    font-size: 11.5px;
    color: var(--muted);
    margin-bottom: 2px;
  }
  .queue-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
    text-align: left;
  }
  .queue-row:hover {
    background: var(--hover);
  }
  .queue-row.selected {
    color: var(--accent);
    font-weight: 600;
  }
  .q-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .q-artist {
    flex-shrink: 0;
    color: var(--muted);
    font-size: 11.5px;
  }
  :global(.spin) {
    animation: spin-dev 0.9s linear infinite;
  }
  @keyframes spin-dev {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
</style>
