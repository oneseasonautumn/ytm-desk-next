# YTM Desk Next · GPUI 悬浮歌词预览

双击 **YtmLyricsGpui.exe** 可看约 13 秒示例。它会自行退出，无需停止正在使用的播放器。

要跟随实际播放，先从托盘完全退出原版，再运行同目录的 **ytm-desk-next.exe**（手动解压时为 **YTM Desk Next.exe**）。这个预览版沿用本机的设置和缓存。不要单独移动其中一个 exe。

1. 在设置的「桌面悬浮歌词 · 游戏覆盖」中启用桌面歌词和「GPUI 悬浮歌词（预览）」。
2. 播放一首带时间轴的歌。普通开关直接进入穿透模式。右键单击主界面的桌面歌词按钮可调整位置、字号和背景，点「完成」立即恢复穿透。Ctrl+Alt+Shift+L 可再次调整，Ctrl+Alt+L 可切换显示。
3. 关闭 GPUI 开关即可恢复原来的 WebView2 显示。若 GPUI 进程退出或 12 秒内没有报告首次绘制，主程序会尝试恢复原显示方式。

扫光以 144 fps 为上限，跟随显示器刷新。锁定时鼠标可穿透歌词，窗口不获取键盘焦点。调整时隐藏 GPUI 窗口并保留进程，点「完成」后等新画面开始绘制再关闭编辑窗口。暂停和长间奏不持续请求动画帧。

GPUI 只负责锁定后的歌词窗口，编辑面板及主界面继续使用 WebView2。预览版使用 Microsoft YaHei UI。原文、罗马音按各自的逐字时间扫光，缺少逐字时间时按行渐进。无同步时间轴时显示曲名和歌手。竖排时拉丁字母逐字符直立排列。

## 开发说明

在 x64 Visual Studio Developer PowerShell 进入仓库根目录，执行以下命令。

```powershell
cargo test --release --locked --manifest-path platform/gpui-overlay/Cargo.toml
./platform/windows/Build-Portable.ps1 -GpuiPreview
```

主进程通过匿名管道向子进程的 --stdin 模式发送每行一个 JSON 对象。只有时间轴变化时才重传 lines，空数组表示清空。编辑时发送 parked=true，恢复时增加 epoch。子进程在该轮首次绘制时回送 READY <epoch>，输入关闭后退出。常规发行包不附带子进程。

播放时使用单槽队列合并高频状态更新。主进程按需发送 probe，子进程完成绘制后回送 PAINT 及序号。已收到首次绘制确认后，若新状态在 6 秒内仍未得到绘制确认，主程序会切回 WebView2。编辑、长时间暂停且没有新数据时不要求持续回报。切换歌曲会核对歌曲 ID，避免迟到的后台更新清空新歌词。

## 比较两种显示方式

在已构建桌面主程序和 GPUI 组件的 Windows x64 环境中，从项目根目录运行以下命令。测试会短暂显示模拟歌词，使用独立的临时 WebView2 配置，不读取账号或播放记录。

```powershell
cargo build --release --locked --manifest-path src-tauri/Cargo.toml --example overlay_compare
./platform/windows/Measure-Overlay.ps1
./platform/windows/Measure-Overlay.ps1 -Modes gpui,web,base
node tests/gpui-smoke.mjs
```

base 为隐藏的空闲 WebView2，web 和 gpui 在相同基线上分别增加一个歌词窗口。每个模式预热约 4.5 秒，采样约 7 秒。CPU 按所有逻辑核心归一化，私有提交内存为整个测试进程树的平均值。CallbackHz 统计 WebView2 的动画回调或 GPUI 绘制回调，不表示屏幕实际呈现的帧数。比较时需扣除同轮基线。日志位于脚本打印的临时目录。
