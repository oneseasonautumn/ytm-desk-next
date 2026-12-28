<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { AudioLines, Check, Copy, FileDown, FolderOpen, RefreshCw } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  let {
    version,
    audioEngine,
    transport,
    playing,
    queueLength,
    restoreQueue,
    hotkeysEnabled,
    copyDiagnostics,
    exportDiagnostics,
    translate: t = (s: string) => s,
  }: {
    version: string;
    audioEngine: { engine: string; mpvAvailable: boolean } | null;
    transport: string;
    playing: boolean;
    queueLength: number;
    restoreQueue: boolean;
    hotkeysEnabled: boolean;
    copyDiagnostics: () => Promise<void>;
    exportDiagnostics: () => Promise<void>;
    translate?: Translate;
  } = $props();

  let copied = $state(false);
  let checkingUpdate = $state(false);
  let installingUpdate = $state(false);
  let includePreview = $state((() => {
    try { return localStorage.getItem('ytm-include-prerelease-updates') === '1'; } catch { return false; }
  })());
  let updateResult = $state<{
    currentVersion: string;
    latestVersion: string;
    hasUpdate: boolean;
    isPrerelease?: boolean;
    releaseUrl: string;
    downloadUrl?: string;
    notes: string;
  } | null>(null);
  let updateError = $state('');
  let updateInstallMsg = $state('');
  const ver = $derived(version || '1.1.7');

  function toggleIncludePreview(next: boolean) {
    includePreview = next;
    try { localStorage.setItem('ytm-include-prerelease-updates', next ? '1' : '0'); } catch {}
    window.dispatchEvent(new CustomEvent('ytm-update-channel-changed', { detail: next }));
    void handleCheckUpdate();
  }

  async function handleCheckUpdate() {
    checkingUpdate = true;
    updateError = '';
    updateInstallMsg = '';
    try {
      updateResult = await invoke('check_app_update', { includePrerelease: includePreview });
    } catch (e) {
      updateError = String(e);
    } finally {
      checkingUpdate = false;
    }
  }

  async function handleInstallUpdate() {
    const url = updateResult?.downloadUrl;
    if (!url || installingUpdate) return;
    installingUpdate = true;
    updateError = '';
    try {
      updateInstallMsg = await invoke<string>('download_and_install_update', { url });
    } catch (e) {
      updateError = String(e);
    } finally {
      installingUpdate = false;
    }
  }

  const releases = [
    {
      ver: '1.1.8',
      date: '28 Dec 2026',
      current: true,
      sections: [
        {
          title: '1.1.7 K 歌精密采点升级、新歌词/翻译源与每日自动验证',
          items: [
            'K 歌练唱室全面升级：新增实时升降调（-6 ~ +6 半音，屏幕音准条同步平移）、变速练唱、导唱旋律音、人声导唱混音、八度容错、麦克风延迟校准、实时颤音（Vibrato）检测、5 维 SVG 雷达图结算报告与 A-B 循环练唱。',
            '修复 K 歌结算评分切歌即刷掉的问题：结算弹窗改为独立冻结快照并支持随时回看「上次评分」。',
            '新增 AMLL TTML DB（精品逐字含人工翻译/罗马音）、酷狗 KRC（逐字解密解析）及 Bing / Edge 免费批量翻译兜底。',
            '新增每日自动验证 Better Lyrics（启动、跨零点与重连自动检查），并在歌词源设置页展示状态与开关。',
          ],
        },
      ],
    },
    {
      ver: '1.1.6',
      date: '21 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.6 离线与弱网强化、返回逻辑、间奏与日语罗马音根治',
          items: [
            '全面加强离线与弱网体验：本地优先零网络播放、离线封面/歌词预缓存、磁盘级歌单快照、整单批量离线下载与「仅看已离线」筛选、弱网自动降码率与流媒体自动重连。',
            '重构返回与快捷键逻辑：去重前进/后退历史栈、鼠标侧键与 Alt+方向键、Esc 分层关闭弹窗/沉浸模式。',
            '修复歌词间奏与日语罗马音：自动补全长前奏/中段间奏「♪ ♪ ♪」，新增康熙部首归一化与整首歌日语锁定，彻底解决日语歌误转中文拼音问题。',
            '补全 180+ 条 6 语种界面翻译，修复 localStorage 听歌统计配额溢出及多项并发竞态隐患。',
          ],
        },
      ],
    },
    {
      ver: '1.1.5',
      date: '15 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.5 沉浸模式、键盘 RGB 联动、Spotify 歌单导入与互联稳定性升级',
          items: [
            '新增主流键盘 RGB 音乐律动联动（OpenRGB / Razer Chroma / SteelSeries GG），支持封面呼吸、频谱波浪与霓虹节拍 22 FPS 实时同步。',
            '沉浸模式升级：支持副屏全屏展示、3.2 秒自动隐藏播放栏与悬浮组件、强化氛围灯与暗角可读性，修复逐字歌词黑边问题。',
            '歌词清洗升级：自动过滤开头歌名/歌手/词曲编曲制作信息，并将间奏/纯音乐空行统一替换为「♪ ♪ ♪」。',
            '跨平台歌单导入新增 Spotify 公开歌单支持，网易云 / QQ / Apple Music / Spotify 上限统一提升至 1000 首。',
            '全面优化 PC 与 Android 局域网互联稳定性（100s 请求超时、多脉冲 UDP 发现、端口变更自动重连与重发、收藏与歌词缓存同步），补全 6 种语言翻译与在线音质模式。',
          ],
        },
      ],
    },
    {
      ver: '1.1.4',
      date: '10 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.4 主题焕新与歌单同步：空气玻璃/象牙陶土双模式、自动歌单同步与一键加入账号歌单',
          items: [
            '双端新增「空气玻璃 · 浅色/深色」与「象牙陶土 · 浅色/深色」4 套主题，全面优化浅/深色阅读对比度与排版层次。',
            'PC 端沉浸模式全面适配新主题，修复黑胶模式封面变正方形的问题，并将柱状/波形/环形律动条升级为按主题定制的多段渐变色彩。',
            'PC 端新增 YouTube Music 账号歌单后台自动同步（启动、切回前台与定时刷新）及歌单详情「先显缓存再后台刷新」，彻底解决曲目数滞后少歌问题。',
            'PC 右键菜单与 Android 长按菜单同步新增「将此歌曲加入歌单」并直接写入云端 YouTube Music 账号歌单（自动校验重复与完整会话鉴权）。',
          ],
        },
      ],
    },
    {
      ver: '1.1.3',
      date: '08 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.3 体验全面升级：跨端无感续播、大歌单秒开、Ctrl+K 搜歌与单手手势',
          items: [
            'PC ↔ Android 双向跨端播放状态与完整队列同步（含局域网暂停态识别、空播放栏自动预载入，以及 PC 端 YouTube 云端历史记录与外网续播兜底）。',
            '大歌单首屏 100 首秒开 + 后台流式自动续载，双端新增歌单内实时搜索过滤框。',
            'PC 端新增全局 Ctrl+K 快捷搜歌浮层、歌词手动滚屏 4 秒防抢手与悬停时间戳跳唱、睡眠定时（含「播完当前歌曲」与 3 秒音量平滑淡出），并修复英文界面播放页标题挤压断行与后台悬浮歌词不同步。',
            'Android 端新增底部迷你播放栏左右横滑切歌、全应用曲目右滑「下一首插播」与队列左滑移除手势。',
          ],
        },
      ],
    },
    {
      ver: '1.1.2',
      date: '04 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.2 体验打磨：液态玻璃、零黑屏渐变切歌、完整歌单分页与跨端队列同步',
          items: [
            '双端全新 iOS 26 液态玻璃主题与低 GPU 占用优化，切歌背景升级双槽平滑渐变过渡，彻底消除黑屏闪烁。',
            '修复 PC 歌单仅加载前 91–100 首的问题，全面支持账号态完整分页加载与 MV 曲目保留。',
            '修复手机连接电脑时无法显示 PC 待播队列的问题（放宽协议响应上限并支持自动刷新），共同收听访客端同步显示房主待播清单。',
            'PC 端新增「启动时自动开启手机连接」开关与 YouTube 官方播放历史（Recap）上报；修复首页捷径保存、登录态个性化搜索、Android 资料库离线下载入口以及五语完整翻译。',
          ],
        },
      ],
    },
    {
      ver: '1.1.1',
      date: '03 Dec 2026',
      current: false,
      sections: [
        {
          title: '1.1.1 体验升级：原版级搜索、双语原曲名、罗马音修正与预览版更新通道',
          items: [
            '原版 YouTube Music 级搜索：真实「最佳结果」卡片、拼写纠错、搜索记忆、搜索范围切换（在线/离线与本地/收藏与历史）、登录态搜索与滚动自动翻页。',
            '歌曲支持双语原曲名显示「(原曲名) - 英文/中文曲名」，并自动缓存加速。',
            '根治日语/韩语歌词罗马音偶发误翻为汉语拼音或英文翻译的问题，支持行内假名注音展开并保留平文式长音横杠。',
            '修复切歌歌词串歌、后台运行重复双开实例及一起听悬浮歌词不同步问题；新增「检查预览版更新 (Preview)」通道开关。',
          ],
        },
      ],
    },
    {
      ver: '1.1.0',
      date: '30 Nov 2026',
      current: false,
      sections: [
        {
          title: '1.1.0 大版本更新：双端全面对齐、声卡/WASAPI 独占、沉浸频谱、跨平台歌单导入与算力接力',
          items: [
            'PC 端接入 SponsorBlock 自动跳过 MV 前奏/口白片段、歌词海报生成器与带元数据/LRC 落盘的离线下载管理。',
            'PC 端新增输出声卡自由选择、WASAPI 独占直通、首尾静音自动裁剪，以及 AI 伴奏 0%–100% 导唱人声比例调节。',
            '新增全屏沉浸流体频谱模式与 Windows 任务栏贴靠迷你控制条；新增跨平台歌单导入（Spotify / 网易云 / QQ 音乐 / Apple Music）与灰歌清理体检。',
            '双端互联升级：手机借用 PC 独显 AI 伴奏分离、PC 音频无线转发到手机、无缝接力浮条与局域网配置/置顶/统计自动双向同步。',
            'Android 端彻底修复离线下载管线（放行边缘重定向、断点分片重试与动态容量），并补齐独立倍速、半音升降调与空间混响。',
          ],
        },
      ],
    },
    {
      ver: '1.0.0',
      date: '28 Nov 2026',
      current: false,
      sections: [
        {
          title: '1.0.0 正式版：6 位码跨端直连、多品牌灵动岛、全面动画优化与运行库自愈',
          items: [
            '手机与电脑互联升级 6 位数字配对码直连与局域网 IP 直连回退，双向遥控与后台同步更加稳定。',
            '补齐双端繁中 / 英 / 日 / 韩 / 马来语五语完整翻译。',
            '全面升级界面与播放器 GPU 动效、开关/进度条微交互及设置弹窗平滑过渡。',
            '安装包与程序内置运行库自动检测与缺失补装（WebView2 / VC++ x64 / 便携 Node.js），内置完整 libmpv 与 yt-dlp 开箱即用。',
          ],
        },
      ],
    },
    {
      ver: '0.10.0',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '音频增强、可视化歌词打轴、多声部歌词与多账号支持',
          items: [
            '新增卡拉 OK 实时人声消除（libmpv stereotools 中置人声剥离，可在播放页歌词栏或音效控制台一键切换）与 EBU R128 实时响度均衡（Loudness Normalization）。',
            '新增交叉淡入淡出切歌（Crossfade 2–12 秒）：在上一首曲尾平滑混音过渡至已预准备的下一首曲目。',
            '新增可视化歌词时间轴打轴编辑器（支持空格敲击打轴、点击试听微调 ±0.1s、粘贴文本拆分、导出/导入 .lrc 及标注主唱/对唱/和声），并支持 TTML/LRC 对唱分轨右对齐与背景和声弱化排版。',
            '升级 Google / YouTube 账号中心支持多账号与品牌频道并存登录及一键切换。',
          ],
        },
      ],
    },
    {
      ver: '0.9.9',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '悬浮歌词完全对标 Electron 版指针拖拽与视口自适应架构',
          items: [
            '改用与老版 Electron 一致的指针捕获高频拖拽（overlay_drag + Win32 GetCursorPos）与 allowPartial 全边界判定，解除 Windows 原生拖拽对屏幕上边缘 y < 0 与左右跨界移动的拦截，实时返回 visibleViewport 可见视口。',
            '浮条改用 Electron 同款 position: absolute 绝对定位并严格限制在 --viewport-left / --viewport-top / --viewport-width / --viewport-height 之内，移除会打断拖动的自动改高逻辑，背景透明度为 0% 时编辑框完全透底且锁定态仅紧贴歌词正文包裹。',
          ],
        },
      ],
    },
    {
      ver: '0.9.8',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '桌面悬浮歌词 Electron 级四边自适应、背景紧凑化与小窗稳定性升级',
          items: [
            '补齐老版 Electron 级四边越界/贴边自适应：支持拖过屏幕上下左右边界（allowPartial），并实时计算屏幕可见视口（visibleViewport），确保设置栏与「完成」按钮始终停留在可见区域内；拖近顶部边框时自动将控制栏翻转至歌词下方（dock-below），轻松将歌词贴合屏幕最顶端。',
            '缩小悬浮歌词 UI 与背景占地：默认折叠「▸ 外观设置」为单行轻巧浮条，编辑框背景改为近全透明虚线边框，非零背景透明度改为仅贴合歌词正文包裹（fit-content），锁定穿透前后歌词垂直坐标像素级原位锚定。',
            '修复点击「当前歌曲悬浮窗」偶发无法开启与卡顿问题：所有建窗与切换命令改用异步执行、先显示窗口再刷新 Win32 穿透属性，并同步收紧小窗编辑面板布局。',
          ],
        },
      ],
    },
    {
      ver: '0.9.7',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '悬浮歌词与当前歌曲悬浮窗深度调节优化',
          items: [
            '参考老版 Electron 交互，在「桌面悬浮歌词」与「当前歌曲悬浮窗」解锁态内直接集成可视化控制面板，随时随地一键拖动与调参：',
            '桌面悬浮歌词新增即时字号（18–64 px 及 A−/A+ 微调）、歌词跨度（360–1400 px）、文字透明度、背景底色浓度（0–90%）、5 种预设配色与自定义取色器、横排/竖排切换、译文/罗马音开关、居中复位与锁定穿透/关闭快捷按钮。',
            '当前歌曲悬浮窗新增全局尺寸/字体缩放（80%–150%）、宽度（260–620 px）、整体透明度、背景底色浓度（0–100%）、文字配色、封面开关与底部实时播放进度条显示开关，与设置页双向实时同步。',
            '主界面顶栏「桌面悬浮歌词」与「当前歌曲悬浮窗」图标支持右键一键解锁拖动与调节样式（左键仍为快速开关）。',
          ],
        },
      ],
    },
    {
      ver: '0.9.6',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '悬浮窗 CSP 修复、图层层级与无卡顿下一首切换优化',
          items: [
            '修复首页顶栏弹层（Discord / 设备遥控）被下方心情标签栏（专注/健身）遮挡的图层穿插问题。',
            '为「当前歌曲悬浮窗」与「桌面悬浮歌词」抽出独立外置脚本，彻底解除 script-src \'self\' 对悬浮窗交互的拦截，确保随时一键开启并可正常拖放与锁定。',
            '取消悬浮歌词各文本行的硬性高度裁剪，支持自动测量内容高度并随内容动态扩展窗口，避免长句、罗马音与翻译显示不完整。',
            '过滤 YouTube Music「打开头像菜单 / 開啟頭像選單」占位 ARIA 文案，并通过 account_menu SAPISIDHASH 接口提取真实 Google / YTM 用户昵称显示在首页问候与右上角按钮。',
            '优化下一首无缝切换：异步回收旧音频子进程消除阻塞、缩短曲末检测周期至 25 ms、预先为待播轨道加载均衡器与音效滤镜、磁盘检查点后置至 IPC 回复之后，并由播放器内核直接无缝衔接电台预备曲目。',
          ],
        },
      ],
    },
    {
      ver: '0.9.5',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '全平台共同收听与电脑主动遥控手机',
          items: [
            '新增「共同收听」（Listen Together）：支持主持房间生成自包含邀请码（内嵌伺服器连线资讯）、输入邀请码零配置加入、成员管理、加入审批、好友点歌插播、音量同步及跨端毫秒级进度对齐（PC ↔ PC / Android ↔ PC / Android ↔ Android 互通）。',
            '桌面端新增 Connect 主动客户端：可扫描局域网中的 Android 手机或其他电脑，核对配对码连接后直接遥控选歌、切歌、调音与待播队列管理，支持「电脑歌曲转到手机」与「手机歌曲接力回电脑」。',
          ],
        },
      ],
    },
    {
      ver: '0.9.4',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '全局右键与触屏长按快捷菜单',
          items: [
            '为桌面端首页推荐、每日探索、音乐库、账号歌单、搜索结果、待播清单与底部播放栏统一接入右键菜单与触屏长按菜单（500 ms）。',
            '支持歌曲立即播放、下一首插队、加入队尾、相似歌曲电台、收藏/取消、离线下载、管理歌词与网易云关联、复制链接、官网 MV / 点赞、屏蔽艺人及队列条目上移/下移/移除。',
          ],
        },
      ],
    },
    {
      ver: '0.9.3',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '老版 Electron 全功能迁入与体验细节修复',
          items: [
            '新增独立全透明「当前歌曲悬浮窗」（Now Playing Widget）：支持无边框置顶、点击穿透锁定、宽度/透明度调节、封面开关与系统托盘快捷菜单，自动迁移老版位置与参数。',
            '升级桌面悬浮歌词（Overlay）：跨显示器工作区边界保护、中心锚定改宽、移动自动记忆位置、「找回悬浮歌词窗口」一键复位，及 Windows 非抢焦点置顶。',
            '歌词管理弹窗新增「查看本曲可用来源」：实时枚举 Unison Variants #ID、Better Lyrics 全源、LRCLIB 与 YouTube 原生原词并按曲目永久锁定；翻译/罗马音改为分批流式渐进上屏，并提示缺漏行重试。',
            '右侧歌词/队列侧栏支持指针拖拽及方向键调宽（320–800 px 记忆）；播放视图新增「官网 MV / 点赞」已登录小窗；关于页面支持一键打开诊断日志目录（按体积自动轮转）。',
            '修复待播清单队列歌曲缺失封面与歌手信息、部分电台/专辑曲目不显示歌手，以及切换页面/切歌后歌词面板偶尔空白不显示与一键手动重试问题。',
          ],
        },
      ],
    },
    {
      ver: '0.9.2',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: 'Better Lyrics 浏览器验证、逐字同步引擎、罗马音与缓存全面修复',
          items: [
            '重做 Better Lyrics 验证（对齐老版 Electron 环回机制）：通过默认浏览器完成 Turnstile 验证并安全换取 JWT，解锁 GoLyrics / BiniLyrics / Portato (QQ) / Musixmatch / Legato (Kugou) 多路音节与逐字歌词。',
            '修复逐字与音节歌词无法跟随歌曲的问题：修复歌词动画帧 400ms 停摆缺陷、支持 Enhanced LRC <mm:ss.xxx> 词级时间戳与 TTML 内嵌译文/罗马音，并以真逐字 <span> 渐变推进及高光实时跟随演唱进度。',
            '完整迁入并沿用老版 Electron 本地歌词硬盘缓存（兼容 word.end 为 null 的历史记录、突破 48 KB 限制，支持一键从存储设置迁移），同时自动继承网易云关联。',
            '修复日语/韩语/中文罗马音歌词缺失问题（Unison 缺漏行自动并发回退 Google 罗马音或 AI API）；歌词栏新增「跟随」锁定开关；封面图自动升级高清原图；账号页/顶栏/首页同步真实 YouTube/Google 头像与昵称；整体增益 (Preamp) 上限提升至 ±24 dB。',
          ],
        },
      ],
    },
    {
      ver: '0.9.1',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: 'Electron 版歌词检索引擎对齐与 18 组均衡器预设',
          items: [
            '全面对齐老版 Electron 歌词检索管线：Unison 切换为正式接口 unison.boidu.dev，支持按 videoId 精准取词与 LRCLIB / Unison 并发多关键词检索。',
            '加入 YouTube 视频标题与频道噪音清洗（剔除 Official Video、MV、- Topic、VEVO 等后缀）、无歌手回退搜索以及歌名/歌手相似度 + 时长容差加权评分排序。',
            '手动搜词弹窗自动预清洗歌名并支持打开即搜；歌词设置与播放栏音效控制台共享扩充至 18 组均衡器预设（新增 ACG 二次元、日系女声、Live 现场、纯净 Hi-Fi、深夜护耳、夜店动感、R&B 说唱、原声等）。',
          ],
        },
      ],
    },
    {
      ver: '0.9.0',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '全透明桌面悬浮歌词、歌词翻译/搜词与音质检测',
          items: [
            '新增全透明置顶「桌面悬浮歌词」独立覆盖窗：锁定后自动鼠标穿透、支持自由拖动定位、字号/透明度/跨度/颜色/横竖排定制，以及全局快捷键 Ctrl+Alt+L（开关）与 Ctrl+Alt+Shift+L（解锁/锁定）和托盘控制。',
            '接入网易云音乐中文译文智能对齐、Unison/Google 自动翻译与自定义 AI API（OpenAI 兼容接口 + Windows 凭据库加密存储 API Key + 一键测试）。',
            '新增「歌词管理与手动搜词」弹窗：按歌名/歌手检索 LRCLIB 与 Unison 并永久绑定歌词版本、手动关联网易云 ID、打开 Better Lyrics 浏览器验证窗。',
            '正在播放页新增「实时音轨编码与码率检测」卡片：展示当前流媒体编码（AAC/Opus）、码率 (kbps)、采样率、声道、Itag 与传输引擎详情。',
          ],
        },
      ],
    },
    {
      ver: '0.8.9',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '音频控制台均衡器曲线图与账号中心重构',
          items: [
            '播放栏音效弹窗全面整合 10 频段均衡器（31 Hz–16 kHz）、整体前级增益 (Preamp)、左右声道平衡 (Balance)、防爆音余量及实时平滑响应曲线图 (SVG Graph)。',
            '支持直接在音效控制台切换平直、低音增强、凸显人声、流行、摇滚等 10 组均衡器预设，并同步保存至 libmpv 引擎。',
            '全面重构「账号」页面视觉与交互：新增顶部账号状态卡片、卡片式同步歌单网格、歌单与曲目实时筛选、一键播放全部及外部扩展/Google API 并行分栏管理。',
          ],
        },
      ],
    },
    {
      ver: '0.8.8',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '播放栏增强、顶部快捷工具与加载更多修复',
          items: [
            '修复「加载更多推荐」无反应：增强隐藏 WebView 滚动延续触达，并支持基于个人喜好的多批次延伸推荐生成。',
            '顶部栏新增账号胶囊、复制歌曲分享链接、设备遥控/协作快捷窗、Discord 状态实时红绿指示及开关、Last.fm 记录同步入口、沉浸播放视图切换与迷你置顶播放器 (PiP)。',
            '播放栏右侧全面对齐：新增「播放速度、音高调整与混响」音效弹窗（预设 + 实时调节 libmpv 引擎）、曲目「留言」侧栏（支持最相关/最新排序）、歌词底部字体大小 Aa 调节与罗马拼音快捷开关、队列自动播放开关及展开/收起按钮。',
          ],
        },
      ],
    },
    {
      ver: '0.8.7',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '每日探索个性化与社区播放清单修复',
          items: [
            '重写「每日探索」推荐引擎：优先根据你喜欢的音乐、高频常听曲目与自建歌单曲库，调用相关电台生成真正契合口味的新曲，不再混入通用欧美热门榜单。',
            '新增「换一批」轮换种子按钮与「基于你常听…」标签，可随时刷新每日推荐组合。',
            '修复登录/游客模式下「社区播放清单」可能不可见的问题：改为首屏主动结合你的常听艺人风格预加载，稳定展示大封面富卡片及 3 首曲目速听。',
          ],
        },
      ],
    },
    {
      ver: '0.8.6',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '首页深度对齐 Limusic',
          items: [
            '心情与场景筛选栏支持吸顶毛玻璃悬停，下翻浏览分区时随时切换分类。',
            '新增「重温旧爱」收藏速览条与「每日探索」双列 8 曲精选展示区（支持封面合辑与全部播放）。',
            '「来自社区」升级为富卡片样式：展示大封面、歌单内 3 首曲目速听与快捷播放/入队按钮。',
            '艺人推荐卡片采用圆形头像居中排版，新增卡片「···」快捷操作菜单与右下角回到顶部悬浮按钮。',
          ],
        },
      ],
    },
    {
      ver: '0.8.5',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '首页视觉与结构升级',
          items: [
            '模仿 Limusic 首页结构：加入时段问候语与可自定义昵称/头像栏。',
            '新增 11 项心情与场景筛选胶囊（全部、放松、睡眠、难过忧郁、浪漫爱情、能量加倍、好心情、通勤、派对、健身、专注）并接通在线精选检索。',
            '新增「捷径」固定区（支持从歌单/最近播放/推荐卡片一键固定）与「继续收听」横向快速播放栏。',
            '优化推荐货架卡片视觉（圆角正方形封面、LIVE 徽标、悬停固定与播放按钮）。',
          ],
        },
      ],
    },
    {
      ver: '0.8.4',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '新增与页面重构',
          items: [
            '重构「设备」「数据与储存空间」「关于」设置页视觉与功能布局。',
            '支持自定义 HTTP/HTTPS/SOCKS5 Proxy 代理服务器并即时作用于在线解析与下载请求。',
            '新增储存空间可视化分布条，支持一键清除「音频与链接缓存」与「WebView 网页缓存」。',
            '支持将已脱敏处理的诊断报告导出为 .txt 档案，并在关于页内置版本更新日志。',
          ],
        },
      ],
    },
    {
      ver: '0.8.3',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: 'Discord Rich Presence 重构',
          items: [
            '新增状态列文字（StatusDisplayType）、自定义应用程序名称、第 1–3 行文字映射与隐藏详细信息模式。',
            '支持封面右下角提供者徽章、超链接开关、双操作按钮配置，并配备实时档案卡与成员名单预览。',
          ],
        },
      ],
    },
    {
      ver: '0.8.2',
      date: '24 Nov 2026',
      current: false,
      sections: [
        {
          title: '全局快捷键与页面精简',
          items: [
            '全局快捷键扩展至 7 项控制（播放/暂停、上一首、下一首、快转 10 秒、倒转 10 秒、随机、循环），支持 PageUp/PageDown 与单项清除。',
            '移除不再使用的「歌词贡献」设置页面。',
          ],
        },
      ],
    },
    {
      ver: '0.8.1',
      date: '23 Nov 2026',
      current: false,
      sections: [
        {
          title: '播放性能、音效与均衡器升级',
          items: [
            '接入冷启动直连解析与分段流中转、libmpv 后台预开下一首曲目，大幅缩短切歌与首播耗时。',
            '内置 libmpv 引擎与 10 频段竖向调音台均衡器（含实时 SVG 频谱曲线与预设），并支持变速、升降调与空间混响。',
            '加入本地音乐多文件夹扫描、听歌统计、首页分区置顶/隐藏及艺人屏蔽过滤。',
          ],
        },
      ],
    },
  ];

  async function handleCopy() {
    await copyDiagnostics();
    copied = true;
    setTimeout(() => {
      copied = false;
    }, 1800);
  }
