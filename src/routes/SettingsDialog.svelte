<script lang="ts">
  import { AudioLines, Database, Gamepad2, History, Info, Keyboard, MonitorSmartphone, Palette, Search, Settings, X } from '@lucide/svelte';
  import { onMount, tick, type Snippet } from 'svelte';
  import type { Translate } from '../i18n';

  const sections = [
    {id:'general', title:'一般', icon:Settings, detail:'管理账号、启动行为和本机播放记录。', options:['Google YouTube Music 登录 账号','界面语言','启动时恢复上次播放','切歌通知','使用原生系统标题栏','开机自动启动','关闭窗口时缩到系统托盘']},
    {id:'appearance', title:'外观风格', icon:Palette, detail:'调整主题、字体和播放器外观。', options:['明暗模式','背景色调','封面自动取色','界面缩放','应用图标','字体','剧院模式时钟','外观预览','主题 配色']},
    {id:'playback', title:'播放设置', icon:AudioLines, detail:'调整播放引擎、队列、均衡器和歌词。', options:['音频引擎 Windows libmpv 串流','均衡器 EQ 预设 音量 增益 平衡','电台自动续播 相似歌曲','歌词来源 顺序 优先 逐字 译文 罗马音 LRCLIB YouTube Music','队列 去重 随机播放']},
    {id:'shortcuts', title:'全局快捷键', icon:Keyboard, detail:'在 Windows 后台控制播放，或查看窗口内快捷键。', options:['键盘 Ctrl+H 快转 倒转 快进 后退 播放 暂停 下一首 上一首 PageUp PageDown 随机播放 循环模式 重新指派 搜索 F11 剧院模式']},
    {id:'discord', title:'Discord', icon:Gamepad2, detail:'自订 Discord Rich Presence 状态卡外观。', options:['Discord Rich Presence 歌曲状态 暂停 隐藏详细信息 进度条 封面 徽章 超链接 按钮 成员名单 预览']},
    {id:'history', title:'记录', icon:History, detail:'查看收听统计和同步设置。', options:['历史 听歌统计 回顾 ListenBrainz Last.fm 同步']},
    {id:'devices', title:'设备', icon:MonitorSmartphone, detail:'透过手机控制桌面播放器。', options:['配对手机 音乐不中断 设备 遥控 Wi-Fi 连接']},
    {id:'storage', title:'数据与存储空间', icon:Database, detail:'网络传输与本机缓存档案管理。', options:['HTTP HTTPS Proxy 代理 智能下载 离线 保存 存储 缓存 音频缓存 网页缓存 歌词缓存 添加本地音乐']},
    {id:'about', title:'关于', icon:Info, detail:'版本资讯、问题回报与更新日志。', options:['版本 诊断 导出 txt 报告 更新日志 WebView2 关于']},
  ] as const;
  type Section = typeof sections[number];
  let { onclose, initialSection = 'general', content, translate:t }: {
    onclose:()=>void; initialSection?:Section['id']; content:Snippet<[Section['id'],(id:Section['id'])=>void]>;translate:Translate;
  } = $props();
  let active = $state<Section['id']>('general');
  let term = $state('');
  let dialog:HTMLDialogElement;
  let search:HTMLInputElement;
  let body:HTMLDivElement;
  const section = $derived(sections.find(item => item.id===active) ?? sections[0]);
  const query = $derived(term.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean));
  const results = $derived(sections.filter(item => query.every(word =>
    [...[item.title,item.detail,...item.options].map(t),...item.options].join(' ').toLocaleLowerCase().includes(word))));

  onMount(() => {
    const previous = document.activeElement;
    active = initialSection;
    dialog.showModal();
    return () => {
      if (dialog.open) dialog.close();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    };
  });

  function select(id:Section['id']) {
    active=id;
    term='';
    void tick().then(() => { body?.scrollTo({top:0}); });
  }
  function shortcut(event:KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing) return;
    if (event.key === 'Escape' && event.target === search && term.trim()) {
      event.preventDefault();
      term = '';
      return;
    }
    if ((event.ctrlKey||event.metaKey) && event.key.toLowerCase()==='h') {
      event.preventDefault();
      select('shortcuts');
    } else if (event.key==='/' && !(event.target instanceof HTMLElement && event.target.closest('input,textarea,select,[contenteditable]'))) {
      event.preventDefault();
      search.focus();
    } else if (event.key==='Enter' && event.target===search && term.trim() && results.length) {
      event.preventDefault();
      select(results[0].id);
    }
  }
  function dismiss(nativeEvent:Event) { nativeEvent.preventDefault(); onclose(); }
  function backdrop(event:PointerEvent) {
    if (event.target!==dialog) return;
    const bounds=dialog.getBoundingClientRect();
    if (event.clientX<bounds.left||event.clientX>bounds.right||event.clientY<bounds.top||event.clientY>bounds.bottom) onclose();
  }
</script>

