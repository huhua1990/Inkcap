<div align="center">

# Inkcap

**轻如羽，快如电 — 原生 macOS 截图 · 批注 · 贴图 · OCR · 外接 AI · 硬编录屏工作台**

*Shottr-grade polish · Snipaste muscle memory · Zero Electron / FFmpeg / ONNX bloat*

[![Release](https://img.shields.io/github/v/release/huhua1990/Inkcap?style=flat-square&color=007AFF&label=Download)](https://github.com/huhua1990/Inkcap/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/macOS-Apple%20Silicon%20%2F%20Intel-000000?style=flat-square&logo=apple)](https://github.com/huhua1990/Inkcap)
[![License](https://img.shields.io/badge/License-MITNC-7C3AED?style=flat-square)](LICENSE)
[![Binary](https://img.shields.io/badge/inkcap-5.4%20MB-2ea44f?style=flat-square)](#性能实测)
[![Recorder](https://img.shields.io/badge/inkcap--rec-512%20KB-2ea44f?style=flat-square)](#性能实测)
[![Idle RSS](https://img.shields.io/badge/Idle%20RSS-%E2%89%A4%2020%20MB-brightgreen?style=flat-square)](#性能实测)

**[⬇️ 下载最新 macOS 安装包 (.dmg)](https://github.com/huhua1990/Inkcap/releases/latest)**

</div>

---

## ⚡ 系统架构（冷热分离）

![Inkcap High-Tech Architecture](docs/assets/architecture.svg)

<a id="性能实测"></a>

| 指标 | 实测 / 预算 | 关键技术 |
| :--- | :---: | :--- |
| **主程序体积** | **5.4 MB** | Rust Release + Thin LTO + Strip，零 Electron |
| **录屏子进程 (`inkcap-rec`)** | **512 KB** | 纯 macOS 系统框架，零 FFmpeg / 第三方动态库 |
| **闲置常驻内存（RSS）** | **≤ 20 MB** | 无常驻 WebView、无内置 AI 权重、无数据库 |
| **首帧冻结延迟** | **≤ 50 ms** | 抓帧直入匿名 `mmap`，窗口列表后台异步拉取 |
| **录屏成片体积** | **~1–3 MB / 分钟** | HEVC (`hvc1`) + 1× + 动态帧率 (VFR) + 长关键帧 |

---

## ✨ 核心功能实例

### 1. Shottr 级编辑器 & 矢量批注
框选松手即直进编辑器 · 浅/深色自适应 · 清晰 `AI` 徽标与细线图标 · `Tab` 复制色值 · 1:1 物理分辨率导出。

![Inkcap Editor Demo](docs/assets/demo-editor.svg)

---

### 2. 极速选区、悬浮缩略卡 & `F3` 置顶贴图
1px 十字准星 · 窗口吸附 · 11×11 放大镜取色（`C` 键）· 剪贴板图片/纯文本一键贴图（滚轮缩放 / `⌥+滚轮` 调透明度）。

![Inkcap Capture and Pin Demo](docs/assets/demo-capture-pin.svg)

---

### 3. 隐私优先外接 AI & 零包体原生 OCR
`本地服务` / `OpenAI 兼容` / `Anthropic 兼容` 三大协议 · API Key 存 Keychain · 4 大预设 + 连续追问 · 原生 `Vision` 离线识别。

![Inkcap AI Demo](docs/assets/demo-ai.svg)

---

### 4. 512 KB 原生硬编录屏 & 无损快剪 / GIF
`3-2-1` 倒计时 · 实时体积毛玻璃胶囊 · 比例自适应**零黑边**快剪窗 · MP4 无损直出 & `12fps` 去重小动图 GIF。

![Inkcap Record Demo](docs/assets/demo-record.svg)

---

## 🚀 快速开始

```bash
git clone https://github.com/huhua1990/Inkcap.git
cd Inkcap

# 编译（同时产出 target/release/inkcap 与 target/release/inkcap-rec）
cargo build --workspace --release

# 打包为 macOS 应用（dist/Inkcap.app 与 dist/Inkcap-1.2.0-arm64.dmg）
./scripts/package-macos.sh
# 如需 arm64 + x86_64 通用包：
./scripts/package-macos.sh --universal
```

> 首次打开未公证的 Ad-hoc 签名包若被拦截，可执行 `xattr -cr /Applications/Inkcap.app`；首次截图或录屏请在 **系统设置 → 隐私与安全性 → 屏幕录制** 中允许 `Inkcap`。

### 常用快捷键

| 动作 | 快捷键 | 动作 | 快捷键 |
| :--- | :---: | :--- | :---: |
| 全屏截图 | `⇧⌘1` | 剪贴板贴图 | `F3` |
| 区域截图 | `⌥⌘A` | 偏好设置 | `⌘,` |
| 屏幕录制 / 停止 | `⌥⌘R` | 编辑器取色 | `Tab` |
| 快捷文字 OCR | `⌃⌥⌘O` | 撤销 / 保存 | `⌘Z` / `⌘S` |

---

## 🗺 路线图

- [x] **V1.0 (macOS)** — 截图、Shottr 级编辑器、缩略卡、贴图、原生 Vision OCR、外接 AI
- [x] **V1.1 (macOS)** — 512 KB 独立硬编录屏子进程 `inkcap-rec`（HEVC/H.264、VFR、AAC 混音、无损快剪 & GIF）
- [x] **V1.2** — `.app` / `.dmg` 一键打包、真实 LaunchAgent 自启、GitHub Actions 自动发版
- [ ] **V1.3** — Windows 原生支持（WGC + MediaFoundation + Windows.Media.Ocr）

> 详细设计：[产品需求文档（PRD）](docs/PRD.md) · [零 CDN 交互式原型](docs/prototype/index.html)

---

## 📄 开源协议

本项目采用 **[MITNC (MIT Non-Commercial License)](LICENSE)** 协议开源：

- ✅ 允许个人学习、科研及**非商业用途**的自由使用、修改与分发（请保留版权声明）。
- 🚫 **未经作者书面授权，禁止用于任何商业用途**（如售卖、闭源商业集成或收费服务）。商业授权请通过 [GitHub Issues](https://github.com/huhua1990/Inkcap/issues) 联系。

---

<div align="center">

<img src="docs/assets/inkcap-mascot.png" alt="Inkcap Mascot" width="160" />

**觉得这只小蘑菇还挺能打？**

**点个 ⭐ Star 投喂它一点墨水吧，它会努力长得更轻、更快、更可爱！(｡•̀ᴗ-)✧**

</div>