</script>

<div class="about-page">
  <!-- App Identity Banner -->
  <div class="about-banner">
    <div class="app-mark" aria-hidden="true">
      <AudioLines size={24} />
    </div>
    <div class="app-meta">
      <div class="app-name-row">
        <strong>YTM Desk Next</strong>
        <span class="ver-pill">v{ver}</span>
      </div>
      <small>
        {t(`Windows · 引擎：${t(audioEngine?.engine === 'libmpv' ? 'libmpv（已内置）' : 'Windows 原生')} · 当前传输：${transport || 'idle'} · ${t(playing ? '播放中' : '空闲/暂停')} · 队列 ${queueLength} 首`)}{restoreQueue ? ` · ${t('自动恢复队列')}` : ''}{hotkeysEnabled ? ` · ${t('全局热键已开')}` : ''}
      </small>
    </div>
  </div>

  <!-- Problem Reporting / Diagnostics -->
  <h3 class="settings-group-title">{t('问题回报与诊断')}</h3>
  <div class="about-card">
    <div class="about-row">
      <div class="row-text">
        <strong>{t('复制诊断资讯')}</strong>
        <small>
          {t('自动整理您的版本、操作系统资讯与当前播放状态摘要。系统已预先过滤敏感资料（Cookie、权杖、签名连结与本机路径），可直接贴于问题回报中。')}
        </small>
      </div>
      <button class="pill action-pill" onclick={handleCopy}>
        {#if copied}
          <Check size={14} /> {t('已复制')}
        {:else}
          <Copy size={14} /> {t('复制')}
        {/if}
      </button>
    </div>

    <div class="about-row">
      <div class="row-text">
        <strong>{t('储存诊断报告至档案')}</strong>
        <small>{t('汇出为 `.txt` 档案，方便您直接附加至 Issue 或反馈表单中，免去复制贴上步骤。')}</small>
      </div>
      <button class="pill action-pill" onclick={() => void exportDiagnostics()}>
        <FileDown size={14} /> {t('储存')}
      </button>
    </div>

    <div class="about-row">
      <div class="row-text">
        <strong>{t('打开诊断日志目录')}</strong>
        <small>{t('查看按文件大小自动轮转的本地诊断日志（`logs/ytm-desk.log`），便于排查歌词源与窗口状态。')}</small>
      </div>
      <button class="pill action-pill" onclick={() => void invoke('open_logs_folder')}>
        <FolderOpen size={14} /> {t('打开文件夹')}
      </button>
    </div>

    <div class="about-row">
      <div class="row-text">
        <strong>{t('检查预览版更新 (Preview)')}</strong>
        <small>{t('开启后可检测并一键安装 GitHub Pre-release 预览版（含最新实验特性与修复）。')}</small>
      </div>
      <label class="switch">
        <input type="checkbox" checked={includePreview} onchange={e => toggleIncludePreview((e.currentTarget as HTMLInputElement).checked)} />
        <span></span>
      </label>
    </div>

    <div class="about-row">
      <div class="row-text">
        <strong>{t('检查应用更新')}</strong>
        <small>
          {#if updateInstallMsg}
            {updateInstallMsg}
          {:else if updateError}
            {t(`检查失败：${updateError}`)}
          {:else if updateResult}
            {#if updateResult.hasUpdate}
              {t(`发现${updateResult.isPrerelease ? '预览版' : '新版本'} v${updateResult.latestVersion}（当前 v${updateResult.currentVersion}）`)}
              {#if updateResult.releaseUrl}
                · <a href={updateResult.releaseUrl} target="_blank" rel="noreferrer">{t('前往下载发布页')}</a>
              {/if}
            {:else}
              {t(`当前已是最新版本（v${updateResult.currentVersion}）。`)}
            {/if}
          {:else}
            {t('对比在线 Release 版本号，检测是否有可用更新并支持一键下载覆盖安装。')}
          {/if}
        </small>
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap;">
        {#if updateResult?.hasUpdate && updateResult?.downloadUrl}
          <button class="pill action-pill" disabled={installingUpdate} onclick={() => void handleInstallUpdate()}>
            <FileDown size={14} /> {t(installingUpdate ? '正在下载安装…' : '一键更新')}
          </button>
        {/if}
        <button class="pill action-pill" disabled={checkingUpdate} onclick={() => void handleCheckUpdate()}>
          <RefreshCw size={14} /> {t(checkingUpdate ? '检查中…' : '检查更新')}
        </button>
      </div>
    </div>
  </div>

  <!-- Release Notes / Changelog -->
  <h3 class="settings-group-title">{t('最新消息')}</h3>
  <div class="about-card notes-card">
    <div class="notes-header">
      <strong>{t('版本更新日志与说明')}</strong>
      <small>{t('版本')} {ver}</small>
    </div>

    {#each releases as rel (rel.ver)}
      <div class="release-block" class:is-current={rel.current}>
        <div class="release-head">
          <div class="release-ver-wrap">
            <strong>{t('版本')} {rel.ver}</strong>
            {#if rel.current}
              <span class="installed-pill">{t('目前已安装')}</span>
            {/if}
          </div>
          <span class="release-date">{rel.date}</span>
        </div>

        {#each rel.sections as sec}
          <div class="release-sec">
            <h4>{t(sec.title)}</h4>
            <ul>
              {#each sec.items as item}
                <li>{t(item)}</li>
              {/each}
            </ul>
          </div>
        {/each}
      </div>
    {/each}
  </div>
</div>

<style>
  .about-page {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .about-banner {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 16px;
    border-radius: var(--card-corner, 14px);
    border: 1px solid var(--border);
    background: var(--surface);
  }
  .app-mark {
    width: 46px;
    height: 46px;
    border-radius: 12px;
    flex-shrink: 0;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--accent) 18%, var(--card));
    color: var(--accent);
    border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--border));
  }
  .app-meta {
    min-width: 0;
    flex: 1;
  }
  .app-name-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .app-name-row strong {
    font-size: 16px;
    color: var(--ink);
  }
  .ver-pill {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 20%, transparent);
    color: var(--accent);
  }
  .app-meta small {
    display: block;
    margin-top: 5px;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.45;
  }
  .about-card {
    border-radius: var(--card-corner, 14px);
    border: 1px solid var(--border);
    background: var(--surface);
    padding: 4px 16px;
  }
  .about-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
  }
  .about-row:last-child {
    border-bottom: none;
  }
  .row-text {
    min-width: 0;
    flex: 1;
  }
  .row-text strong {
    display: block;
    font-size: 14px;
    color: var(--ink);
  }
  .row-text small {
    display: block;
    margin-top: 3px;
    font-size: 12px;
    color: var(--muted);
    line-height: 1.45;
  }
  .action-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 7px 15px;
    border-radius: 999px;
    flex-shrink: 0;
  }
  .notes-card {
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .notes-header strong {
    display: block;
    font-size: 15px;
    color: var(--ink);
  }
  .notes-header small {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  .release-block {
    padding-top: 12px;
    border-top: 1px solid var(--border);
  }
  .release-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .release-ver-wrap {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .release-ver-wrap strong {
    font-size: 14px;
    color: var(--ink);
  }
  .installed-pill {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--accent);
  }
  .release-date {
    font-size: 12px;
    color: var(--muted);
  }
  .release-sec {
    margin-top: 8px;
  }
  .release-sec h4 {
    margin: 0 0 4px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
  }
  .release-sec ul {
    margin: 0;
    padding-left: 18px;
    font-size: 12.5px;
    color: var(--muted);
    line-height: 1.55;
  }
</style>