<dialog class="settings-dialog" class:appearance-wide={(active==='appearance'||active==='discord')&&!term.trim()} bind:this={dialog} aria-labelledby="settings-title" oncancel={dismiss}
  onkeydown={shortcut} onpointerdown={backdrop}>
  <div class="settings-shell">
    <aside class="settings-nav">
      <h1 id="settings-title"><Settings size={20}/> {t('设置')}</h1>
      <label class="settings-search">
        <Search size={17}/>
        <input bind:this={search} bind:value={term} placeholder={t('搜索设置')} aria-label={t('搜索设置')} type="search" />
        {#if !term}<kbd>/</kbd>{/if}
      </label>
      <nav aria-label={t('设置分类')}>
        {#each sections as item (item.id)}
          {@const Icon = item.icon}
          <button aria-current={!term.trim() && active===item.id ? 'page' : undefined} onclick={() => select(item.id)}>
            <Icon size={17}/><span>{t(item.title)}</span>
          </button>
        {/each}
      </nav>
    </aside>
    <section class="settings-main" aria-labelledby="settings-section-title">
      <header>
        <div><h2 id="settings-section-title">{t(term.trim() ? '搜索设置' : section.title)}</h2>
          {#if !term.trim()}<p>{t(section.detail)}</p>{/if}
        </div>
        <button class="icon" aria-label={t('关闭设置')} title={t('关闭设置')} onclick={onclose}><X size={20}/></button>
      </header>
      <div class="settings-body" bind:this={body}>
        {#if term.trim()}
          <div class="settings-matches">
            {#each results as item (item.id)}
              {@const Icon = item.icon}
              <button class="setting-row" onclick={() => select(item.id)}><span><strong>{t(item.title)}</strong><small>{t(item.detail)}</small></span><Icon size={17}/></button>
            {:else}<p role="status">{t('没有找到匹配的设置。')}</p>{/each}
          </div>
        {:else}
          {#key active}
            <div class="settings-pane">
              {@render content(active,select)}
            </div>
          {/key}
        {/if}
      </div>
    </section>
  </div>
</dialog>

<style>
  .settings-dialog{width:min(900px,calc(100vw - 48px));height:min(680px,calc(100dvh - 52px));max-width:none;max-height:none;
    padding:0;border:1px solid var(--border);border-radius:var(--corner,22px);overflow:hidden;background:var(--card);color:var(--ink);
    box-shadow:0 24px 80px #0008;margin:auto;transition:width .24s cubic-bezier(.22,1,.36,1)}
  .settings-dialog[open]{animation:settings-pop .22s cubic-bezier(.22,1,.36,1)}
  .settings-dialog::backdrop{background:#080810a8;animation:settings-backdrop .18s ease}
  .settings-dialog.appearance-wide{width:min(1110px,calc(100vw - 28px))}
  .settings-shell{height:100%;display:grid;grid-template-columns:minmax(176px,220px) minmax(0,1fr)}
  .settings-nav{min-height:0;overflow-y:auto;padding:20px 13px;background:var(--surface);border-right:1px solid var(--border)}
  h1{margin:0 0 18px 7px;display:flex;align-items:center;gap:8px;font-size:21px}
  .settings-search{background:var(--card);padding:0 8px;min-height:37px;border:1px solid var(--border);border-radius:10px;
    display:flex;align-items:center;gap:7px;margin-bottom:12px;color:var(--muted);transition:border-color .16s ease,background-color .16s ease}
  .settings-search input{width:100%;min-width:0;background:transparent;border:0;color:var(--ink);outline:none;font:inherit}
  .settings-search:focus-within{border-color:var(--accent)}
  kbd{border:1px solid var(--border);font-size:11px;border-radius:4px;padding:1px 4px}
  nav{display:grid;gap:4px}
  nav button{color:var(--muted);display:flex;align-items:center;gap:9px;text-align:left;width:100%;min-height:40px;border-radius:11px;padding:8px 9px;
    transition:transform .16s cubic-bezier(.22,1,.36,1),background-color .16s ease,color .16s ease}
  nav button:hover{background:var(--hover);color:var(--ink)}
  nav button:active{transform:scale(.97)}
  nav button :global(svg){flex:none}
  nav button[aria-current]{background:var(--selected);color:var(--accent);font-weight:650}
  .settings-main{min-width:0;min-height:0;display:grid;grid-template-rows:auto minmax(0,1fr)}
  header{height:auto;padding:16px 19px;display:flex;gap:10px;justify-content:space-between;align-items:flex-start;border-bottom:1px solid var(--border)}
  h2{font-size:18px;margin:0}
  header p{color:var(--muted);font-size:13px;margin:3px 0 0}
  .settings-body{overflow:auto;padding:17px 19px 24px}
  .settings-pane{animation:settings-pane-in .2s cubic-bezier(.22,1,.36,1)}
  .settings-matches{display:grid;gap:7px}
  @keyframes settings-pop{from{opacity:0;transform:scale(.96) translateY(8px)}to{opacity:1;transform:scale(1) translateY(0)}}
  @keyframes settings-backdrop{from{opacity:0}to{opacity:1}}
  @keyframes settings-pane-in{from{opacity:0;transform:translateY(6px)}to{opacity:1;transform:translateY(0)}}
  @media(prefers-reduced-motion:reduce){
    .settings-dialog,.settings-dialog[open],.settings-dialog::backdrop,.settings-pane,nav button,.settings-search{animation:none;transition:none}
  }
  @media(max-width:760px){
    .settings-dialog{width:calc(100vw - 24px);height:calc(100dvh - 28px)}
    .settings-shell{grid-template-columns:162px minmax(0,1fr)}
    .settings-nav{padding:16px 9px}
    header,.settings-body{padding-inline:13px}
  }
</style>
