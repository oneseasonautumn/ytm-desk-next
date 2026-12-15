<script lang="ts">
  import { ArrowDownToLine, Keyboard, RefreshCw, RotateCcw } from '@lucide/svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import ThemePicker from '../ThemePicker.svelte';
  import Artwork from '../Artwork.svelte';
  import type { Cover } from '../artwork';
  import { appearanceDefaults, fontFamily, type Appearance } from '../appearance';
  import type { Translate } from '../i18n';

  type KbBackendInfo = { id: string; name: string; connected: boolean; status: string; devices: string[]; detail: string; battery: number | null };
  type KbRgbStatus = { connected: boolean; rhythmCapable: boolean; summary: string; backends: KbBackendInfo[] };
  type KbRgbApplyResult = { hex: string; applied: string[]; summary: string };

  type Font = {id:string;name:string};
  let {theme,changeTheme,appearance,change,translate:t,zoom,changeZoom,customIcon,changeIcon,desktopBusy,
    localFonts,importFonts,deleteFont,item,wallpaperReady}: {
    theme:string;changeTheme:(id:string)=>void;appearance:Appearance;change:(value:Appearance)=>void;translate:Translate;
    zoom:number;changeZoom:(next:number)=>void;customIcon:boolean;changeIcon:(reset:boolean)=>void;desktopBusy:boolean;
    localFonts:Font[];importFonts:(files:FileList)=>void;deleteFont:(id:string)=>void;
    item?:Cover|null;wallpaperReady:boolean;
  }=$props();
  const swatches=['#a3efd8','#499cf2','#b795f8','#e95789','#f5a578','#91c771'];
  const fonts=[['bodyFont','bodyFontName','界面字体'],['headingFont','headingFontName','标题字体']] as const;
  const toggles=[
    ['classicPlayer','经典播放页','封面居中，歌名和歌手留在播放栏。'],
    ['coverLyric','封面下方显示当前歌词','在播放页封面下显示当前同步歌词。'],
    ['coverLyricRomanized','封面歌词优先显示罗马音','当前行有罗马音时优先显示。'],
    ['expandOnPlay','点歌时展开播放页','播放歌曲、专辑或歌单时自动进入正在播放。'],
    ['emptyClick','点击播放器空白切换播放页','点击播放栏空白展开，点击封面周围空白收起。'],
    ['tabbedPlayer','播放页内切换歌词与队列','关闭后，从底部按钮打开独立侧栏。'],
    ['theaterClock','剧院模式时钟','进入全屏剧院时显示本机时间。'],
    ['ambientGlow','氛围灯效（AmbiLight）','在专辑封面与播放栏周围投射跟随封面的动态光晕。'],
    ['performanceMode','高性能模式','关闭氛围灯、毛玻璃模糊、动态背景、阴影与动画，降低 GPU/CPU 占用。'],
  ] as const;
  let preview=$state<'home'|'player'>('home');
  let fontPicker:HTMLInputElement;
  const previewItem = $derived(item ?? { id: 'preview', cover: 'https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg' });

  let kbEnabled = $state(typeof localStorage !== 'undefined' && localStorage.getItem('ytm-kb-rgb') === '1');
  let kbRhythm = $state(typeof localStorage !== 'undefined' && localStorage.getItem('ytm-kb-rhythm') === '1');
  let kbRhythmStyle = $state(typeof localStorage !== 'undefined' ? (localStorage.getItem('ytm-kb-rhythm-style') || 'cover_pulse') : 'cover_pulse');
  let kbProvider = $state(typeof localStorage !== 'undefined' ? (localStorage.getItem('ytm-kb-provider') === 'bycombo' ? 'auto' : (localStorage.getItem('ytm-kb-provider') || 'auto')) : 'auto');
  let kbOpenRgbAddr = $state(typeof localStorage !== 'undefined' ? (localStorage.getItem('ytm-kb-openrgb-addr') || '127.0.0.1:6742') : '127.0.0.1:6742');
  let kbStatus = $state<KbRgbStatus | null>(null);
  let kbBusy = $state(false);
  let kbNotice = $state('');
  const kbTestColors = [
    { name: '红', hex: '#FF2D2D', rgb: [255, 45, 45] },
    { name: '黄', hex: '#FFD000', rgb: [255, 208, 0] },
    { name: '绿', hex: '#00E676', rgb: [0, 230, 118] },
    { name: '青', hex: '#00E5FF', rgb: [0, 229, 255] },
    { name: '蓝', hex: '#2979FF', rgb: [41, 121, 255] },
    { name: '紫', hex: '#D500F9', rgb: [213, 0, 249] },
    { name: '白', hex: '#FFFFFF', rgb: [255, 255, 255] },
  ] as const;

  async function refreshKbRgb() {
    if (!isTauri()) return;
    kbBusy = true;
    try {
      kbStatus = await invoke<KbRgbStatus>('keyboard_rgb_status', {
        provider: kbProvider,
        openrgbAddr: kbOpenRgbAddr,
      });
    } catch (e) {
      kbNotice = String(e);
    } finally {
      kbBusy = false;
    }
  }

  function toggleKbRgb(next: boolean) {
    kbEnabled = next;
    try {
      localStorage.setItem('ytm-kb-rgb', next ? '1' : '0');
      localStorage.removeItem('ytm-kg98-rgb');
    } catch {}
    window.dispatchEvent(new CustomEvent('ytm-kb-rgb-toggle', { detail: next }));
    if (next) void refreshKbRgb();
  }

  function changeKbProvider(next: string) {
    kbProvider = next;
    try { localStorage.setItem('ytm-kb-provider', next); } catch {}
    window.dispatchEvent(new CustomEvent('ytm-kb-rhythm-change'));
    void refreshKbRgb();
  }

  function toggleKbRhythm(next: boolean) {
    kbRhythm = next;
    try { localStorage.setItem('ytm-kb-rhythm', next ? '1' : '0'); } catch {}
    window.dispatchEvent(new CustomEvent('ytm-kb-rhythm-change'));
  }

  function changeKbRhythmStyle(next: string) {
    kbRhythmStyle = next;
    try { localStorage.setItem('ytm-kb-rhythm-style', next); } catch {}
    window.dispatchEvent(new CustomEvent('ytm-kb-rhythm-change'));
  }

  function changeKbOpenRgbAddr(next: string) {
    kbOpenRgbAddr = next;
    try { localStorage.setItem('ytm-kb-openrgb-addr', next.trim() || '127.0.0.1:6742'); } catch {}
  }

  async function testKbColor(r: number, g: number, b: number, label: string) {
    if (!isTauri() || kbBusy) return;
    kbBusy = true;
    kbNotice = t(`正在向键盘下发「${t(label)}」...`);
    try {
      const res = await invoke<KbRgbApplyResult>('keyboard_rgb_set_color', {
        r,
        g,
        b,
        provider: kbProvider,
        openrgbAddr: kbOpenRgbAddr,
      });
      kbNotice = t(res.summary);
      void refreshKbRgb();
    } catch (e) {
      kbNotice = t(String(e));
    } finally {
      kbBusy = false;
    }
  }

  $effect(() => {
    if (isTauri()) void refreshKbRgb();
  });

  function reset() { change({...appearanceDefaults}); if (zoom!==100) changeZoom(100); }
