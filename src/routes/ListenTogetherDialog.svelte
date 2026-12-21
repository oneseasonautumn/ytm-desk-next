<script lang="ts">
  import { Check, Copy, Crown, Music2, RefreshCw, UserMinus, UserPlus, Users, X } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  export type LtTrack = {
    id: string;
    title: string;
    artist: string;
    thumbnail?: string;
    duration?: number;
  };

  export type LtUser = {
    userId: string;
    username: string;
    isHost: boolean;
    isConnected: boolean;
  };

  export type LtPendingJoin = {
    userId: string;
    username: string;
  };

  export type LtPendingSuggestion = {
    suggestionId: string;
    fromUserId: string;
    fromUsername: string;
    trackInfo: LtTrack;
  };

  export type LtState = {
    connectionState: string;
    role: 'none' | 'host' | 'guest';
    roomCode: string;
    inviteCode: string;
    serverUrl: string;
    userId: string;
    hostId: string;
    users: LtUser[];
    pendingJoins: LtPendingJoin[];
    pendingSuggestions: LtPendingSuggestion[];
    queue: LtTrack[];
    currentTrack: LtTrack | null;
    isPlaying: boolean;
    positionMs: number;
    volume: number;
    autoApprove: boolean;
    syncVolume: boolean;
    waitingApproval: boolean;
    error: string;
    statusMessage: string;
  };

  let {
    state: lt,
    defaultNickname = '',
    canSuggestCurrent = false,
    translate: t = (s: string) => s,
    onCreateRoom,
    onJoinRoom,
    onLeaveRoom,
    onApproveJoin,
    onRejectJoin,
    onKickUser,
    onTransferHost,
    onSuggestCurrent,
    onApproveSuggestion,
    onRejectSuggestion,
    onRequestSync,
    onSetOptions,
    onClose,
  }: {
    state: LtState;
    defaultNickname?: string;
    canSuggestCurrent?: boolean;
    translate?: Translate;
    onCreateRoom: (username: string, serverUrl?: string) => Promise<void> | void;
    onJoinRoom: (inviteCode: string, username: string) => Promise<void> | void;
    onLeaveRoom: () => Promise<void> | void;
    onApproveJoin: (userId: string) => Promise<void> | void;
    onRejectJoin: (userId: string) => Promise<void> | void;
    onKickUser: (userId: string) => Promise<void> | void;
    onTransferHost: (userId: string) => Promise<void> | void;
    onSuggestCurrent: () => Promise<void> | void;
    onApproveSuggestion: (suggestionId: string, track: LtTrack) => Promise<void> | void;
    onRejectSuggestion: (suggestionId: string) => Promise<void> | void;
    onRequestSync: () => Promise<void> | void;
    onSetOptions: (opts: { autoApprove?: boolean; syncVolume?: boolean }) => Promise<void> | void;
    onClose: () => void;
  } = $props();

  let tab = $state<'join' | 'host'>('join');
  let nickname = $state('');
  let inviteCode = $state('');
  let customServer = $state('');
  let showAdvanced = $state(false);
  let copied = $state(false);
  let localError = $state('');

  $effect(() => {
    if (!nickname && defaultNickname) {
      nickname = defaultNickname;
    }
  });

  const inRoom = $derived(lt.role === 'host' || lt.role === 'guest');
  const busy = $derived(lt.connectionState === 'connecting' || lt.waitingApproval);

  async function copyInvite() {
    const text = lt.inviteCode || lt.roomCode;
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => (copied = false), 1800);
    } catch {}
  }

  async function submitJoin() {
    localError = '';
    const name = nickname.trim();
    const code = inviteCode.trim();
    if (!name) { localError = t('请输入您的昵称'); return; }
    if (!code) { localError = t('请贴上朋友传给您的邀请码'); return; }
    await onJoinRoom(code, name);
  }

  async function submitHost() {
    localError = '';
    const name = nickname.trim();
    if (!name) { localError = t('请输入您的昵称'); return; }
    await onCreateRoom(name, customServer.trim() || undefined);
  }
</script>

