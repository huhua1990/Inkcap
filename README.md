<div align="center">

# Inkcap

**极轻、极快、原生级体验的本地截图 · 批注 · 贴图 · 离线 OCR · 外接 AI · 硬编录屏工作台**

*Shottr-grade macOS polish · Snipaste muscle memory · Zero Electron / FFmpeg / ONNX bloat*

[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/macOS-Apple%20Silicon%20%2F%20Intel-000000?style=flat-square&logo=apple)](https://github.com/huhua1990/Inkcap)
[![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=flat-square)](#开源协议)
[![Binary](https://img.shields.io/badge/inkcap-5.4%20MB-2ea44f?style=flat-square)](#性能指标与体积实测)
[![Recorder](https://img.shields.io/badge/inkcap--rec-512%20KB-2ea44f?style=flat-square)](#性能指标与体积实测)
[![Idle RSS](https://img.shields.io/badge/Idle%20RSS-%E2%89%A4%2020%20MB-brightgreen?style=flat-square)](#性能指标与体积实测)

</div>

---

## 为什么做 Inkcap？

现有的桌面截图工具往往陷入两难：要么轻快但缺少 OCR / AI / 录屏，要么功能堆满却打包了上百 MB 的运行时和常驻浏览器进程。

**Inkcap** 采用 **Rust + 原生系统框架** 的「冷热分离」架构：高频热路径（抓屏、选区、批注、贴图）100% 走原生窗口与 `tiny-skia` 矢量渲染；低频冷路径（设置页、流式 AI 浮窗、硬编录屏）全部**按需创建、用完即销**，把常驻开销压到极致。

- **无 Electron / Chromium**：菜单栏常驻零 WebView 进程
- **无 FFmpeg**：录屏直走 macOS `ScreenCaptureKit + VideoToolbox` 硬编，子进程仅 **512 KB**
- **无内置 AI 权重 / ONNX**：OCR 走系统原生 `Vision`，大模型统一通过外部协议按需接入
- **零账号 · 零遥测 · 默认零外联**：纯本地运行，API Key 加密存入系统 Keychain

---

## 性能指标与体积实测

| 指标 | 数值 / 预算 | 实现保障 |
| :--- | :--- | :--- |
| **主程序体积（Release）** | **5.4 MB** | `lto = "thin"`, `opt-level = "s"`, `strip = true` |
| **录屏子进程体积（`inkcap-rec`）** | **512 KB** | 仅链接 macOS 系统框架，无第三方动态库 |
| **闲置常驻内存（RSS）** | **≤ 20 MB** | 无常驻 WebView、无内置模型、无本地数据库 |
| **首帧冻结延迟** | **≤ 50 ms** | 抓帧直入匿名 `mmap`，窗口列表后台异步拉取 |
| **AI 浮窗 / 设置页 / 录屏闲置开销** | **0 MB** | 关窗即销毁 WebView，停录导出后子进程立即退出回收 |
| **常规 UI / 代码录屏体积** | **~1–3 MB / 分钟** | 默认 HEVC (`hvc1`) + 1× 逻辑分辨率 + VFR + 长关键帧 |
| **开源依赖合规** | **0 GPL / AGPL** | 全工作区遵循 `MIT OR Apache-2.0` |

---

## 核心功能

### 1. 极速截图与 Shottr 级编辑器
- **多种捕获模式**：全屏截图、区域框选（1px 十字准星）、窗口自动吸附、重复上次选区、活动窗口截图、延迟截图（3s / 5s）。
- **像素级操控**：选区八点微调、方向键 `1px`（`+Shift` `10px`）精细移动、放大镜实时取色（`HEX` / `RGB` 一键复制）。
- **丝滑工作流**：支持**框选松手即直进编辑器**或弹出轻量**悬浮缩略卡**（一键复制 / 保存 / 贴图 / OCR / 问 AI / 编辑）。
- **矢量批注与清爽 UI**：矩形/椭圆、箭头、画笔/荧光笔、马赛克/模糊、文字、自增步骤序号、撤销/重做；浅/深色自适应、`8×8pt` 透明棋盘格、取色圆环（`Tab` 复制）、物理分辨率 1:1 无损导出。
- **保存优化**：支持 `Auto (PNG/JPEG)` 智能格式、保存时缩小为 `1×`、自定义文件名模板占位符（`%Y/%m/%d/%H/%M/%S/%w/%h/%seq`）。

### 2. 桌面贴图（Pin to Screen）
- 选区一键贴图，或全局热键 `F3` 直接将剪贴板中的**图片或纯文本/代码片段**钉在屏幕最前。
- 拖拽摆放、滚轮自由缩放、`⌥ + 滚轮` 实时调节透明度。
- 右键完整菜单：复制 / 另存 / 系统 OCR / 问 AI / 重置 100% / 关闭。

### 3. 零包体原生离线 OCR
- 直接调用 macOS 原生 **`Vision`** 框架，安装包增量 **0 MB**、常驻内存 **0 MB**。
- 支持简中 / 繁中 / English / 日本語 / 自动识别，以及一键**自动去除多余换行**。

### 4. 隐私优先的外接 AI 工作台
- **三大简洁协议**：**本地服务**（Ollama / LM Studio 等，免 Key）、**OpenAI 兼容**（Chat 协议，覆盖 OpenAI / Gemini / DeepSeek / 通义 VL 等）、**Anthropic 兼容**（Messages 协议，覆盖 Claude 等）。
- **密钥与隐私**：API Key 加密存储于 macOS Keychain，`config.toml` 不落明文；支持发图前先打码，发图前自动等比压缩长边（1024 / 1568 / 2048 px）。
- **即点即问**：内置 4 个高频预设（翻译成中文 / 提取表格与代码 / 公式转 LaTeX / 解释报错），按需弹出流式 `Inkcap AI` 浮窗，支持 Markdown、一键复制代码、连续追问与随时停止；关窗即销毁。

### 5. 极小体积原生硬编录屏（`inkcap-rec`）
- **独立子进程隔离**：基于 `ScreenCaptureKit + AVAssetWriter + VideoToolbox`，通过 `SCContentFilter` 排除自身边框与 HUD，绝不录进画面。
- **专为「体积小」优化**：
  - 默认 **HEVC (`hvc1`)** 硬编（设置中可切换 **H.264** 高兼容模式）；
  - 默认 **1× 逻辑分辨率**（可选保留 2× Retina）+ **按画面变化动态帧率 (VFR)** + 长关键帧间隔（`fps × 5`）；
  - 3 档画质预设：`极小` / `均衡（默认）` / `清晰`；
  - 音频支持系统内录与麦克风（macOS 15+）实时混音至单轨 **AAC 64 kbps**（默认双关，按需在启动胶囊或录制中一键开关）。
- **顺手闭环**：`3-2-1` 倒计时（可关闭）→ 穿透红虚线框 + 框外毛玻璃迷你胶囊（计时、**实时文件体积**、音频开关、暂停/继续、停止）→ 原生 `AVPlayer` **首尾快剪窗**：
  - **MP4**：`Passthrough` **无损直出**，秒级裁剪不二次压缩；
  - **GIF**：自动限 `12 fps` + 最大宽 `800 px` + 静态帧去重，生成小体积动图；
  - **复制文件**写入临时缓存目录并复制文件到剪贴板（不污染保存目录，24h 自动清理），**保存并退出**写入 `~/Pictures/Inkcap/`（可选自动复制）。

---

## 架构设计

```mermaid
flowchart LR
    subgraph Hot["热路径 (原生常驻 · ≤20MB)"]
        APP["inkcap-app<br/>托盘 / 全局热键 / 事件循环"]
        CORE["inkcap-core<br/>mmap 帧缓冲 / 状态机 / 矢量场景 / 配置"]
        PLAT["inkcap-platform<br/>macOS 桥接 / Vision OCR / Keychain"]
        RENDER["inkcap-render<br/>tiny-skia 矢量图标 / Overlay / 编辑器 / 缩略卡"]
    end

    subgraph Cold["冷路径 (按需拉起 · 闲置 0MB)"]
        WEB["inkcap-ui-web<br/>wry 设置窗 / 流式 AI 浮窗"]
        AI["inkcap-ai<br/>OpenAI / Anthropic SSE 适配器"]
        REC["inkcap-rec (512KB)<br/>ScreenCaptureKit + VideoToolbox + 快剪"]
    end

    APP --> CORE
    APP --> PLAT
    APP --> RENDER
    APP -. 按需创建 / 关窗销毁 .-> WEB
    APP -. 主动触发时请求 .-> AI
    APP -. 录屏时 spawn / 导出即退 .-> REC
```

### Workspace 模块一览

| Crate | 职责 |
| :--- | :--- |
| `crates/inkcap-core` | 匿名 `mmap` 帧缓冲、几何吸附、矢量批注与撤销栈、截图状态机、配置与命名模板、内存历史 |
| `crates/inkcap-platform` | 跨平台抽象 Trait、macOS Objective-C ARC 桥接（窗口样式、菜单栏 `Edit` 快捷键、Vision OCR、Keychain） |
| `crates/inkcap-render` | 纯 `tiny-skia` 矢量图标库、Shottr 风格选区 Overlay、编辑器窗口、悬浮缩略卡与导出编码器 |
| `crates/inkcap-ai` | 发图压缩预处理、OpenAI 兼容 / Anthropic / Gemini SSE 流式客户端 |
| `crates/inkcap-ui-web` | 按需创建的 `wry` 偏好设置面板（6 标签页动态高度）与流式 AI 问答浮窗 |
| `crates/inkcap-rec` | 独立 macOS 原生硬编录屏子进程（倒计时、胶囊 HUD、HEVC/H.264、AAC 混音、首尾快剪与 GIF 导出） |
| `crates/inkcap-app` | 主程序 `inkcap`：菜单栏托盘、全局热键冲突检测、贴图管理、编辑器与录屏子进程调度 |

---

## 快速开始

### 环境要求
- macOS（推荐 macOS 14+，麦克风直采需 macOS 15+）
- Rust `1.80+` 与 Xcode Command Line Tools（`xcode-select --install`）

### 编译与运行

```bash
git clone https://github.com/huhua1990/Inkcap.git
cd Inkcap

# 运行单元测试
cargo test --workspace

# Release 编译（同时产出 target/release/inkcap 和 target/release/inkcap-rec）
cargo build --workspace --release

# 启动（菜单栏常驻，无 Dock 图标）
./target/release/inkcap
```

> 首次使用截图或录屏时，请在 **系统设置 → 隐私与安全性 → 屏幕录制** 中允许终端 / `inkcap`。

---

## 默认快捷键

| 动作 | macOS 默认 | 说明 |
| :--- | :---: | :--- |
| 全屏截图 | `⇧⌘1` | 支持自定义接管系统快捷键 |
| 区域截图 | `⌥⌘A` | 1px 十字准星 / 窗口吸附 |
| 屏幕录制 / 停止录制 | `⌥⌘R` | 独立子进程硬编 + 首尾快剪 |
| 快捷文字 OCR | `⌃⌥⌘O` | 框选后直接离线识别并复制 |
| 剪贴板贴图 | `F3` | 支持图片与纯文本置顶 |
| 偏好设置 | `⌘,` | 在设置页中可自由录制/清除热键 |
| 编辑器内取色 / 撤销 / 保存 | `Tab` / `⌘Z` / `⌘S` | `Esc` 可配置自动复制/保存 |

---

## 路线图

- [x] **V1.0 (macOS)**：极速截图、Shottr 级编辑器、悬浮缩略卡、贴图、原生 Vision OCR、按需外接 AI、6 标签页设置面板
- [x] **V1.1 (macOS)**：独立子进程 `inkcap-rec` 原生硬编录屏（HEVC/H.264、VFR、AAC 混音、实时体积 HUD、无损快剪与小体积 GIF）
- [ ] **V1.2**：macOS `.app` / `.dmg` 一键打包与签名脚本、公证发布
- [ ] **V1.3**：Windows 平台实现（WGC + MediaFoundation + Windows.Media.Ocr + Credential Manager）

---

## 相关文档

- [产品需求与架构设计文档（PRD）](docs/PRD.md)
- [交互式 UI 原型（零 CDN，浏览器直接打开）](docs/prototype/index.html)

---

## 开源协议

本项目基于 **MIT** 或 **Apache-2.0** 双协议开源（由你任选其一）。欢迎 Star、Issue 与 PR！