</script>

<div class="appearance-layout">
  <div class="appearance-controls">
    <h3 class="settings-group-title">{t('主题')}</h3>
    <ThemePicker selected={theme} change={changeTheme} translate={t}/>
    <label class="setting-row"><strong>{t('明暗模式')}</strong>
      <select value={appearance.mode} onchange={e=>change({...appearance,mode:e.currentTarget.value as Appearance['mode']})}>
        <option value="theme">{t('跟随主题')}</option><option value="system">{t('跟随系统')}</option><option value="light">{t('浅色')}</option><option value="dark">{t('深色')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('Pure Black 纯黑 OLED')}</strong><small>{t('深色模式下将背景与表面强制设为纯黑。')}</small></span>
      <input type="checkbox" role="switch" checked={appearance.pureBlack} onchange={e=>change({...appearance,pureBlack:e.currentTarget.checked})}/></label>
    <h3 class="settings-group-title">{t('颜色')}</h3>
    <div class="setting-row color-row"><strong>{t('主色')}</strong>
      <div class="swatches">
        {#each swatches as color (color)}<button class="swatch" style:background={color} aria-label={`${t('主色')} ${color}`} aria-pressed={appearance.accent===color} onclick={()=>change({...appearance,accent:color})}></button>{/each}
        <input type="color" aria-label={t('自定义主色')} value={appearance.accent || '#a3efd8'} oninput={e=>change({...appearance,accent:e.currentTarget.value})}/>
        <button class="icon" aria-label={t('恢复主题颜色')} title={t('恢复主题颜色')} disabled={!appearance.accent} onclick={()=>change({...appearance,accent:''})}><RotateCcw size={15}/></button>
      </div>
    </div>
    <div class="setting-row color-row">
      <label for="background-tint"><strong>{t('背景色调')}</strong><small>{appearance.hue ?? t('跟随主题')}</small></label>
      <input id="background-tint" class="tint" type="range" min="0" max="360" value={appearance.hue ?? 180} oninput={e=>change({...appearance,hue:e.currentTarget.valueAsNumber})}/>
      <button class="icon" aria-label={t('重置背景色调')} disabled={appearance.hue===null} onclick={()=>change({...appearance,hue:null})}><RotateCcw size={15}/></button>
    </div>
    <label class="setting-row"><span><strong>{t('封面自动取色')}</strong><small>{t('根据当前歌曲封面选择主色。')}</small></span>
      <input type="checkbox" role="switch" checked={appearance.artworkAccent} onchange={e=>change({...appearance,artworkAccent:e.currentTarget.checked})}/></label>
    <label class="setting-row"><span><strong>{t('使用壁纸调色')}</strong><small>{wallpaperReady ? t('已读取壁纸调色文件。') : t('可读取 Matugen、wallust 或 pywal 生成的色板。')}</small></span>
      <input type="checkbox" role="switch" checked={appearance.wallpaper} onchange={e=>change({...appearance,wallpaper:e.currentTarget.checked})}/></label>
    {#if appearance.wallpaper && !wallpaperReady}<p class="settings-message">{t('色板路径')} <code>%APPDATA%\YTM Desk Next\matugen.css</code></p>{/if}

    <h3 class="settings-group-title">{t('界面')}</h3>
    <div class="setting-row color-row"><label for="next-corner"><strong>{t('圆角')}</strong><small>{appearance.radius ?? t('跟随主题')}</small></label>
      <input id="next-corner" type="range" min="0" max="30" value={appearance.radius ?? 19} oninput={e=>change({...appearance,radius:e.currentTarget.valueAsNumber})}/>
      <button class="icon" aria-label={t('重置圆角')} disabled={appearance.radius===null} onclick={()=>change({...appearance,radius:null})}><RotateCcw size={15}/></button>
    </div>
    <div class="setting-row"><strong>{t('界面缩放')}</strong><div class="inline">
      <button class="pill" aria-label={t('缩小界面')} disabled={desktopBusy || zoom<=75} onclick={()=>changeZoom(zoom-5)}>−</button>
      <button class="pill" title={t('重置缩放')} disabled={desktopBusy || zoom===100} onclick={()=>changeZoom(100)}>{zoom}%</button>
      <button class="pill" aria-label={t('放大界面')} disabled={desktopBusy || zoom>=135} onclick={()=>changeZoom(zoom+5)}>+</button>
    </div></div>
    <div class="setting-row"><span><strong>{t('应用图标')}</strong><small>{t('替换窗口、任务栏和托盘图标。')}</small></span><div class="inline">
        <button class="pill" disabled={desktopBusy} onclick={()=>changeIcon(false)}>{t('选择 PNG')}</button>
      <button class="pill" disabled={desktopBusy || !customIcon} onclick={()=>changeIcon(true)}>{t('重置')}</button>
    </div></div>
    <label class="setting-row"><span><strong>{t('模糊专辑和歌单标题背景')}</strong></span>
      <input type="checkbox" role="switch" checked={appearance.blurPlaylist} onchange={e=>change({...appearance,blurPlaylist:e.currentTarget.checked})}/></label>
    <label class="setting-row"><span><strong>{t('显示返回当前歌曲按钮')}</strong><small>{t('当前歌曲滚出列表后可一键回到该曲。')}</small></span>
      <input type="checkbox" role="switch" checked={appearance.jumpToPlaying} onchange={e=>change({...appearance,jumpToPlaying:e.currentTarget.checked})}/></label>

    <h3 class="settings-group-title">{t('字体')}</h3>
    {#each fonts as [field,name,label] (field)}
      <label class="setting-row"><strong>{t(label)}</strong>
        <select value={appearance[field]} onchange={e=>change({...appearance,[field]:e.currentTarget.value})}>
          <option value="system">{t('系统默认')}</option>
          <option value="pingfang">{t('思源黑体 / 苹方')}</option>
          <option value="rounded">{t('圆润字体 (幼圆)')}</option>
          <option value="songti">{t('典雅宋体 / 明朝')}</option>
          <option value="kaiti">{t('手写楷体')}</option>
          <option value="serif">{t('Georgia 衬线')}</option>
          <option value="magazine">{t('杂志衬线 (Times / Playfair)')}</option>
          <option value="mono">{t('等宽终端 (Cascadia / Consolas)')}</option>
          <option value="sans">{t('Arial 无衬线')}</option>
          {#each localFonts as font (font.id)}<option value={font.id}>{font.name}</option>{/each}<option value="custom">{t('输入字体名称')}</option>
        </select>
      </label>
      {#if appearance[field]==='custom'}<label class="setting-row"><strong>{t('字体名称')}</strong>
        <input type="text" maxlength="100" value={appearance[name]} oninput={e=>change({...appearance,[name]:e.currentTarget.value})}/></label>{/if}
    {/each}
    <div class="setting-row"><span><strong>{t('导入字体文件')}</strong><small>TTF · OTF · WOFF · WOFF2</small></span>
      <button class="pill" onclick={()=>fontPicker.click()}><ArrowDownToLine size={15}/> {t('选择文件')}</button>
      <input hidden type="file" multiple accept=".ttf,.otf,.woff,.woff2" bind:this={fontPicker}
        onchange={e=>{if(e.currentTarget.files) importFonts(e.currentTarget.files); e.currentTarget.value='';}}/>
    </div>
    {#each localFonts as font (font.id)}<div class="setting-row"><span style:font-family={fontFamily(font.id,'')}>{font.name}</span>
      <button class="pill" onclick={()=>deleteFont(font.id)}>{t('移除字体')}</button></div>{/each}

    <h3 class="settings-group-title">{t('播放器外观')}</h3>
    {#each toggles as [key,label,hint] (key)}
      {#if key!=='coverLyricRomanized' || appearance.coverLyric}
        <label class="setting-row"><span><strong>{t(label)}</strong><small>{t(hint)}</small></span>
          <input type="checkbox" role="switch" checked={appearance[key]} onchange={e=>change({...appearance,[key]:e.currentTarget.checked})}/></label>
      {/if}
    {/each}
    <label class="setting-row"><span><strong>{t('动态封面背景')}</strong><small>{t('用正在播放歌曲的封面为播放器配色。')}</small></span>
      <select value={appearance.coverBackground} onchange={e=>change({...appearance,coverBackground:e.currentTarget.value as Appearance['coverBackground']})}>
        <option value="theme">{t('跟随主题')}</option><option value="on">{t('开启')}</option><option value="off">{t('关闭')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('播放器背景样式')}</strong><small>{t('设置播放页的背景渲染方式。')}</small></span>
      <select value={appearance.playerBackground} onchange={e=>change({...appearance,playerBackground:e.currentTarget.value as Appearance['playerBackground']})}>
        <option value="default">{t('默认')}</option><option value="gradient">{t('封面渐变')}</option><option value="blur">{t('封面模糊')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('底部播放栏样式')}</strong><small>{t('独立控制底部迷你播放栏的背景材质。')}</small></span>
      <select value={appearance.miniPlayerStyle} onchange={e=>change({...appearance,miniPlayerStyle:e.currentTarget.value as Appearance['miniPlayerStyle']})}>
        <option value="default">{t('默认')}</option><option value="transparent">{t('透明')}</option><option value="blur">{t('毛玻璃模糊')}</option><option value="gradient">{t('渐变')}</option><option value="pure-black">{t('纯黑')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('进度条样式')}</strong><small>{t('切换标准、波浪动态或极简细条进度条。')}</small></span>
      <select value={appearance.sliderStyle} onchange={e=>change({...appearance,sliderStyle:e.currentTarget.value as Appearance['sliderStyle']})}>
        <option value="default">{t('默认')}</option><option value="wavy">{t('波浪动态')}</option><option value="slim">{t('极简细条')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('播放按钮配色')}</strong><small>{t('调整播放控制按钮的高亮风格。')}</small></span>
      <select value={appearance.playerButtonsStyle} onchange={e=>change({...appearance,playerButtonsStyle:e.currentTarget.value as Appearance['playerButtonsStyle']})}>
        <option value="default">{t('默认')}</option><option value="primary">{t('主色高亮')}</option><option value="tertiary">{t('柔和强调')}</option>
      </select>
    </label>
    <label class="setting-row"><span><strong>{t('歌词动画效果')}</strong><small>{t('选择当前播放歌词行的高亮过渡动画。')}</small></span>
      <select value={appearance.lyricsAnimation} onchange={e=>change({...appearance,lyricsAnimation:e.currentTarget.value as Appearance['lyricsAnimation']})}>
        <option value="none">{t('无动画')}</option><option value="fade">{t('淡入淡出')}</option><option value="glow">{t('发光高亮')}</option><option value="slide">{t('滑入放大')}</option><option value="karaoke">{t('卡拉 OK')}</option><option value="apple">{t('Apple 风格')}</option>
      </select>
    </label>
    {#if appearance.theaterClock}
      <label class="setting-row"><strong>{t('时钟位置')}</strong><select value={appearance.clockSide} onchange={e=>change({...appearance,clockSide:e.currentTarget.value as Appearance['clockSide']})}>
        <option value="left">{t('左侧')}</option><option value="right">{t('右侧')}</option></select></label>
      <label class="setting-row"><strong>{t('时钟格式')}</strong><select value={appearance.clockFormat} onchange={e=>change({...appearance,clockFormat:e.currentTarget.value as Appearance['clockFormat']})}>
        <option value="system">{t('跟随系统')}</option><option value="12">12 h</option><option value="24">24 h</option></select></label>
    {/if}

    {#if isTauri()}
      <h3 class="settings-group-title"><Keyboard size={15}/> {t('键盘联动')}</h3>
      <div class="setting-row kb-status-row">
        <span>
          <strong>{kbStatus?.connected ? t('已连接可控键盘') : t('等待键盘服务就绪')}</strong>
          <small>{kbStatus ? t(kbStatus.summary) : t('支持 OpenRGB（罗技/海盗船/ROG/微星/Keychron/Wooting 等）、雷蛇雷云与赛睿 GG。')}</small>
        </span>
        <button class="pill" disabled={kbBusy} onclick={refreshKbRgb}><RefreshCw size={13}/> {t('刷新')}</button>
      </div>
      {#if kbStatus?.backends?.length}
        <div class="kb-backends">
          {#each kbStatus.backends as b}
            <div class="kb-chip" class:ready={b.connected} title={t(b.detail)}>
              <i class="kb-dot"></i>
              <span>{t(b.name)}{#if b.devices.length} · {b.devices[0]}{/if}</span>
            </div>
          {/each}
        </div>
      {/if}
      <label class="setting-row">
        <span>
          <strong>{t('切歌自动同步专辑封面色')}</strong>
          <small>{t('切歌时自动提取高饱和专辑主色同步至键盘背光与灯带。')}</small>
        </span>
        <input type="checkbox" checked={kbEnabled} onchange={e => toggleKbRgb(e.currentTarget.checked)} />
      </label>
      <label class="setting-row">
        <span>
          <strong>{t('随音乐实时律动（22 FPS）')}</strong>
          <small>{t('基于系统 48 段实时频谱驱动 OpenRGB / 雷蛇 Chroma / 赛睿 GG 键盘与灯带律动。')}</small>
        </span>
        <input type="checkbox" checked={kbRhythm} onchange={e => toggleKbRhythm(e.currentTarget.checked)} />
      </label>
      {#if kbRhythm}
        <label class="setting-row">
          <span><strong>{t('律动灯效风格')}</strong><small>{t('选择键盘跟随音频频谱的动态效果。')}</small></span>
          <select value={kbRhythmStyle} onchange={e => changeKbRhythmStyle(e.currentTarget.value)}>
            <option value="cover_pulse">{t('封面色脉冲（随鼓点呼吸）')}</option>
            <option value="spectrum_wave">{t('全键频谱波浪（逐键跳动）')}</option>
            <option value="rainbow_beat">{t('霓虹节拍（频谱变色）')}</option>
          </select>
        </label>
      {/if}
      <label class="setting-row">
        <span>
          <strong>{t('联动协议 / 品牌引擎')}</strong>
          <small>{t('选择「自动探测」可同时兼容 OpenRGB、雷蛇雷云与赛睿 GG。')}</small>
        </span>
        <select value={kbProvider} onchange={e => changeKbProvider(e.currentTarget.value)}>
          <option value="auto">{t('自动探测全部主流品牌（推荐）')}</option>
          <option value="openrgb">{t('OpenRGB 通用（罗技 / 海盗船 / ROG / 微星 / Keychron / Wooting 等）')}</option>
          <option value="razer">{t('雷蛇 Razer Chroma（雷云 Synapse）')}</option>
          <option value="steelseries">{t('赛睿 SteelSeries GG（GameSense）')}</option>
        </select>
      </label>
      {#if kbProvider === 'auto' || kbProvider === 'openrgb'}
        <label class="setting-row">
          <span>
            <strong>{t('OpenRGB SDK 地址')}</strong>
            <small>{t('在 OpenRGB 中点击「SDK Server → Start Server」即可连接，默认 127.0.0.1:6742。')}</small>
          </span>
          <input
            type="text"
            value={kbOpenRgbAddr}
            placeholder="127.0.0.1:6742"
            onchange={e => { changeKbOpenRgbAddr(e.currentTarget.value); void refreshKbRgb(); }}
          />
        </label>
      {/if}
      <div class="setting-row color-row">
        <span><strong>{t('快速试色')}</strong><small>{t('点击色块立即向已连接键盘下发灯色测试联动效果。')}</small></span>
        <div class="swatches">
          {#each kbTestColors as c}
            <button
              type="button"
              class="swatch"
              style:background={c.hex}
              title={t(c.name)}
              disabled={kbBusy}
              onclick={() => testKbColor(c.rgb[0], c.rgb[1], c.rgb[2], c.name)}
            ></button>
          {/each}
          <button type="button" class="pill" disabled={kbBusy} onclick={() => { kbNotice = t('正在同步当前歌曲封面色...'); window.dispatchEvent(new CustomEvent('ytm-kb-rgb-sync-now')); }}>{t('同步当前封面')}</button>
        </div>
      </div>
      {#if kbNotice}
        <p class="settings-message">{kbNotice}</p>
      {/if}
    {/if}
  </div>

  <aside class="appearance-preview" aria-label={t('外观预览')}>
    <h3 class="settings-group-title">{t('外观预览')}</h3>
    <div class="preview-tabs" role="group" aria-label={t('外观预览')}>
      <button class="pill" aria-pressed={preview==='home'} onclick={()=>preview='home'}>{t('首页')}</button>
      <button class="pill" aria-pressed={preview==='player'} onclick={()=>preview='player'}>{t('正在播放')}</button>
    </div>
    <div class="mock" class:classic={appearance.classicPlayer} style:--preview-font={fontFamily(appearance.headingFont,appearance.headingFontName)}>
      <div class="mock-top"><strong>YTM Desk</strong>{#if preview==='player' && appearance.theaterClock}<time class:left={appearance.clockSide==='left'}>{appearance.clockFormat==='12'?'8:42 PM':'20:42'}</time>{/if}</div>
      {#if preview==='home'}
        <div class="mock-main"><nav><b>{t('首页')}</b><span>{t('搜索')}</span><span>{t('音乐库')}</span></nav>
          <div class="mock-feed"><strong>{t('最近播放')}</strong><div class="mock-cards"><div><Artwork item={previewItem}/></div><div></div><div></div></div></div></div>
      {:else}
        <div class="mock-now" class:cover-lit={appearance.coverBackground==='on'}>
          <div class="mock-cover"><Artwork item={previewItem}/></div>
          {#if !appearance.classicPlayer}
            {#if appearance.coverLyric}<span class="mock-lyric">{appearance.coverLyricRomanized?'Yoru no mukō e':t('穿过夜色')}</span>{/if}
            <strong>{t('正在播放')}</strong>
          {/if}
          {#if appearance.tabbedPlayer}<small>{t('歌词')} · {t('队列')}</small>{/if}
        </div>
      {/if}
      <div class="mock-player"><span></span><i></i><b aria-hidden="true">▶</b></div>
    </div>
    <p class="settings-message">{t('更改会即时应用到预览和主界面。')}</p>
    <button class="pill" disabled={desktopBusy} onclick={reset}><RotateCcw size={14}/> {t('恢复外观默认值')}</button>
  </aside>
</div>

<style>
  .appearance-layout{display:grid;grid-template-columns:minmax(0,1fr) minmax(160px,31%);align-items:start;gap:17px}
  .appearance-controls{min-width:0}
  .appearance-controls h3:first-child,.appearance-preview h3{margin-top:0}
  .appearance-preview{position:sticky;top:0;min-width:0;padding:12px;border:1px solid var(--border);border-radius:var(--corner);background:var(--surface)}
  .inline,.swatches,.preview-tabs{display:flex;align-items:center;flex-wrap:wrap;gap:5px}
  .preview-tabs{margin-bottom:8px}
  .setting-row input[type='text']{width:48%;background:var(--card);border:1px solid var(--border);border-radius:6px;padding:5px}
  .swatch{width:19px;height:19px;border-radius:50%;border:1px solid var(--border)}
  .swatch[aria-pressed='true']{outline:2px solid var(--ink);outline-offset:1px}
  .color-row{flex-wrap:wrap}
  .color-row input[type='range']{flex:1;min-width:60px}
  .tint{background:linear-gradient(90deg,#e76868,#e3d165,#74d272,#66d1d7,#756ce3,#dc6cdb,#e76868);border-radius:999px}
  .mock{background:var(--background);color:var(--ink);border:1px solid var(--border);overflow:hidden;border-radius:var(--corner);font-size:clamp(8px,.8vw,11px)}
  .mock-top,.mock-player{background:var(--surface);display:flex;gap:6px;align-items:center;padding:6px 8px}
  .mock-top strong,.mock-feed strong,.mock-now strong{font-family:var(--preview-font)}
  .mock-top time{margin-left:auto;color:var(--muted)}
  .mock-top time.left{margin-left:0;order:-1}
  .mock-main{display:grid;grid-template-columns:auto minmax(0,1fr);gap:5px;padding:5px}
  .mock-main nav{display:grid;align-content:start;gap:4px;padding:5px;background:var(--surface);border-radius:var(--card-corner);color:var(--muted)}
  .mock-main nav b{color:var(--accent)}
  .mock-feed{padding:4px}
  .mock-cards{display:grid;grid-template-columns:repeat(3,1fr);gap:3px;margin-top:5px}
  .mock-cards>div,.mock-cover{aspect-ratio:1;background:linear-gradient(145deg,var(--selected),var(--theme-glow));border-radius:var(--card-corner);overflow:hidden}
  .mock-player span{width:16px;height:16px;border-radius:4px;background:var(--selected)}
  .mock-player i{height:3px;flex:1;border-radius:3px;background:linear-gradient(90deg,var(--accent) 34%,var(--border) 34%)}
  .mock-player b{background:var(--accent);color:var(--on-accent);padding:2px 4px;border-radius:50%}
  .mock-now{display:grid;justify-items:center;gap:3px;padding:7px;background:var(--background)}
  .mock-now.cover-lit,.classic .mock-now{background:radial-gradient(ellipse at top,var(--theme-glow),var(--background))}
  .mock-cover{width:44px}.mock-lyric{color:var(--accent);font-size:.9em}
  .kb-backends{display:flex;flex-wrap:wrap;gap:6px;margin:-2px 0 8px}
  .kb-chip{display:inline-flex;align-items:center;gap:6px;padding:3px 9px;border-radius:999px;font-size:12px;border:1px solid var(--border);background:var(--surface);color:var(--muted)}
  .kb-chip.ready{border-color:color-mix(in srgb,var(--accent) 55%,var(--border));color:var(--ink)}
  .kb-dot{width:7px;height:7px;border-radius:50%;background:var(--muted);opacity:.5}
  .kb-chip.ready .kb-dot{background:#22c55e;opacity:1}
  @media(max-width:940px){.appearance-layout{display:flex;flex-direction:column;gap:12px}.appearance-preview{order:-1;position:static;width:100%;max-width:430px}.appearance-controls{width:100%}}
</style>
