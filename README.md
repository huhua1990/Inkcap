<div align="center">

<img src="docs/assets/inkcap.png" width="88" alt="Inkcap 应用图标">

# Inkcap

**macOS 与 Windows 上的截图、标注和录屏工具**

截下报错，标出复现步骤，或把参考图贴在最前面。截图、录屏和文字识别都能离线完成。

[![最新版本](https://img.shields.io/github/v/release/huhua1990/Inkcap?style=flat&color=3478F6)](https://github.com/huhua1990/Inkcap/releases)
[![macOS 与 Windows 持续集成](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml/badge.svg?branch=dev)](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml?query=branch%3Adev)
[![MITNC 仅限非商业用途](https://img.shields.io/badge/license-MITNC%20%C2%B7%20non--commercial-6854C5)](LICENSE)

[**下载正式版**](https://github.com/huhua1990/Inkcap/releases/latest)　·　[安装](#安装与权限)　·　[快捷键](#默认快捷键)　·　[使用指南](#使用指南)　·　[数据与隐私](#数据与隐私)　·　[开发](#本地开发)

![标注编辑器示意图，展示箭头、编号、取色和马赛克](docs/assets/demo-editor.svg)

</div>

## 选择版本

- **Base 基础版**适合截图、标注、置顶贴图、取色、OCR 和录屏。需要翻译图片或解释报错时，也可以接入自己的 AI 服务。
- **Full 全量版**增加剪贴板历史、常用片段和快链。文件名带 `-full-`，首次启动默认记录剪贴板内容。

### 正式版 v1.3.0

点击表格中的文件即可下载。Apple 芯片 Mac 选 ARM64，Intel Mac 选通用版。Windows 日常使用推荐安装版。

| 系统 | Base 基础版 | Full 全量版 |
| --- | --- | --- |
| macOS · Apple 芯片 | [ARM64 DMG · 3.99 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-arm64.dmg) | [ARM64 DMG · 4.11 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-full-arm64.dmg) |
| macOS · Intel 与 Apple 芯片 | [通用 DMG · 7.12 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-universal.dmg) | [通用 DMG · 7.62 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-full-universal.dmg) |
| Windows 10 / 11 x64 · 安装版 | [EXE · 2.11 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-windows-x64-setup.exe) | [EXE · 2.37 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-full-windows-x64-setup.exe) |
| Windows 10 / 11 x64 · 便携版 | [ZIP · 2.71 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-windows-x64.zip) | [ZIP · 3.14 MB](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/Inkcap-1.3.0-full-windows-x64.zip) |

[版本说明](https://github.com/huhua1990/Inkcap/releases/tag/v1.3.0) · [SHA-256 校验清单](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/SHA256SUMS.txt) · [全部版本](https://github.com/huhua1990/Inkcap/releases)

### 开发版 1.4.0

想体验空格移动选区、拖动复制标注和多关键词搜索，可登录 GitHub，打开 [1.4.0 构建](https://github.com/huhua1990/Inkcap/actions/runs/52652968275)，在 **Artifacts** 中下载 `macos-assets` 或 `windows-assets`。解压后按上表选择对应的包，平台校验清单也在压缩包内。

开发包有保留期限。过期后可查看 [dev 分支的打包记录](https://github.com/huhua1990/Inkcap/actions/workflows/release.yml?query=branch%3Adev) 或[从源码构建](#本地开发)。下文操作以 1.4.0 为准。

## 安装与权限

### macOS

1. 打开 DMG，将 Inkcap 拖到「应用程序」并启动。点击菜单栏中的 Inkcap 图标进入设置。
2. 首次截图时，在「系统设置 → 隐私与安全性 → 屏幕录制」中允许 Inkcap。部分系统将此项称为「屏幕与系统音频录制」。按系统提示重新打开应用。
3. 录制旁白时允许访问麦克风。Full 用户如需回车直接粘贴或全局关键词展开，请在「辅助功能」中允许 Inkcap。

### Windows

1. 运行安装程序，或将便携版 ZIP 完整解压到固定目录。启动 `inkcap.exe`，将录屏程序 `inkcap-rec.exe` 保留在同一目录。
2. 从任务栏通知区域打开 Inkcap。设置、AI 和剪贴板面板使用 Microsoft Edge WebView2，缺少运行时时按安装器提示安装。
3. 录制旁白前，在系统隐私设置中允许桌面应用访问麦克风。

## 默认快捷键

| 操作 | macOS | Windows |
| --- | --- | --- |
| 框选截图 | `⌥⌘A` | `Ctrl+Shift+A` |
| 全屏截图 | `⇧⌘1` | `Ctrl+Shift+1` |
| 将剪贴板图片或文字置顶 | `F3` | `F3` |
| 识别屏幕文字 | `⌃⌥⌘O` | `Ctrl+Alt+O` |
| 开始或停止录屏 | `⌥⌘R` | `Ctrl+Shift+R` |
| 打开剪贴板历史（Full） | `⇧⌘V` | `Ctrl+Shift+V` |

在「设置 → 快捷键」中可以改键，也可以为重复上次选区、截取当前窗口和延迟截图分配快捷键。Mac 键盘上的 `⌘`、`⌥`、`⌃` 和 `⇧` 分别代表 Command、Option、Control 和 Shift。

## 使用指南

### 截图与标注

按区域截图快捷键，拖出选区。直接按 `Enter` 复制，按 `E` 或空格进入编辑器，按 `C` 取色。截图后默认显示悬浮缩略卡，可以在「设置 → 常规」中改为打开编辑器，或开启自动复制和自动保存。

| 想做的事 | 操作 |
| --- | --- |
| 截取正方形图标 | 拖动时按住 `Shift` |
| 移动正在绘制的选区 | 按住空格拖动，松开空格继续框选 |
| 修改已有文字 | 切到选择工具，双击文字 |
| 连续标出多个步骤 | 按住 `Option`（Windows 用 `Alt`）拖动编号，副本会自动递增 |
| 精确调整标注 | 选中后按方向键移动 1 像素，按住 `Shift` 每次移动 10 像素 |
| 取消这次移动 | 拖动标注时按 `Esc` |
| 保存编辑结果 | 按 `⌘S` 或 `Ctrl+S` |

### 置顶参考图

复制图片或一段文字，按 `F3` 将它贴在屏幕上。用滚轮缩放，双击恢复初始大小。要透过参考图查看下面的窗口，按住 `Option`（Windows 用 `Alt`）滚动即可调节透明度。

![框选、悬浮缩略卡与置顶贴图示意图](docs/assets/demo-capture-pin.svg)

### 录屏与快剪

1. 按录屏快捷键，框选要演示的区域。
2. 按需打开系统声音或麦克风，两者默认关闭。按 `Enter` 开始录制。
3. 再按一次录屏快捷键停止录制。在快剪窗口裁去开头和结尾，导出 MP4 视频或 GIF 动图。

![录屏选区和快剪时间轴示意图](docs/assets/demo-record.svg)

### 文字识别与外接 AI

只想复制图片里的文字时，按识别快捷键并框选文字。Inkcap 在本机调用 macOS Vision 或 Windows OCR 完成识别。

需要翻译截图、提取表格和代码、将公式转为 LaTeX 或解释报错时，打开「设置 → 外接 AI」，选择接口并填写服务地址、模型名称和服务要求的密钥。处理图片需要支持视觉输入的模型。

- **本地模型**可使用兼容 OpenAI 的服务，例如 `http://127.0.0.1:11434/v1`。请先启动服务并加载模型。
- **云端模型**可使用兼容 OpenAI 或 Anthropic 的接口。发送截图后，可以在同一对话中继续追问。

![文字识别和 AI 对话示意图](docs/assets/demo-ai.svg)

### 剪贴板历史、片段与快链（Full）

按 `⇧⌘V` 或 `Ctrl+Shift+V` 打开面板。常用内容可以钉选，历史图片可以直接识别文字、置顶或发送给 AI。

<p align="center">
  <img src="docs/assets/clipboard-windows.png" width="740" alt="Windows 剪贴板面板，使用示例数据展示历史记录、片段和快链">
</p>

- **搜索并粘贴**　用空格分隔多个关键词，例如 `登录 超时`。按 `Esc` 清空搜索，按 `⌘1` 至 `⌘9`（Windows 用 `Ctrl`）粘贴当前结果中的对应条目。
- **复用片段**　把常用回复写成模板。例如 `{date} {time} 收到反馈：{clipboard}，处理人：{cursor}` 会填入日期、时间和剪贴板文本，并把光标留在处理人位置。
- **打开快链**　例如 `https://example.com/search?q={clipboard}` 会把剪贴板文本编码后填入搜索参数。`{raw}` 直接插入文本。打开链接时，目标网站会收到网址中的内容。

## 数据与隐私

| 数据 | 保存和使用方式 |
| --- | --- |
| 截图文件 | 默认保存到 `~/Pictures/Inkcap`。文件名模板默认为 `SCR-%Y%m%d-%H%M%S`，可在光标处插入宽度 `%w`、高度 `%h` 和序号 `%seq`。 |
| 截图历史 | 保存在内存中，退出应用后清空。默认保留 10 条，最多可设 20 条。较早的大图在后台压缩，超过 128 MiB 预算时优先淘汰旧图，保留最新一张。 |
| 剪贴板历史（Full） | 本机以明文 JSON 和图片文件保存。未钉选记录默认保留 200 条，其中图片最多 30 张，单张上限 10 MB。可从菜单暂停监听，清空历史时可保留钉选项。 |
| AI 请求 | 发起请求时，所选图片或文字及提示词会发送到配置的服务。API 密钥保存在 macOS 钥匙串或 Windows 凭据管理器。 |

<details>
<summary>查看配置文件和剪贴板数据目录</summary>

| 平台 | 配置文件 | 剪贴板目录（Full） |
| --- | --- | --- |
| macOS | `~/Library/Application Support/Inkcap/config.toml` | `~/Library/Application Support/Inkcap/clipboard/` |
| Windows | `%APPDATA%\Inkcap\config.toml` | `%LOCALAPPDATA%\Inkcap\clipboard\` |

</details>

## 常见问题

**快捷键没有反应怎么办？**

先从菜单栏或任务栏通知区域触发同一操作。若菜单可用，在「设置 → 快捷键」查看冲突提示，改用空闲组合键。Mac 的 F3 若触发系统功能，可试用 `Fn+F3`。

**为什么找不到剪贴板面板？**

检查下载文件名是否带 `-full-`。使用 Full 时，还可以从菜单检查剪贴板监听是否已暂停。

**为什么录屏没有声音？**

录制前选择音源。应用声音需要打开系统声音，旁白需要打开麦克风并授予系统权限。需要保留音频时导出 MP4。

## 本地开发

Inkcap 使用 Rust 工作区。安装 Rust stable 和对应平台的编译工具，在仓库根目录运行以下命令。Windows 使用 MSVC 工具链，macOS 使用 Xcode 命令行工具。

```sh
# Base
cargo test --locked --workspace
cargo build --locked --workspace --release

# Full
cargo test --locked --workspace --features inkcap-app/clipboard
cargo build --locked --workspace --release --features inkcap-app/clipboard
```

### 生成安装包

macOS 分别生成 Apple 芯片版和通用版，`--keep-dist` 保留上一轮产物。

```sh
./scripts/package-macos.sh --variant all --keep-dist
./scripts/package-macos.sh --variant all --universal --keep-dist
```

Windows 通过 PowerShell 生成便携包和安装程序，制作安装程序需要 NSIS。

```powershell
./scripts/package-windows.ps1 -Variant all
```

产物位于 `dist/`。在 GitHub Actions 手动运行[打包工作流](.github/workflows/release.yml)可生成双平台产物。推送 `v*` 标签时，工作流还会创建 GitHub Release。

### 代码导航

| 模块 | 职责 |
| --- | --- |
| [inkcap-app](crates/inkcap-app) · [inkcap-core](crates/inkcap-core) | 桌面事件、窗口、配置和共享数据结构 |
| [inkcap-platform](crates/inkcap-platform) · [inkcap-rec](crates/inkcap-rec) | 系统截图、OCR、音视频采集与编码 |
| [inkcap-render](crates/inkcap-render) · [inkcap-ui-web](crates/inkcap-ui-web) | 标注绘制、字体缓存和系统 WebView 面板 |
| [inkcap-clipboard](crates/inkcap-clipboard) · [inkcap-ai](crates/inkcap-ai) | 剪贴板历史、片段、快链和 AI 流式请求 |

[架构图](docs/assets/architecture.svg) · [产品设计](docs/PRD.md) · [工作区依赖](Cargo.toml) · [持续集成](.github/workflows/ci.yml)

## 反馈与贡献

欢迎通过 [Issues](https://github.com/huhua1990/Inkcap/issues) 提交建议或报告问题。请附上操作系统、Inkcap 版本、Base 或 Full、复现步骤和实际结果。提交 [Pull Request](https://github.com/huhua1990/Inkcap/pulls) 前，请运行对应版本的测试。

## 许可

Inkcap 采用 [MIT Non-Commercial License（MITNC）](LICENSE)。允许非商业使用、修改和分发，须保留版权及许可声明。商业用途须事先取得版权方的[书面授权](https://github.com/huhua1990/Inkcap/issues)。