<div class="lt-backdrop" role="presentation" onclick={onClose}>
  <div class="lt-modal" role="dialog" aria-modal="true" aria-label={t('共同收听')} tabindex="-1" onkeydown={e => { if (e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) { e.preventDefault(); e.stopPropagation(); onClose(); } }} onclick={e => e.stopPropagation()}>
    <header class="lt-head">
      <div class="lt-title-row">
        <Users size={20} class="lt-icon" />
        <strong>{t('共同收听')}</strong>
      </div>
      <button class="icon lt-close" aria-label={t('关闭')} onclick={onClose}><X size={18} /></button>
    </header>
    <p class="lt-sub">{t('无论身在何处，都能与好友实时同步享受同一首音乐。')}</p>

    {#if !inRoom}
      <div class="lt-tabs" role="tablist" aria-label={t('共同收听模式')}>
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'join'}
          class="lt-tab"
          class:active={tab === 'join'}
          onclick={() => { tab = 'join'; localError = ''; }}
        >
          {t('加入房间')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'host'}
          class="lt-tab"
          class:active={tab === 'host'}
          onclick={() => { tab = 'host'; localError = ''; }}
        >
          {t('主持房间')}
        </button>
      </div>

      <div class="lt-form">
        <label class="lt-field">
          <span>{t('显示名称')}</span>
          <input
            type="text"
            placeholder={t('请输入您的昵称')}
            maxlength="32"
            bind:value={nickname}
            onkeydown={e => e.key === 'Enter' && (tab === 'join' ? void submitJoin() : void submitHost())}
          />
        </label>

        {#if tab === 'join'}
          <label class="lt-field">
            <span>{t('邀请码')}</span>
            <input
              type="text"
              placeholder={t('在此贴上朋友传给您的邀请码')}
              bind:value={inviteCode}
              onkeydown={e => e.key === 'Enter' && void submitJoin()}
            />
          </label>
          <p class="lt-hint">{t('邀请码内已包含所有服务器连线资讯，无需手动设定其他参数。')}</p>
        {:else}
          <label class="lt-switch">
            <input
              type="checkbox"
              checked={lt.autoApprove}
              onchange={e => void onSetOptions({ autoApprove: e.currentTarget.checked })}
            />
            <span>{t('自动批准好友加入申请')}</span>
          </label>
          <button type="button" class="lt-adv-toggle" onclick={() => (showAdvanced = !showAdvanced)}>
            {t(showAdvanced ? '收起自订中继服务器' : '自订中继服务器（可选）')}
          </button>
          {#if showAdvanced}
            <label class="lt-field">
              <span>{t('WebSocket 服务器（留空使用预设中继）')}</span>
              <input type="text" placeholder="wss://metroserverx.meowery.eu/ws" bind:value={customServer} />
            </label>
          {/if}
          <p class="lt-hint">{t('创建房间后将自动生成包含连线资讯的邀请码，复制即可分享给好友。')}</p>
        {/if}

        {#if localError || lt.error}
          <p class="lt-error" role="alert">{t(localError || lt.error)}</p>
        {:else if lt.statusMessage && busy}
          <p class="lt-status">{t(lt.statusMessage)}</p>
        {/if}

        {#if tab === 'join'}
          <button type="button" class="lt-primary" disabled={busy} onclick={() => void submitJoin()}>
            {t(lt.waitingApproval ? '等待主持人批准…' : busy ? '正在连线…' : '加入房间')}
          </button>
          {#if busy}
            <button type="button" class="lt-ghost" onclick={() => void onLeaveRoom()}>{t('取消连线')}</button>
          {/if}
        {:else}
          <button type="button" class="lt-primary" disabled={busy} onclick={() => void submitHost()}>
            {t(busy ? '正在创建房间…' : '主持房间')}
          </button>
        {/if}
      </div>
    {:else}
      <div class="lt-room">
        <div class="lt-invite-card">
          <div class="lt-invite-meta">
            <span class="lt-badge" class:host={lt.role === 'host'}>
              {t(lt.role === 'host' ? '主持中' : '共同收听中')}
            </span>
            <small>{t('房号')} {lt.roomCode}</small>
          </div>
          <div class="lt-invite-row">
            <code class="lt-invite-code" title={lt.inviteCode}>{lt.inviteCode}</code>
            <button type="button" class="lt-copy-btn" onclick={() => void copyInvite()}>
              {#if copied}<Check size={14} /> {t('已复制')}{:else}<Copy size={14} /> {t('复制邀请码')}{/if}
            </button>
          </div>
        </div>

        {#if lt.currentTrack?.id}
          <div class="lt-now-card">
            <Music2 size={16} />
            <div class="lt-now-info">
              <strong>{lt.currentTrack.title || lt.currentTrack.id}</strong>
              <small>{lt.currentTrack.artist || t('未知歌手')} · {t(lt.isPlaying ? '正在播放' : '已暂停')}</small>
            </div>
            <button
              type="button"
              class="pill lt-mini-btn"
              title={t(lt.role === 'host' ? '立即向房间广播当前播放进度' : '向主持人重新同步播放')}
              onclick={() => void onRequestSync()}
            >
              <RefreshCw size={13} /> {t('同步')}
            </button>
          </div>
        {/if}

        {#if lt.role === 'host' && lt.pendingJoins.length > 0}
          <div class="lt-section">
            <strong>{t('待批准加入')} ({lt.pendingJoins.length})</strong>
            {#each lt.pendingJoins as req (req.userId)}
              <div class="lt-item-row">
                <span><UserPlus size={14} /> {req.username}</span>
                <div class="lt-row-actions">
                  <button type="button" class="pill" onclick={() => void onApproveJoin(req.userId)}>{t('批准')}</button>
                  <button type="button" class="pill" onclick={() => void onRejectJoin(req.userId)}>{t('拒绝')}</button>
                </div>
              </div>
            {/each}
          </div>
        {/if}

        {#if lt.role === 'host' && lt.pendingSuggestions.length > 0}
          <div class="lt-section">
            <strong>{t('好友点歌建议')} ({lt.pendingSuggestions.length})</strong>
            {#each lt.pendingSuggestions as sug (sug.suggestionId)}
              <div class="lt-item-row">
                <span>{sug.fromUsername} {t('推荐：')}{sug.trackInfo.title}</span>
                <div class="lt-row-actions">
                  <button type="button" class="pill" onclick={() => void onApproveSuggestion(sug.suggestionId, sug.trackInfo)}>{t('插播')}</button>
                  <button type="button" class="pill" onclick={() => void onRejectSuggestion(sug.suggestionId)}>{t('忽略')}</button>
                </div>
              </div>
            {/each}
          </div>
        {/if}

        <div class="lt-section">
          <strong>{t('房间成员')} ({lt.users.length})</strong>
          <div class="lt-members">
            {#each lt.users as user (user.userId)}
              <div class="lt-item-row">
                <span class="lt-user-name">
                  {#if user.isHost}<Crown size={14} class="lt-crown" />{/if}
                  {user.username || t('听众')}
                  {#if user.userId === lt.userId}<em class="lt-me">{t('(我)')}</em>{/if}
                  {#if !user.isConnected}<em class="lt-offline">{t('离线')}</em>{/if}
                </span>
                {#if lt.role === 'host' && user.userId !== lt.userId}
                  <div class="lt-row-actions">
                    <button type="button" class="pill" title={t('移交主持权')} onclick={() => void onTransferHost(user.userId)}>{t('设为房主')}</button>
                    <button type="button" class="pill" title={t('移出房间')} onclick={() => void onKickUser(user.userId)}><UserMinus size={13} /></button>
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        </div>

        {#if lt.role === 'host'}
          <label class="lt-switch">
            <input
              type="checkbox"
              checked={lt.autoApprove}
              onchange={e => void onSetOptions({ autoApprove: e.currentTarget.checked })}
            />
            <span>{t('自动批准好友加入申请')}</span>
          </label>
        {:else}
          <div class="lt-guest-tools">
            <label class="lt-switch">
              <input
                type="checkbox"
                checked={lt.syncVolume}
                onchange={e => void onSetOptions({ syncVolume: e.currentTarget.checked })}
              />
              <span>{t('同步主持人音量')}</span>
            </label>
            {#if canSuggestCurrent}
              <button type="button" class="pill" onclick={() => void onSuggestCurrent()}>
                {t('将我当前歌曲推荐给主持人')}
              </button>
            {/if}
          </div>
        {/if}

        {#if lt.error}
          <p class="lt-error" role="alert">{t(lt.error)}</p>
        {:else if lt.statusMessage}
          <p class="lt-status">{t(lt.statusMessage)}</p>
        {/if}

        <button type="button" class="lt-danger" onclick={() => void onLeaveRoom()}>
          {t(lt.role === 'host' ? '解散并离开房间' : '离开共同收听房间')}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .lt-backdrop {
    position: fixed;
    inset: 0;
    z-index: 95;
    display: grid;
    place-items: center;
    padding: 18px;
    background: color-mix(in srgb, var(--bg, #0d0c11) 68%, rgba(0, 0, 0, 0.72));
    backdrop-filter: blur(8px);
  }
  .lt-modal {
    width: min(460px, 95vw);
    max-height: 86vh;
    overflow-y: auto;
    padding: 24px;
    border-radius: 20px;
    background: var(--surface, #24212c);
    border: 1px solid color-mix(in srgb, var(--border) 75%, rgba(255, 255, 255, 0.14));
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
    display: flex;
    flex-direction: column;
    gap: 14px;
    color: var(--ink);
  }
  .lt-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .lt-title-row {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    font-size: 19px;
  }
  .lt-title-row :global(.lt-icon) {
    color: var(--accent);
  }
  .lt-close {
    width: 32px;
    height: 32px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
  .lt-close:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .lt-sub {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
    line-height: 1.5;
  }
  .lt-tabs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
    padding: 4px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--bg) 55%, var(--card));
    border: 1px solid var(--border);
  }
  .lt-tab {
    border: 0;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 13.5px;
    font-weight: 600;
    padding: 9px 12px;
    border-radius: 999px;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }
  .lt-tab.active {
    background: var(--bg, #131118);
    color: var(--ink);
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25);
  }
  .lt-form,
  .lt-room {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .lt-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .lt-field span {
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .lt-field input {
    width: 100%;
    box-sizing: border-box;
    padding: 11px 14px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--bg) 50%, var(--card));
    color: var(--ink);
    font: inherit;
    font-size: 14px;
    outline: none;
  }
  .lt-field input:focus {
    border-color: var(--accent);
  }
  .lt-hint {
    margin: -4px 0 0;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.5;
  }
  .lt-adv-toggle {
    align-self: flex-start;
    border: 0;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    padding: 0;
    text-decoration: underline;
  }
  .lt-primary {
    width: 100%;
    padding: 12px 18px;
    border-radius: 999px;
    border: 0;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    font: inherit;
    font-size: 14.5px;
    font-weight: 700;
    cursor: pointer;
  }
  .lt-primary:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }
  .lt-ghost {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--ink);
    border-radius: 999px;
    padding: 9px 16px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .lt-danger {
    width: 100%;
    padding: 11px 16px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, #e5534b 55%, var(--border));
    background: color-mix(in srgb, #e5534b 15%, transparent);
    color: #ff7b72;
    font: inherit;
    font-size: 13.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .lt-invite-card {
    padding: 12px 14px;
    border-radius: 14px;
    background: color-mix(in srgb, var(--bg) 45%, var(--card));
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .lt-invite-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    color: var(--muted);
  }
  .lt-badge {
    padding: 2px 9px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 20%, transparent);
    color: var(--accent);
    font-weight: 700;
    font-size: 11.5px;
  }
  .lt-invite-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .lt-invite-code {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--ink);
    padding: 6px 8px;
    border-radius: 8px;
    background: var(--bg);
  }
  .lt-copy-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 7px 12px;
    border-radius: 999px;
    border: 0;
    background: var(--accent);
    color: var(--on-accent, #16151a);
    font: inherit;
    font-size: 12px;
    font-weight: 700;
    cursor: pointer;
    white-space: nowrap;
  }
  .lt-now-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .lt-now-info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .lt-now-info strong,
  .lt-now-info small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lt-now-info strong {
    font-size: 13px;
  }
  .lt-now-info small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .lt-mini-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .lt-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .lt-section > strong {
    font-size: 12.5px;
    color: var(--muted);
  }
  .lt-members {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 150px;
    overflow-y: auto;
  }
  .lt-item-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 10px;
    background: var(--card);
    font-size: 13px;
  }
  .lt-user-name {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .lt-user-name :global(.lt-crown) {
    color: #f5b942;
  }
  .lt-me,
  .lt-offline {
    font-style: normal;
    font-size: 11.5px;
    color: var(--muted);
  }
  .lt-row-actions {
    display: inline-flex;
    gap: 6px;
  }
  .lt-switch {
    display: flex;
    align-items: center;
    gap: 9px;
    font-size: 13px;
    cursor: pointer;
  }
  .lt-guest-tools {
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: flex-start;
  }
  .lt-error {
    margin: 0;
    font-size: 12.5px;
    color: #ff7b72;
  }
  .lt-status {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
</style>
