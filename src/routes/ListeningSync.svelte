<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import type { Translate } from '../i18n';

  let { translate: t = (s: string) => s }: { translate?: Translate } = $props();

  type Status = {
    listenbrainz: string | null;
    lastfm: string | null;
    lastfmPending: boolean;
    queued: number;
    listenbrainzResult: string | null;
    lastfmResult: string | null;
  };
  let status = $state<Status>();
  let token = $state('');
  let key = $state('');
  let secret = $state('');
  let busy = $state(false);
  let message = $state('');

  async function refresh() {
    if (busy) return;
    try { status = await invoke<Status>('listening_sync_status'); }
    catch (reason) { message = String(reason); }
  }

  onMount(() => {
    if (!isTauri()) return;
    void refresh();
    const timer = setInterval(() => { if (!document.hidden) void refresh(); }, 2500);
    return () => clearInterval(timer);
  });

  async function update(command:string, args?:Record<string, string>) {
    busy = true;
    message = '';
    try {
      status = await invoke<Status>(command, args);
      if (command === 'listenbrainz_connect') token = '';
      if (command === 'lastfm_authorize') { key = ''; secret = ''; }
    } catch (reason) { message = String(reason); }
    finally { busy = false; }
  }
</script>

<h3>{t('收听记录同步')}</h3>
<p class="settings-message">{t('达到收听时长后，会把在线曲目的歌名、歌手和收听时间提交给已连接的服务。')}</p>
<section class="service" aria-label="ListenBrainz">
  <div class="service-header"><strong>ListenBrainz</strong><small>{status?.listenbrainz ? t(`已连接 · ${status.listenbrainz}`) : t('未连接')}</small></div>
  {#if status?.listenbrainz}
    <button class="pill" disabled={busy} onclick={() => update('listening_sync_disconnect', {provider:'listenbrainz'})}>{t('断开 ListenBrainz')}</button>
  {:else}
    <form onsubmit={event => { event.preventDefault(); void update('listenbrainz_connect', {token}); }}>
      <label>{t('用户令牌')} <input type="password" bind:value={token} autocomplete="off" required /></label>
      <button class="pill" disabled={busy || !status || !token.trim()}>{t('连接 ListenBrainz')}</button>
    </form>
  {/if}
  {#if status?.listenbrainzResult}<p class="settings-message">{t(status.listenbrainzResult)}</p>{/if}
</section>
<section class="service" aria-label="Last.fm">
  <div class="service-header"><strong>Last.fm</strong><small>{status?.lastfm ? t(`已连接 · ${status.lastfm}`) : status?.lastfmPending ? t('等待浏览器授权') : t('未连接')}</small></div>
  {#if status?.lastfm}
    <button class="pill" disabled={busy} onclick={() => update('listening_sync_disconnect', {provider:'lastfm'})}>{t('断开 Last.fm')}</button>
  {:else}
    {#if status?.lastfmPending}
      <div class="service-actions">
        <button class="pill" disabled={busy} onclick={() => update('lastfm_finish')}>{t('完成 Last.fm 授权')}</button>
        <button class="pill" disabled={busy} onclick={() => update('listening_sync_disconnect', {provider:'lastfm'})}>{t('取消授权')}</button>
      </div>
    {:else}
      <form onsubmit={event => { event.preventDefault(); void update('lastfm_authorize', {key, secret}); }}>
        <label>API Key <input type="password" bind:value={key} autocomplete="off" required /></label>
        <label>Shared Secret <input type="password" bind:value={secret} autocomplete="off" required /></label>
        <button class="pill" disabled={busy || !status || !key.trim() || !secret.trim()}>{t('打开 Last.fm 授权')}</button>
      </form>
    {/if}
  {/if}
  {#if status?.lastfmResult}<p class="settings-message">{t(status.lastfmResult)}</p>{/if}
</section>
{#if status?.queued}<p class="settings-message">{t(`待同步 ${status.queued} 条`)}</p>{/if}
{#if message}<p class="settings-message" role="alert">{t(message)}</p>{/if}

<style>
  h3 {margin:22px 0 3px;font-size:15px}
  .service {padding:12px 14px;margin-bottom:8px;border:1px solid var(--border);border-radius:12px;background:var(--surface)}
  .service-header,.service-actions {display:flex;align-items:center;flex-wrap:wrap;gap:7px 12px;margin-bottom:10px}
  .service-header small {color:var(--muted)}
  form {display:grid;gap:8px;justify-items:start}
  form label {display:grid;gap:4px;width:min(100%,330px);font-size:13px}
  form input {min-width:0;border:1px solid var(--border);border-radius:7px;background:var(--card);color:var(--ink);padding:5px 8px;font:inherit}
</style>
