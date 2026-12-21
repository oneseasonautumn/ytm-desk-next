<script module lang="ts">
  export type DesktopPreferences = {
    closeToTray:boolean;notifications:boolean;notifyFocused:boolean;playOnStart:boolean;
    startMinimized:boolean;systemTitlebar:boolean;zoom:number;offlineMode?:boolean;
  };
  export type DesktopStatus = {preferences:DesktopPreferences;autostart:boolean;customIcon:boolean};
</script>

<script lang="ts">
  import { ChevronRight, Keyboard } from '@lucide/svelte';
  import { languages, type Locale, type Translate } from '../i18n';
  let { desktop, busy, locale, changeLocale, translate:t, restoreQueue, setRestore, history, setHistory, shortcuts, account, update, offlineMode = false, setOfflineMode }: {
    desktop?:DesktopStatus;busy:boolean;locale:Locale;changeLocale:(locale:Locale)=>void;translate:Translate;
    restoreQueue:boolean;setRestore:(value:boolean)=>void;history:boolean;setHistory:(value:boolean)=>void;
    shortcuts:()=>void;account:()=>void;update:(preferences?:Partial<DesktopPreferences>,autostart?:boolean)=>Promise<void>;
    offlineMode?:boolean;setOfflineMode?:(enabled:boolean)=>Promise<void>|void;
  }=$props();
  const fields = [
    ['closeToTray','关闭窗口时缩到系统托盘','关闭窗口后继续播放，可从托盘重新打开或退出。'],
    ['notifications','切歌通知','切换歌曲时在 Windows 通知区域显示歌名和歌手。'],
    ['notifyFocused','前台也显示切歌通知','窗口在前台时照常提示。'],
    ['playOnStart','启动后自动继续播放','从上次保存的位置自动播放。'],
  ] as const;
  let syncAccountHistory = $state(
    typeof localStorage !== 'undefined' ? localStorage.getItem('ytm-sync-account-history') !== '0' : true
  );
  function toggleSyncAccountHistory(checked: boolean) {
    syncAccountHistory = checked;
    try {
      localStorage.setItem('ytm-sync-account-history', checked ? '1' : '0');
    } catch {}
    window.dispatchEvent(new CustomEvent('ytm-sync-account-history-changed', { detail: checked }));
  }
</script>

<button class="setting-row" onclick={shortcuts}><span><strong>{t('查看快捷键')}</strong><small>Ctrl + H</small></span><Keyboard size={20}/></button>
<h3 class="settings-group-title">{t('语言与账号')}</h3>
<label class="setting-row"><span><strong>{t('界面语言')}</strong><small>{t('切换设置和主要导航的语言。')}</small></span>
  <select value={locale} onchange={e=>changeLocale(e.currentTarget.value as Locale)}>
    {#each languages as [key,name] (key)}<option value={key}>{name}</option>{/each}
  </select>
</label>
<button class="setting-row" onclick={account}><span><strong>{t('YouTube Music 账号')}</strong><small>{t('登录和同步歌单。')}</small></span><ChevronRight size={19}/></button>
{#if setOfflineMode}
  <label class="setting-row"><span><strong>{t('离线模式')}</strong><small>{t('开启后仅使用本地已下载曲库、缓存封面与本地歌词，暂停所有网络请求。')}</small></span>
    <input type="checkbox" role="switch" checked={offlineMode} disabled={busy} onchange={e=>void setOfflineMode(e.currentTarget.checked)}/></label>
{/if}
<h3 class="settings-group-title">{t('活动记录')}</h3>
<label class="setting-row"><span><strong>{t('保存本机播放记录')}</strong><small>{t('用于最近播放、回顾和智能下载。')}</small></span>
  <input type="checkbox" role="switch" checked={history} onchange={e=>setHistory(e.currentTarget.checked)}/></label>
<label class="setting-row"><span><strong>{t('同步播放记录到 YouTube 账号')}</strong><small>{t('单曲播放满 15 秒后上报到 YouTube 观看历史，计入官方年度 Recap 与推荐（需登录账号）。')}</small></span>
  <input type="checkbox" role="switch" checked={syncAccountHistory} onchange={e=>toggleSyncAccountHistory(e.currentTarget.checked)}/></label>
<h3 class="settings-group-title">{t('系统')}</h3>
{#each fields as [key,label,description] (key)}
  {#if key === 'playOnStart'}
    <label class="setting-row"><span><strong>{t('启动时恢复上次播放')}</strong><small>{t('恢复队列、歌曲和播放进度。')}</small></span>
      <input type="checkbox" role="switch" checked={restoreQueue} disabled={busy} onchange={e=>setRestore(e.currentTarget.checked)}/></label>
  {/if}
  {#if key !== 'notifyFocused' || desktop?.preferences.notifications}
    <label class="setting-row"><span><strong>{t(label)}</strong><small>{t(description)}</small></span>
      <input type="checkbox" role="switch" checked={desktop?.preferences[key] ?? false} disabled={!desktop || busy || (key==='playOnStart' && !restoreQueue)}
        onchange={e=>update({[key]:e.currentTarget.checked})}/></label>
  {/if}
{/each}
<label class="setting-row"><span><strong>{t('开机自动启动')}</strong><small>{t('登录 Windows 后启动此副本。')}</small></span>
  <input type="checkbox" role="switch" checked={desktop?.autostart ?? false} disabled={!desktop || busy} onchange={e=>update(undefined,e.currentTarget.checked)}/></label>
{#if desktop?.autostart}
  <label class="setting-row"><span><strong>{t('开机启动时最小化')}</strong></span>
    <input type="checkbox" role="switch" checked={desktop.preferences.startMinimized} disabled={busy} onchange={e=>update({startMinimized:e.currentTarget.checked})}/></label>
{/if}
<label class="setting-row"><span><strong>{t('使用原生系统标题栏')}</strong><small>{t('关闭后使用 Next 的窗口控件。')}</small></span>
  <input type="checkbox" role="switch" checked={desktop?.preferences.systemTitlebar ?? true} disabled={!desktop || busy} onchange={e=>update({systemTitlebar:e.currentTarget.checked})}/></label>
