# Windows x64 发布与验证

使用 x64 Visual Studio 开发者 PowerShell，工作目录为项目根目录。

1. 在 package.json、package-lock.json、Cargo.toml、Cargo.lock、tauri.conf.json 和关于页保持版本号一致。运行 `npm.cmd run check`。
2. 运行 `npm.cmd run build:installer`。精简包会写入 preview 并解压。在发布账号下，脚本会为输出文件生成同名的 `.exe.sig`。其他开发环境可以构建普通本地测试包。
3. 若使用完整安装包，先运行 `& .\platform\windows\Sign-Update.ps1 -Installer $installer`。变量 `$installer` 为已检查的本地安装程序路径。若需要 Windows Authenticode 签名，请先完成该步骤，再生成应用更新签名。
4. 运行 `& .\platform\windows\Test-Release.ps1 -Installer $installer`。脚本对测试程序副本嵌入 Windows 通用控件清单，并使用应用内的 Rust 验证逻辑检查本地安装包。不会运行安装包。
5. GitHub Release 使用对应版本标签，例如 `v1.1.5`。同时附上原始安装包和同名的 `.exe.sig` 文件，改名时需保持这两个名称匹配。文件名以 YTM 开头，包含 x64 和 Setup。不要在生成签名后修改安装包。

## 更新信任

从 1.1.5 起，客户端仅自动安装指定仓库中版本更高且签名有效的安装包。缺少签名时仍能查看发布页。旧客户端的验证行为不会随发布新版本而改变。

发布私钥位于构建机当前 Windows 用户的 CNG 密钥存储，名称为 `YTMDeskNext.Release.v1`，不可导出。源码只包含公钥 `src-tauri/update-public-key.txt`。换机、重装系统、删除用户配置前，应先用旧密钥签发信任新公钥的过渡版本。若已失去旧密钥，用户须通过可信渠道手动安装包含新公钥的版本。

## 性能回归

在同一台电脑上分别测试冷启动、缓存重播、连点切歌、歌单播放和手动固定歌词。对比诊断日志里的 `audio.config`、`audio.playing.requestToPlayingMs`、`lyrics.source` 和 `lyrics.fetch.firstOnlineMs`。播放指标从后端收到点歌请求开始，到播放器报告播放为止。首个在线歌词耗时不含本地缓存。
