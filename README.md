<div align="center">

<img src="docs/assets/inkcap.png" width="88" alt="Inkcap 应用图标">

# Inkcap

**用 Rust 构建的 macOS 与 Windows 原生截图、标注和录屏工具**

离线截图、录屏与 OCR　·　置顶贴图　·　可选剪贴板历史与外接 AI

[![最新版本](https://img.shields.io/github/v/release/huhua1990/Inkcap?style=flat&color=3478F6)](https://github.com/huhua1990/Inkcap/releases)
[![macOS 与 Windows 持续集成](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml/badge.svg?branch=dev)](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml?query=branch%3Adev)
[![MITNC 仅限非商业用途](https://img.shields.io/badge/license-MITNC%20%C2%B7%20non--commercial-6854C5)](LICENSE)

[**下载 Inkcap**](https://github.com/huhua1990/Inkcap/releases/latest)　·　[版本选择](#版本选择)　·　[隐私与安全](#隐私与安全)　·　[快捷键](#快捷键)　·　[技术栈](#技术栈)　·　[参与贡献](#参与贡献)

![Inkcap 编辑器示意图，展示箭头、编号、取色和马赛克标注](docs/assets/demo-editor.svg)

</div>

## 版本选择

**Base** 包含截图标注、置顶贴图、取色、OCR、外接 AI 和录屏。**Full** 增加剪贴板历史、常用片段和快链，文件名带 `-full-`。

正式版请从 [GitHub Releases](https://github.com/huhua1990/Inkcap/releases/latest) 下载。下表列出 v1.3.0 的实际下载大小。

| [v1.3.0 下载文件](https://github.com/huhua1990/Inkcap/releases/tag/v1.3.0) | Base | Full |
| --- | ---: | ---: |
| Windows 10 / 11 x64 · 安装版 `.exe` | 2.11 MB | 2.37 MB |
| Windows 10 / 11 x64 · 便携版 `.zip` | 2.71 MB | 3.14 MB |
| macOS · Apple 芯片 `arm64.dmg` | 3.99 MB | 4.11 MB |
| macOS · Intel 与 Apple 芯片 `universal.dmg` | 7.12 MB | 7.62 MB |

按下载大小计，1 MB = 1,000,000 字节。Inkcap 复用系统 WebView、OCR 和音视频编码器，AI 模型由本地或云端服务提供。

首次使用时，macOS 需在「隐私与安全性」中允许录屏，Windows 的设置、AI 和剪贴板面板需要 WebView2。

## 1.4.0 开发版

在 [打包工作流](https://github.com/huhua1990/Inkcap/actions/workflows/release.yml?query=branch%3Adev) 中选择成功的 `dev` 构建，登录 GitHub 后从 Artifacts 下载 `macos-assets` 或 `windows-assets`。解压后按系统和版本选择安装包，同目录有对应平台的 SHA-256 校验清单。

| 场景 | 操作 |
| --- | --- |
| 截图框选 | 拖动时按住 `Shift` 画正方形。按住空格移动选区，松开空格继续框选。 |
| 编辑标注 | 在选择模式下双击文字重新编辑。按住 `Option`（Windows 用 `Alt`）拖动标注可复制，复制编号会自动递增。 |
| 调整位置 | 选中标注后用方向键移动 1 像素，按住 `Shift` 移动 10 像素。拖动时按 `Esc` 取消移动。 |
| 置顶贴图 | 滚轮缩放，双击恢复初始大小。 |
| 剪贴板历史（Full） | 用空格分隔多个搜索词，按 `⌘1` 至 `⌘9`（Windows 用 `Ctrl`）粘贴当前结果中的对应条目。 |
| 设置 | 标签栏获得焦点后用左右方向键切换分类。编辑文件名模板时，点击变量可在光标处插入或替换选中文字。 |

截图历史在内存中保存，较早的大图会在后台压缩。缩小编辑器窗口后会释放过大的绘图缓存。设置修改在后台按顺序写入，保存失败时会显示提示并恢复已保存的配置。

## 隐私与安全

- **外接 AI**　发起请求时，Inkcap 将所选图片或文字及提示词发送到配置的服务。API 密钥存入 macOS 钥匙串或 Windows 凭据管理器。
- **剪贴板**　Full 默认监听剪贴板，历史记录以明文 JSON 和图片文件保存在本机。可暂停监听，或在清空历史时保留钉选记录。1.4.0 会在历史索引和备份写入成功后清理对应的图片文件。
- **快链**　打开含 `{clipboard}` 或 `{raw}` 的快链时，当前剪贴板文本会写入目标网址。
- **下载校验**　将文件的 SHA-256 与对应版本发布页的校验清单比对。[v1.3.0 校验清单](https://github.com/huhua1990/Inkcap/releases/download/v1.3.0/SHA256SUMS.txt)

## 快捷键

| 操作 | macOS | Windows |
| --- | --- | --- |
| 区域截图 | `⌥⌘A` | `Ctrl+Shift+A` |
| 全屏截图 | `⇧⌘1` | `Ctrl+Shift+1` |
| 置顶贴图或文字 | `F3` | `F3` |
| 识别屏幕文字 | `⌃⌥⌘O` | `Ctrl+Alt+O` |
| 开始或停止录屏 | `⌥⌘R` | `Ctrl+Shift+R` |
| 剪贴板历史（Full） | `⇧⌘V` | `Ctrl+Shift+V` |

## 剪贴板 · Full

搜索复制过的文字、图片和链接，钉选常用内容。选中截图可直接提取文字、贴到屏幕或发送给 AI。

<p align="center">
  <img src="docs/assets/clipboard-windows.png" width="740" alt="Windows 剪贴板面板预览，使用示例数据展示历史记录、片段和快链">
</p>

<details>
<summary>查看更多界面示意图</summary>

![框选、悬浮缩略卡与置顶贴图](docs/assets/demo-capture-pin.svg)

![OCR 与 AI 对话](docs/assets/demo-ai.svg)

![录屏与快剪](docs/assets/demo-record.svg)

</details>

## 技术栈

| 模块 | 技术与框架 |
| --- | --- |
| [桌面应用](crates/inkcap-app) | Rust · Tao 窗口与事件 · Tokio 异步任务 · [Wry 系统 WebView](crates/inkcap-ui-web) |
| [标注渲染](crates/inkcap-render) | tiny-skia 绘图 · 系统字体与字形缓存 · softbuffer 显示 |
| [截屏与 OCR](crates/inkcap-platform) | macOS · xcap、Vision<br>Windows · DXGI / GDI、Windows.Media.Ocr |
| [录屏](crates/inkcap-rec) | macOS · ScreenCaptureKit、AVFoundation、VideoToolbox<br>Windows · Windows Graphics Capture、Media Foundation、WASAPI |
| [剪贴板](crates/inkcap-clipboard) | serde_json 保存历史与片段 · image 生成缩略图 |
| [AI 接口](crates/inkcap-ai) | reqwest 和 rustls 处理 HTTPS 请求 · 支持流式响应 |

[系统架构图](docs/assets/architecture.svg) · [依赖与编译选项](Cargo.toml) · [锁定版本](Cargo.lock)

## 参与贡献

欢迎在 [Issues](https://github.com/huhua1990/Inkcap/issues) 提出建议或报告问题。报告问题时请附上系统版本、Inkcap 版本和复现步骤。

提交 [Pull Request](https://github.com/huhua1990/Inkcap/pulls) 前，可参考[产品设计](docs/PRD.md)，并在本机运行对应版本的测试。

<details>
<summary>构建、测试与打包</summary>

安装 Rust stable，在仓库根目录运行以下命令。

```sh
# Base
cargo build --locked --workspace --release
cargo test --locked --workspace

# Full
cargo build --locked --workspace --release --features inkcap-app/clipboard
cargo test --locked --workspace --features inkcap-app/clipboard
```

macOS 打包两个版本，追加 `--universal` 可生成通用包。

```sh
./scripts/package-macos.sh --variant all
```

Windows 在 PowerShell 中打包。生成安装程序需要 NSIS。

```powershell
./scripts/package-windows.ps1 -Variant all
```

</details>

## 许可

Inkcap 采用 [MITNC 许可](LICENSE)，允许非商业使用、修改和分发，请保留版权及许可声明。商业使用须事先取得[书面授权](https://github.com/huhua1990/Inkcap/issues)。
