# YTM Desk Next

<p align="center">
  <strong>Cross-Platform Native Desktop Client for YouTube Music (Windows · macOS · Linux)</strong><br/>
  Built with Tauri 2, Rust, Svelte 5, libmpv (Windows) &amp; rodio/Symphonia (macOS &amp; Linux)
</p>

<p align="center">
  <a href="#english">English</a> · <a href="#简体中文">简体中文</a> ·
  <a href="https://github.com/zuucha-gg/ytm-desk-next/releases">Downloads</a> ·
  <a href="https://github.com/zuucha-gg/ytm-mobile-next">Mobile Companion (Android &amp; iOS)</a>
</p>

---

<a id="english"></a>

## English

**YTM Desk Next** is a fast, native desktop client for YouTube Music running on **Windows, macOS (Apple Silicon & Intel), and Linux**. Powered by Tauri 2, Rust, and Svelte 5, it brings audiophile playback, 6-source word-synced lyrics with translation & accurate Japanese romaji, a KAREOKIE-inspired AI Karaoke Studio, offline/weak-network resilience, one-time Guest Mode, and seamless LAN pairing with [YTM Mobile Next (Android & iOS)](https://github.com/zuucha-gg/ytm-mobile-next).

### Key Features

- **Cross-Platform Native Audio & Precision Volume**
  - **Windows**: Dedicated `libmpv` + WASAPI engine with output device selector, **WASAPI Exclusive Mode**, EBU R128 loudness normalization, true gapless silence trim, 10-band EQ, speed/pitch shift, reverb, crossfade, and **SponsorBlock** auto-skip.
  - **macOS & Linux**: Native `rodio` + `Symphonia` playback with a **perceptual loudness volume curve (`v^2.5`)**, 0.5% slider precision, trackpad-smoothed wheel steps (`±2%`, `Shift`/`Alt` for `±1%`), live percentage readout, one-click mute, and global volume shortcuts.
- **6-Source Word-Synced Lyrics, Translation & Tools**
  - Concurrent probing across **AMLL TTML DB**, **Kugou KRC**, **Better Lyrics** (with **Daily Auto-Verify**), **Unison**, **LRCLIB**, and **YouTube Native**, with per-track source pinning and interlude `♪ ♪ ♪` markers.
  - Multi-source translation (**NetEase**, **Unison**, **Bing / Edge Batch**, **Google** fallback) + Kangxi-normalized Japanese Romaji lock (prevents Japanese Kanji from turning into Chinese Pinyin).
  - Built-in **Lyric Timing Editor**, shareable **Lyric Poster Generator**, **Lyrics Cache Manager**, and floating desktop lyrics overlay.
- **KAREOKIE-Inspired AI Karaoke Studio**
  - Live **Key Shift (`-6..+6` semitones)** & **Tempo (`0.8x–1.1x`)** synced to canvas pitch bars, **Guide Melody Synth**, AI vocal separation with **0–100% guide vocal mix**, octave tolerance, mic latency calibration (`-200ms..+200ms`), real-time **Vibrato detection**, **A-B Loop**, and a persistent **5-Axis SVG Pentagon Radar Summary**.
- **Offline Library, Smart Downloads & Weak-Network Resilience**
  - **Smart Downloads**: Configurable `50 / 100 / 200 / 500` track cap (`2 GiB` budget), prioritizes favorites & frequently played tracks, auto-pauses on weak networks/offline/guest mode, and supports one-click manual sync.
  - Batch playlist offline download, disk library snapshots, auto low-bitrate step-down on weak networks, and bounded offline queue auto-skip.
- **Account, One-Time Guest Mode & Privacy**
  - Smooth sign-in, sign-out, account switching, and session-expiry recovery while preserving offline songs, local playlists, and lyrics caches.
  - **Guest Mode & One-Time Guest Login**: Browse public recommendations without signing out, or sign into a temporary guest account that **automatically signs out and clears temporary caches at local midnight (`00:00`)** (including on wake or next-day launch).
- **External Playlist Importer, LAN Hub, Ambilight & 6 Languages**
  - Import & diagnose playlists from **Spotify, NetEase, QQ Music, Apple Music, YouTube, CSV, or plain text**.
  - **Listen Together** rooms, **PC ↔ Mobile LAN Remote**, **Discord Rich Presence**, **Last.fm / ListenBrainz**, **OpenRGB / Razer Chroma / SteelSeries GG** keyboard ambilight, and full 6-language UI (`zh-CN`, `zh-TW`, `en`, `ja`, `ko`, `ms`).

### Installation

Download the latest release from [GitHub Releases](https://github.com/zuucha-gg/ytm-desk-next/releases):

| Platform | File | Notes |
| :--- | :--- | :--- |
| **Windows (x64)** | `YTM-Desk-Next_*_x64-setup.exe` | Compact NSIS installer with in-app updater |
| **macOS (Apple Silicon)** | `YTM.Desk.Next_*_aarch64.dmg` | M1 / M2 / M3 / M4 Macs |
| **macOS (Intel)** | `YTM.Desk.Next_*_x64.dmg` | Intel Macs |
| **Linux (Debian / Ubuntu)** | `YTM.Desk.Next_*_amd64.deb` | `sudo apt install ./YTM.Desk.Next_*_amd64.deb` |
| **Linux (Universal)** | `YTM.Desk.Next_*_amd64.AppImage` | `chmod +x` and run directly |

> **macOS First Launch (Gatekeeper)**: Since macOS builds are ad-hoc signed, drag **YTM Desk Next** into `/Applications` and run once in Terminal:
> ```bash
> xattr -cr "/Applications/YTM Desk Next.app" && open "/Applications/YTM Desk Next.app"
> ```

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `←` / `→` | Seek `-5s` / `+5s` |
| `↑` / `↓` | Volume `+5%` / `-5%` (`Shift + ↑/↓` for `±1%` fine control) |
| `M` | Mute / Unmute |
| `Ctrl/Cmd + K` | Quick Spotlight Search |
| `F11` | Toggle Immersive / Theater Mode |
| `Alt + ←` / `→` | Navigate Back / Forward (also Mouse Side Buttons) |
| `Esc` | Layered Back / Dismiss Overlays |

---

<a id="简体中文"></a>

## 简体中文

**YTM Desk Next** 是一款基于 **Tauri 2 + Rust + Svelte 5** 打造的跨平台 YouTube Music 原生桌面客户端，全面支持 **Windows、macOS（Apple Silicon / Intel）与 Linux**。它提供专业级音频引擎、6 源逐字歌词与翻译/日语罗马音、KAREOKIE 级 K 歌练唱室、智能离线与弱网容错、游客单次登录，以及与 [YTM Mobile Next（Android & iOS）](https://github.com/zuucha-gg/ytm-mobile-next) 的局域网互联。

### 核心特性

- **全平台原生音频 & 精确音量控制**
  - **Windows**：独立 `libmpv` + WASAPI 引擎，支持声卡指定、**WASAPI 独占直通**、EBU R128 响度均衡、首尾静音真无缝裁剪、10 段 EQ、升降调/变速/混响、淡入淡出与 **SponsorBlock** 自动跳过非音乐片段。
  - **macOS & Linux**：原生 `rodio` + `Symphonia` 引擎，内置**人耳感知音量曲线（`v^2.5`）**、0.5% 步进滑块、Mac 触控板防抖滚轮微调（默认 `±2%`，按住 `Shift`/`Alt` 精确 `±1%`）、百分比实时显示、一键静音与键盘微调。
- **6 源逐字歌词、多源翻译与歌词工具**
  - 支持 **AMLL TTML DB**、**酷狗 KRC**、**Better Lyrics（支持每日自动静默验证）**、**Unison**、**LRCLIB** 与 **YouTube 原词**，单曲可永久锁定音源，自动补充间奏 `♪ ♪ ♪` 提示。
  - 内置 **网易云 / Unison / Bing 批量 / Google** 多源翻译，搭配康熙部首规范化与日语锁，彻底杜绝日语歌词被误标为中文拼音。
  - 内置 **歌词时间轴编辑器**、**歌词海报生成**、**歌词缓存管理** 与桌面悬浮歌词。
- **KAREOKIE 级 AI K 歌练唱室**
  - 支持实时 **升降调（`-6 ~ +6` 半音）** 与 **变速（`0.8x–1.1x`）**、**导唱旋律音**、AI 伴奏 **0–100% 导唱人声比例**、八度容错、麦克风延迟校准（`-200ms ~ +200ms`）、实时 **颤音（Vibrato）检测**、**A-B 片段循环** 与可随时回看的 **5 维 SVG 雷达图结算报告**。
- **智能离线（Smart Downloads）与弱网优化**
  - **Smart Downloads**：支持 `50 / 100 / 200 / 500` 首上限与 `2 GiB` 磁盘限额，优先缓存已收藏与常听曲目，弱网/离线/游客模式下自动暂停，支持一键立即执行。
  - 支持歌单批量离线下载、离线磁盘快照、弱网自动降码率与离线队列自动跳过未下载曲目。
- **账号管理 & 游客单次登录（午夜 12 点自动退出）**
  - 完善的登录、切号、登出确认与过期提醒，退出时完整保留离线歌曲、本地歌单与歌词缓存。
  - **游客模式 & 游客单次登录**：支持不退出主账号临时切换公共游客推荐，也支持独立干净窗口单次登录游客账号，**本地午夜 12:00（`00:00`）自动退出并清理临时缓存**（休眠唤醒与次日重启同样自动补检退出）。
- **外部歌单导入、互联与氛围灯**
  - 支持 **Spotify / 网易云 / QQ 音乐 / Apple Music / YouTube / CSV / 文本** 一键导入与歌单体检（去重/失效检测）。
  - 支持 **共同收听（Listen Together）**、**手机与电脑局域网双向遥控**、**Discord Rich Presence**、**Last.fm / ListenBrainz**、**OpenRGB / Razer Chroma / SteelSeries GG** 键盘氛围灯联动，以及完整的 6 语言界面。

### 安装方式

前往 [Releases 页面](https://github.com/zuucha-gg/ytm-desk-next/releases) 下载对应平台安装包：

| 平台 | 安装包 | 说明 |
| :--- | :--- | :--- |
| **Windows (x64)** | `YTM-Desk-Next_*_x64-setup.exe` | 精简 NSIS 安装包，支持应用内检查更新 |
| **macOS (Apple Silicon)** | `YTM.Desk.Next_*_aarch64.dmg` | M1 / M2 / M3 / M4 芯片 Mac |
| **macOS (Intel)** | `YTM.Desk.Next_*_x64.dmg` | Intel 芯片 Mac |
| **Linux (Debian / Ubuntu)** | `YTM.Desk.Next_*_amd64.deb` | `sudo apt install ./YTM.Desk.Next_*_amd64.deb` |
| **Linux (通用)** | `YTM.Desk.Next_*_amd64.AppImage` | 赋予可执行权限后直接运行 |

> **macOS 首次启动提示**：将 **YTM Desk Next** 拖入「应用程序」后，在终端执行一次解除隔离并启动：
> ```bash
> xattr -cr "/Applications/YTM Desk Next.app" && open "/Applications/YTM Desk Next.app"
> ```

### 开发与构建

```bash
npm install
npm run dev          # 本地开发调试
npm run check        # TypeScript & Svelte 静态检查
npm run build        # 构建前端产物
```
