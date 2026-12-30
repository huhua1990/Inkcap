# Inkcap 局域网零云端双向采集与互传（`inkcap-share`）方案设计文档

> **版本**：v1.6.1 · 原生直传与浏览器共享
> **更新日期**：2026-12-30
> **关联文档**：[Inkcap PRD](PRD.md) · [剪贴板方案设计](CLIPBOARD_DESIGN.md)
> **目标形态**：独立 crate `crates/inkcap-share` + 独立 Cargo feature `lan-share`（不强依赖 `clipboard`），由 `inkcap-app` 的 `full` 聚合打包；Base 独立验证依赖与权限隔离

---

## 1. 概述、目标与硬性约束

### 1.1 设计目标

在坚守 Inkcap「轻量、瞬时、纯本地、零云端」基因的前提下，解决以下两类高频跨端痛点，并与现有截图、录屏、贴图、Vision OCR、外接 AI 与剪贴板形成完整闭环：

1. **Mac / Windows ↔ 手机（iOS / Android）**：手机浏览器**免装 App 扫二维码**直连（URL 片段内含一次性令牌免输口令），秒级互传截图、录屏、文本、手机拍照与多文件，替代微信文件传输助手。
2. **Mac / Windows ↔ 另一台电脑（Windows / Mac / Linux）**：另一台电脑浏览器**零安装访问书签短址**（如 `http://<hostname>.local:7890` 或局域网 IP）并输入面板上的 **4 位动态 PIN** 秒连，支持双向收发文字与最高 `2 GiB` 大文件。
3. **跨平台核心复用**：`crates/inkcap-share` 基于纯 Rust（`tokio` + Hyper HTTP/1.1 + SSE，桌面 UI 由 `inkcap-ui-web` 使用 `wry` 承载）构建，**原生跨 macOS 与 Windows**，仅需按平台区分网卡过滤、防火墙引导、默认快捷键与文件定位命令。

### 1.2 四条设计约束

| 约束 | 实施与验收重点 |
| --- | --- |
| Base 隔离 | 仅 Full 启用两项扩展并写入 macOS 本地网络用途说明。两项扩展也可各自构建。 |
| 按需启动、内存优先 | 开启会话才监听。关闭后释放窗口、连接与临时资源。文件流式收发，原图直接落盘，按需解码。 |
| 可信局域网 | HTTP 明文传输，局域网内可能被监听或篡改。扫码和 4 位 PIN 控制加入权限，无法提供链路加密。仅在可信网络向可信设备展示二维码或 PIN。 |
| 多设备共享 | 同一会话的所有已认证设备均可浏览和下载双向历史，包括加入前的内容。轮换凭据可断开旧设备，已下载的副本仍由各设备保留。远端聚焦收发，贴图、OCR 与问 AI 由桌面端触发。 |

### 1.3 明确不做（反臃肿边界）

- ❌ 不做公网中继、内网穿透、云端暂存或账号体系；
- ❌ 不在 V1 做常驻后台监听服务或常驻托盘端口（V2 预留按需发现协议）；
- ❌ 不在远端网页塞入 OCR/AI/贴图选择开关等复杂交互；
- ❌ 不引入重型第三方 Web 框架或 GPL 组件，避免二进制膨胀与协议合规风险；
- ❌ **V2 不做兼容第三方传输协议（如 LocalSend v2 协议适配）**，保持协议栈极简单一、自主可控；
- ❌ 不自研独立 iOS / Android 手机 App，不做微信小程序、WebDAV 磁盘挂载与蓝牙传输。

---

## 2. 双形态打包与多模块 Feature 治理升级（Base vs Full）

### 2.1 Cargo Feature 依赖与传递矩阵

| Crate | Feature 定义 | 启用 `lan-share` / `full` 时的变化 | 未启用（Base 包）状态 |
| :--- | :--- | :--- | :--- |
| `crates/inkcap-share` | 新增独立 crate | 编译会话与认证管理、网卡探测、流式 HTTP/1.1 服务、SSE 推送、SVG 二维码生成、临时文件清理、远端单页 HTML | **不参与编译** |
| `crates/inkcap-core` | `lan-share = []` | `AppConfig` 增加 `#[cfg(feature = "lan-share")] #[serde(default)] pub lan_share: LanShareConfig` | 字段不编译；读取 Full 生成的 `config.toml` 时自动忽略 `[lan_share]` 段 |
| `crates/inkcap-ui-web` | `lan-share = ["inkcap-core/lan-share"]` | 编译 `SharePanelHandle` 与内嵌 `assets/share_panel.html`；`settings.html` 按初始化标志注入「局域网互传」页签 | **不打入 `share_panel.html`**，设置页无「局域网互传」页签 |
| `crates/inkcap-app` | `default = []`<br>`clipboard = [...]`<br>`lan-share` 连接 share、core、platform、render、ui-web<br>`full = ["clipboard", "lan-share"]` | 挂载 `ShareController`、全局热键（默认 `⇧⌘L`）、托盘入口以及编辑器/录屏快剪/剪贴板的发送入口 | 依赖树排除两个可选 crate 和相关 feature |
| `crates/inkcap-rec` | `lan-share = []`、`full = ["lan-share"]` | 快剪导出发送入口，打包时显式启用 | 隐藏发送入口 |
| `crates/inkcap-platform` | `lan-share = ["clipboard"]` | 复用系统剪贴板桥接，不依赖 `inkcap-clipboard` 历史服务 | 默认关闭 |

`inkcap-share` 自身依赖 `inkcap-core/lan-share`。配置位于 `inkcap_core::config::LanShareConfig`，通过 `AppConfig.lan_share` 访问。缺省字段使用默认值，Base 读取时忽略未知段。保存设置时保留其他构建的配置段，由 `saving_preferences_preserves_sections_from_other_builds` 测试覆盖。

### 2.2 打包与 CI

`.github/workflows/ci.yml` 与 `release.yml` 在 macOS 和 Windows 上都调用 `bash scripts/test-features.sh`。先用 `cargo tree` 检查默认的 `inkcap-app` 和 `inkcap-rec` 依赖树，再运行四组锁定依赖的工作区测试。

| 形态 | 测试时排除的成员 | 显式启用的 feature |
| --- | --- | --- |
| Base | `inkcap-clipboard`、`inkcap-share` | 无 |
| 仅剪贴板 | `inkcap-share` | `inkcap-app/clipboard` |
| 仅互传 | `inkcap-clipboard` | `inkcap-app/lan-share,inkcap-rec/lan-share` |
| Full | 无 | `inkcap-app/full,inkcap-rec/full` |

直接测试整个 workspace 会选中 `inkcap-share`，通过 Cargo feature 合并启用 core 的互传配置，无法单独证明 Base 隔离。

- `scripts/package-macos.sh` 分别构建主程序与录屏子进程，Full 对两者传 `--features full`。签名前仅向 Full 的 `Info.plist` 写入 `NSLocalNetworkUsageDescription`，检查 Base 无此键。发布 arm64 与 universal 两种 DMG。
- `scripts/package-windows.ps1` 分别为两个程序启用对应的 `full`，生成 x64 ZIP 与 NSIS 安装程序。两平台均以 `-full-` 区分全量包，发布时合并校验值到 `SHA256SUMS.txt`。

### 2.3 依赖与体积预算

复用 Tokio 运行时，使用 Hyper 1 的 HTTP/1.1 server、`hyper-util` 与 `http-body-util` 处理协议和流式请求体。`if-addrs` 枚举网卡，`qrcode` 仅启用 SVG。依赖许可按 `deny.toml` 检查。原定同架构 Release 主程序相对仅剪贴板构建增量 ≤ 350 KB 是预算，实测结果见第 7.4 节。

---

## 3. 系统架构与模块拆分

本节和第 6 节描述设计目标。下图使用 macOS 的快捷键与文件操作举例，Windows 对应操作见第 5.1 节。

### 3.1 总体架构图

```mermaid
flowchart TD
    subgraph TRIG["桌面触发入口 (仅 Full / lan-share)"]
        TRAY["托盘菜单 (局域网互传 ⇧⌘L)"]
        HK["全局热键 ⇧⌘L"]
        EDIT["截图编辑器「局域网发送」"]
        REC["录屏快剪 inkcap-rec「局域网发送」"]
        CLIP["剪贴板面板 ⌘L (共存时)"]
    end

    subgraph CTRL["协调层 (crates/inkcap-app/src/share_ctrl.rs)"]
        SC["ShareController (会话生命周期 · 空闲超时 · 剪贴板/联动调度)"]
    end

    subgraph CORE["独立互传核心 (crates/inkcap-share)"]
        NET["网卡探测与优先端口绑定 (7890 顺延)"]
        AUTH["认证与限流 (qr_token / 4位PIN / Cookie / 轮换)"]
        HTTP["流式 HTTP/1.1 服务 (128 KiB 分块 · Range 续传)"]
        SSE["SSE 实时事件推送 (新条目 / 会话关闭)"]
        QR["纯 Rust SVG 二维码生成器"]
        TMP["会话临时文件与 .part 清理器"]
    end

    subgraph UI["按需交互层"]
        MACUI["桌面端 SharePanelHandle (800x560 wry · 关窗销毁)"]
        WEBUI["远端浏览器单页 HTML (手机扫码 / 电脑短址+PIN)"]
    end

    subgraph LINK["现有 Inkcap 原生联动层 (零改动复用)"]
        PB["系统剪贴板 (默认自动写入文本，图片可选)"]
        PIN["PinManager (置顶贴图)"]
        OCR["NativeOcr (Vision 离线识别)"]
        AI["AiPopoverHandle (问 AI)"]
        FS["~/Downloads/Inkcap-Share/ & Finder 定位"]
    end

    TRIG --> SC
    SC --> NET
    SC --> HTTP
    SC --> QR
    SC --> TMP
    SC <--> MACUI
    HTTP <--> AUTH
    HTTP <--> SSE
    HTTP <-->|"流式读写"| FS
    HTTP <-->|"局域网 HTTP"| WEBUI
    SSE -.->|"实时刷新"| WEBUI
    SC --> PB
    MACUI -->|"复制 / 贴图 / OCR / AI / 定位"| LINK
```

### 3.2 受影响的 Workspace Crate 与文件清单

| 路径 | 类型 | 归属 | 职责说明 |
| :--- | :--- | :--- | :--- |
| `crates/inkcap-share/Cargo.toml` | 新建 | `lan-share` | 独立局域网互传 crate |
| `crates/inkcap-share/src/lib.rs` | 新建 | `lan-share` | 统一对外导出、会话、条目与传输状态 |
| `crates/inkcap-share/src/net.rs` | 新建 | `lan-share` | IPv4 网卡探测、过滤虚拟网卡、`hostname.local` 获取、优先端口顺延绑定 |
| `crates/inkcap-share/src/auth.rs` | 新建 | `lan-share` | 128-bit `qr_token`、4 位动态 PIN、Cookie 校验、IP 限流锁定、SVG 二维码与凭据轮换 |
| `crates/inkcap-share/src/server.rs` | 新建 | `lan-share` | 基于 Tokio + Hyper 的流式 HTTP/1.1 服务、`Range` 续传、SSE 广播、128 KiB 分块落盘 |
| `crates/inkcap-share/src/fs_util.rs` | 新建 | `lan-share` | 文件名安全净化（防路径穿越）、重名 `(1)` 后缀、`.part` 与会话临时目录清理 |
| `crates/inkcap-share/src/tests.rs` | 新建 | `lan-share` | 回环测试覆盖登录、收发、Range、超时与清理 |
| `crates/inkcap-share/src/assets/remote_web.html` | 新建 | `lan-share` | 内嵌零 CDN 远端极简收发单页网页（压缩后目标 < 25 KB，手机/桌面自适应） |
| `crates/inkcap-core/Cargo.toml` & `src/config.rs` | 修改 | Base/Full | 新增 `lan-share` feature 及 `LanShareConfig`（双向兼容 `config.toml`） |
| `crates/inkcap-ui-web` 的 `build.rs`、`src/lib.rs`、`src/share.rs` | 修改 | Base/Full | 新增 `lan-share` feature 与 `SharePanelHandle` |
| `crates/inkcap-ui-web/src/assets/share_panel.html` | 新建 | `lan-share` | 桌面端 `800×560` 双栏互传浮窗（二维码/短址/PIN/拖放区/联动收发流） |
| `crates/inkcap-ui-web/src/assets/settings.html` | 修改 | Base/Full | 在 `lan-share` 启用时注入「局域网互传」独立页签 |
| `crates/inkcap-app/Cargo.toml` | 修改 | Base/Full | 新增 `lan-share` 与 `full = ["clipboard", "lan-share"]` feature |
| `crates/inkcap-app/src/share_ctrl.rs` | 新建 | `lan-share` | 整合会话启停、空闲重置、系统剪贴板写回、Pin/OCR/AI/Finder 联动 |
| `crates/inkcap-app/src/main.rs` / `tray.rs` / `hotkeys.rs` / `editor_window.rs` | 修改 | Base/Full | 通过 `#[cfg(feature = "lan-share")]` 极薄接入入口与事件分发 |
| `crates/inkcap-rec` 的 Cargo feature 和快剪窗口 | 修改 | Base/Full | 互传构建且主进程传入 `--lan-share` 时，快剪窗回传导出文件路径至主进程发起发送（Base 隐藏按钮） |
| `scripts/package-*`、`scripts/test-features.sh` 与 CI / Release 工作流 | 修改 | Base/Full | `full` 切换为 `--features full`、仅 `full` 注入本地网络 plist 描述、四路 CI 测试 |

---

## 4. 数据模型、配置结构与存储策略

### 4.1 核心 Rust 数据结构

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LanShareConfig {
    pub enabled: bool,                    // Full 包默认 true（仅控制功能可用性，平时不监听端口）
    pub hotkey: String,                   // macOS "Shift+Super+L"，Windows "Control+Shift+L"
    pub quick_paste_hotkey: String,       // 默认空，用户主动录制后直接发送剪贴板
    pub preferred_port: u16,              // 默认 7890（冲突自动顺延）
    pub idle_timeout_secs: u64,           // 默认 600（10 分钟无传输自动关闭）
    pub save_dir: String,                 // 默认 "~/Downloads/Inkcap-Share"
    pub max_file_size_mb: u64,            // 默认 2048（2 GiB）
    pub auto_copy_received_text: bool,    // 收到文本自动写 系统剪贴板
    pub auto_copy_received_image: bool,   // 默认 false，按需解码
    pub save_received_image_to_disk: bool,// 默认 true，原始字节保存到 save_dir
}
```

#### `inkcap_share` 对外接口（签名示意）

```text
#[derive(Clone)]
pub struct Session { /* 共享同一会话状态 */ }

pub enum Event { Changed, Progress, Received(String), Stopped }

impl Session {
    pub fn start(config: LanShareConfig, ip: Option<String>,
        notify: impl Fn(Event) + Send + Sync + 'static) -> Result<Session, String>;
    pub fn stop(&self);
    pub fn drain(&self);
    pub fn rotate(&self);
    pub fn rebind(&self, ip: String) -> Result<(), String>;
    pub fn progress(&self) -> serde_json::Value;
    pub fn snapshot(&self) -> serde_json::Value;
    pub fn text(&self, id: &str) -> Option<String>;
    pub fn path(&self, id: &str) -> Option<PathBuf>;
    pub fn add_text(&self, text: String) -> Result<(), String>;
    pub fn add_folder(&self, path: PathBuf) -> Result<(), String>;
    pub fn remove(&self, ids: &[String]) -> Result<(), String>;
    pub fn disconnect(&self, id: &str) -> Result<(), String>;
    pub fn add_file(&self, path: PathBuf) -> Result<(), String>;
    pub fn temp_dir(&self) -> PathBuf;
}
```

调用方在 Tokio 运行时内同步启动，绑定失败直接返回错误。`Changed` 通知刷新，只有远端成功上传触发 `Received(id)`，本地添加条目不会触发自动复制。`stop` 请求立即停止，`drain` 等待已有传输完成。监听器与连接关闭、临时目录清理后发出 `Stopped`。`rotate` 更换凭据。未落盘截图可在 `temp_dir()` 下写临时 PNG 后调用 `add_file`。

切换网卡时，`rebind` 先绑定新地址，成功后更新凭据、断开旧连接，保留会话记录和临时原件。有传输进行时拒绝切换。传输期间按 200 ms 节拍检查进度变化，`Progress` 触发 `progress()` 只返回剩余秒数和传输列表，避免反复序列化二维码与历史记录。桌面设置页和互传面板在构建时压缩，打开时按需解压。

`snapshot()` 仅供桌面面板，字段如下。

| 字段 | 含义 |
| --- | --- |
| `url`、`hostname`、`ips`、`ip` | 当前完整 URL、可选主机名完整 URL、候选 IP 字符串数组、选中 IP |
| `pin`、`qr`、`clients`、`remaining` | 保留前导零的四位字符串、编码 `URL#t=token` 的 SVG 字符串、连接数、剩余秒数 |
| `items` | 最新在前。每项有 `id`、`kind`（`image/file/text`）、`direction`（`inbound/outbound`，以桌面为准）、`name`（文件名或摘要）、`byte_size`、`created_at`（Unix 毫秒） |
| `transfers` | 每项有 `name`、`done`、`total`（字节）、`direction` |

远端只取 `items` 数组。正文和文件按 ID 获取，绝对路径、凭据和图片像素留在桌面端。

### 4.2 存储与文件生命周期策略

| 数据类别 | 存放位置 | 读写方式 | 会话结束后行为 |
| :--- | :--- | :--- | :--- |
| **远端传来的文件** | `~/Downloads/Inkcap-Share/`（先写随机命名的 `.part` 临时文件，完整接收后以防覆盖方式发布） | 分块流式写入 | **永久保留**；传输中断自动删除 `.part` |
| **远端传来的图片** | 默认按上传原始字节保存至 `save_dir`，关闭保存时使用会话临时文件 | 保存与自动复制独立。默认只记录元数据和路径，复制、贴图、OCR 等操作按需解码 | 正式文件保留，临时文件随会话清理 |
| **桌面分享的本地文件** | 引用原路径 | 按请求打开、定位与流式读取 | 保留源文件 |
| **未保存截图 / 剪贴板图** | `Session::temp_dir()` | 写临时 PNG 后流式下载 | 传输结束且会话关闭后清理 |
| **会话记录** | 内存中的条目元数据、路径与有上限的文本 | SSE 通知刷新列表 | 关闭后释放 |

以约 128 KiB 为流式读写缓冲目标，按下游读写速度施加背压。上传、下载各自允许 2 个活动传输和 8 个排队请求。单会话最多保存 512 条记录、累计 16 MiB 文本，避免整文件缓冲、Base64 原图和列表批量解码。

互传列表仅显示类型、文件名、大小和来源。文字内容在复制时读取，图片在用户主动复制、编辑、贴图、转 PNG、OCR、AI 或开启自动复制时解码。取消桌面和网页的预览、缩略图生成与 JPEG 缓存。原图默认落盘，手动复制。


**文件名安全净化规则**：剥离 `/`、`\`、`..` 及控制字符；保留 UTF-8 中文名并截断过长文件名（≤ 200 字节）；若目标已存在同名文件，自动追加 ` (1)`、` (2)` 后缀避免静默覆盖。

---

## 5. 核心子系统详细设计

### 5.1 局域网地址探测与固定优先端口策略

1. **固定优先端口（方便另一台电脑收藏书签）**：
   - 传入 `Some(ip)` 时校验其属于候选列表，失效则报错。`None` 选择首选地址。只绑定 `<选中 IPv4>:<preferred_port>`（默认 `7890`）；
   - 若端口被占用，按 `preferred_port + 1` 至 `+ 20` 依次重试；仍全部失败则回退系统随机端口 `0` 并在桌面面板提示实际端口。
2. **智能网卡枚举与跨平台适配**：
   - 读取系统网络接口，筛选处于 Up 状态的 IPv4 RFC1918 私网地址（`10.x`、`172.16–31.x`、`192.168.x`）；
   - **macOS**：优先物理 Wi-Fi / 有线网卡（`en0`、`en1`），自动排除 `lo0`、`utun*`（VPN）、`awdl*`、`llw*`、`bridge*`、`docker*`、`vmnet*`；
   - **Windows**：优先 `Wi-Fi` / `Ethernet` / `以太网`，自动排除 `vEthernet (WSL)`、`Hyper-V`、`VMware`、`Tailscale`、`WireGuard` 等虚拟网卡；
   - **二维码强制使用局域网 IPv4**（规避部分安卓设备不支持 `.local` 解析）；`<hostname>.local:<port>` 仅作为电脑端浏览器辅助书签展示；
   - 默认热键与系统动作按平台映射：快捷键 macOS `Shift+Super+L` / Windows `Control+Shift+L`；文件定位 macOS `open -R` / Windows `explorer /select,`；
   - 桌面端面板支持下拉切换不同网卡 IP，切换时重新绑定所选地址，按实际端口更新 URL 和二维码，设备重新加入。

### 5.2 安全认证与防滥用机制

- **扫码**。二维码编码 `http://<ip>:<port>/#t=<token>`。片段只在浏览器解析，页面读取后用 `history.replaceState` 清除，再向 `/api/auth/qr` 提交会话令牌（128 位随机值）。扫码成功即更新二维码，下一台设备扫描面板上的新码。已加入设备继续使用各自的 Cookie。HTTP 请求体仍是明文。
- **手动加入**。打开面板上的 IP 地址或可解析的主机名地址，按字符串提交 4 位 PIN。按来源 IP 限流，连续失败 5 次锁定 60 秒（`429`）。
- **会话授权**。认证成功后发放 `HttpOnly; SameSite=Strict` Cookie。校验 Host 及浏览器请求来源，限制跨站操作。桌面端主动轮换二维码令牌和 PIN 时撤销已有 Cookie，关闭旧 SSE，重新认证后才能继续访问。

### 5.3 Hyper HTTP/1.1 与 SSE

成功返回 2xx。受保护路由未登录或凭据失效返回 `401`。登录接口使用 JSON。

| 方法与路径 | 鉴权 | 请求与响应 |
| --- | :---: | --- |
| `GET /` | 公开 | 内嵌收发页，支持扫码与 PIN 登录 |
| `POST /api/auth/qr` | 公开 | `{"token":"…"}` |
| `POST /api/auth/pin` | 公开 | `{"pin":"0482"}`，保留前导零 |
| `GET /api/me` | 必选 | 当前设备显示名和主机名 |
| `POST /api/nickname` | 必选 | JSON 字段 `name`，1 至 32 个字符 |
| `POST /api/direct/offer` | 原生 | 请求接收确认，提交设备和文件元信息 |
| `POST /api/direct/send` | 原生 | 单次授权、固定长度的流式上传 |
| `GET /api/archive?ids=id1,id2` | 必选 | 选择文件、图片，流式下载 ZIP |
| `GET /api/items` | 必选 | 第 4.1 节的 `items` 数组，最新在前 |
| `GET /api/events` | 必选 | `text/event-stream`，命名事件 `item_added`、`item_removed`、`items_changed`、`session_closed`，可选的 `client_count` 提示连接数变化。心跳仅保活 |
| `POST /api/upload/text` | 必选 | UTF-8 纯文本，单条上限 1 MiB |
| `POST /api/upload/file` | 必选 | 原始文件体，`X-File-Name` 为 URL 编码文件名，`X-File-Kind` 取 `image` 或 `file`，附 `Content-Type` 与 `Content-Length` |
| `GET /api/download/:id` | 必选 | 按 ID 返回正文或流式文件，文件支持单段 `Range` |

浏览器用 `xhr.send(file)` 直接发送文件，由浏览器设置长度，使用 `upload.onprogress` 显示进度并支持取消。服务端校验声明长度和实际字节数，超限返回 `413`，中断清理 `.part`。**上传失败从头重发**。每个任务使用随机 `X-Upload-Id`。同一设备凭据下重试使用原 ID，已完成返回 204，处理中返回 409。网页保留失败任务供单项或批量重试，刷新网页后需要重新选择文件。

**下载可续传**。完整下载返回 `200`，有效的 `Range: bytes=start-end` 返回 `206` 和 `Content-Range`，不可满足的区间返回 `416`。在同一有效会话内按文件偏移读取，浏览器原生下载大文件。命令行客户端也需先认证并携带 Cookie。

### 5.4 与现有 Inkcap 能力的联动设计

#### 桌面 → 远端（5 个轻量入口）
1. **托盘菜单 & 全局热键（默认 `⇧⌘L`）**：按需启动临时会话并弹出桌面端互传面板；会话已在运行时直接聚焦面板。
2. **截图编辑器工具栏**：在 `full` / `lan-share` 编译下于动作区新增轻量「局域网发送」按钮，将当前合成 PNG 写入会话临时目录并拉起面板。
3. **录屏快剪窗（`inkcap-rec`）**：通过「局域网发送」导出动作，将生成的 MP4 / GIF 文件路径通过既有子进程通信回传 `inkcap-app`，主进程直接以 `add_file` 引用原文件。
4. **剪贴板面板（仅当 `clipboard` 与 `lan-share` 共存时）**：选中任意历史条目按 `⌘L` 或点右键「局域网发送」推入当前会话。
5. **互传面板直接投喂**：支持拖拽多个文件或文件夹到整个窗口，或直接按 `⌘V` 粘贴当前剪贴板文本/图片/文件。

#### 远端 → 桌面（极简自动承接 + 一键高阶联动）
1. **收到文本**：`auto_copy_received_text == true` 时立即写入 系统剪贴板（若同时开启 `clipboard` 扩展，正常收录供后续复用）；面板条目提供「复制」「问 AI」「再次发送」。
2. **收到图片**：默认保存原图，显式开启 `auto_copy_received_image` 后才自动解码写入系统剪贴板；面板条目提供一键：
   - **复制图片**
   - **置顶贴图**（复用 `PinManager::add_pin`）
   - **Vision OCR**（复用 `NativeOcr` 离线识别并复制文字）
   - **问 AI**（复用 `AiPopoverHandle` 图文预设浮窗）
   - **在 Finder 中显示**（仅已落盘时可用）
3. **收到文件**：流式直写 `save_dir` 并在完成后弹出轻量系统反馈；面板条目提供「在 Finder 中显示」「复制路径」「再次转发」。
4. **空闲超时保护**：登录成功或实际收发数据时刷新空闲计时。SSE 心跳、列表刷新与面板倒计时均不续期。仅有空闲连接时默认 600 秒后结束会话。

### 5.5 v1.5.0 会话与传输增强

- 桌面面板支持置顶、位置和大小记忆、拖放、多选移除、清空记录、文件定位与右键操作。隐藏会释放窗口并保留会话，托盘显示运行状态。打开会话时每 15 秒检查网卡变化，启用发现且无传输时，原地址失效且原网卡仅有一个可选新地址就自动重新绑定，更新二维码和 PIN。其他情况由用户选择地址。
- 浏览器按平台和浏览器识别默认名称，重名追加编号。自定义昵称保存在浏览器本地。主机可单独撤销设备授权，终止该设备的 SSE 与活跃传输。其他设备保留连接。记录展示来源，移除记录会广播列表变化。临时原件由共享引用管理，最后一个引用释放后清理。
- 桌面文件夹先在会话目录打包为 ZIP，保留子目录和空目录。目录层级上限 64，最多 10,000 个条目，名称总量上限 2 MiB，生成文件受当前单文件上限约束。遇到链接或特殊文件会中止打包。浏览器使用目录选择器，`X-Folder-Id` 标识批次，`X-File-Path` 传递编码后的相对路径，每个文件占一条记录，路径最多 32 层目录、2,048 个 UTF-8 字节。浏览器只提交文件，空目录会被省略。
- 批量 ZIP 下载只接受当前会话文件和图片 ID。采用存储模式，重名条目自动区分。阻塞线程打包，最多排队两个缓冲块，断连后停止生产。动态 ZIP 需重新下载，桌面提前生成的文件夹 ZIP 支持 Range。
- 手机端的相机、相册和文件入口由浏览器与系统提供。图片通过下载操作获取原图。网络中断时退避重连，回到前台同步列表。桌面图片可送入编辑器再发送，或通过系统解码后另存 PNG。
- 服务端保存前检查目录和剩余空间。权限不足返回 403，空间不足返回 507。按命名规则和排他锁清理遗留上传临时文件。

### 5.6 V2 原生直传

两台 Full 客户端打开互传面板后，通过 Rust `mdns-sd` 在选定的 IPv4 接口广播并浏览 `_inkcap-share._tcp.local.`。TXT 包含版本 `ver=1`、主机名 `device` 和会话随机标识 `fp`。仅列出同一子网的其他设备，最多 64 台。标识用于区分同名设备，不验证设备身份。HTTP 明文仅适用于可信局域网。

- mDNS 实例和主机名使用 128 位随机数的小写十六进制编码，避免重发时名称大小写不匹配。TXT 增加 `hello=1` 表示支持握手。旧版本继续使用 mDNS 解析和撤销事件。
- 新版发现线索通过 `POST /api/direct/hello` 验证。请求携带协议版本、会话标识、设备名、平台、实际 HTTP 端口和回查标志。接收端只向 TCP 来源 IP 的声明端口回查一次。只有同一子网的有效应答才进入列表，按会话标识和地址去重。握手与文件授权独立。面板可见期间，验证记录满 120 秒后再检查，失败移除。
- 面板打开和刷新时向当前子网广播地址的 UDP 17890 端口发送查询。列表为空时在约 1 秒、3 秒补发。对端以单播回复实际 HTTP 端口。隐藏后若允许后台接收，仅响应查询。UDP 端口冲突时其他发现方式仍可用。
- 「刷新」重新发起 mDNS 浏览、UDP 查询和已知地址验证。「手动添加」接受 IPv4、IPv4:端口或相应 HTTP 根地址，默认端口 7890。系统缓存目录 `Inkcap/recent-peers.json` 仅记录最近 10 个已验证地址和时间戳，30 天过期。启动时仅重试当前子网地址，同时最多验证两个地址，单次限时 1 秒。设置环境变量 `INKCAP_DISCOVERY_DEBUG=1` 可查看发现日志。
- 选择「关闭」时停止搜索和广播，拒绝新的原生直传请求，保留扫码和 PIN 共享。默认隐藏面板时停止发现并释放窗口，浏览器会话仍按原空闲策略运行。选择限时或始终允许发现后，隐藏期间保留广播，停止主动浏览。在「设置 → 局域网互传 → 允许发现」保存偏好，限时从启动会话或修改选项时起算，到期拒绝新的原生请求，已开始的传输结束后停止会话。选择「整个会话期间」时，结束会话即停止发现。
- 发送目标默认为「会话共享」，加入会话的设备均可查看内容。选择单台设备后，每个文件或文本单独发起请求。目录先打包为 ZIP。目标离线时需重新选择，发送失败不会自动发布到共享区。
- 接收端仅取得元信息，使用系统原生弹窗确认，最多 5 个待处理请求，30 秒内未确认则拒绝。同意后发放绑定来源 IP、文件名、类型、长度的单次令牌，30 秒有效。接收端列表标记直传来源，浏览器列表、下载和 ZIP 入口均排除直传内容。
- 浏览器和原生共用每方向 2 个活跃任务及 8 个排队名额。原生发送使用 Hyper HTTP/1 客户端，文件按 128 KiB 分块，接收复用临时文件、原子落盘和同名避让。取消时中断相应连接。
- [iOS 分享菜单模板](shortcuts/README.md) 通过 `X-Inkcap-Pin` 上传单个文件或文本，复用现有 PIN 失败限流，保存为接收端私有条目。使用时需输入当前地址与 PIN。

---

## 6. 双端 UI 交互规范

### 6.1 桌面端独立轻量浮窗（默认 `800 × 560`，最小 `640 × 460`，按需 `wry`）

视觉复用 [settings.html](../crates/inkcap-ui-web/src/assets/settings.html) CSS Design Tokens（自适应浅/深色、系统字体、零 CDN），关闭窗口即停止会话并销毁 WebView（若当前有活跃文件传输，弹出轻量确认条避免误断）：

- **左栏（连接与投喂区，宽 ~250px）**：
  - SVG 二维码（供手机扫码免密直连）
  - 电脑访问短址（`<hostname>.local:<port>` 或 IP）+ 网卡下拉切换 + 一键复制按钮
  - 大号 **4 位动态 PIN** 徽标 +「刷新口令 & 断开设备」小按钮
  - 虚线拖放 / `⌘V` 粘贴投喂区
  - 底部：已连接设备数、空闲倒计时与「停止会话」按钮
- **右栏（双向收发流）**：
  - 按时间倒序展示收发类型、文件名、大小和来源
  - 活跃上传/下载实时显示字节进度条与速率
  - 悬停或选中条目直接显示轻量联动按钮：`复制` / `贴图` / `OCR` / `问 AI` / `Finder 显示`

### 6.2 远端浏览器网页（手机 & 桌面响应式单页 HTML）

严格坚持**极简纯收发**，单文件内嵌压缩后目标 < 25 KB，零外部 CDN：

- **未认证视图**：居中卡片仅包含 Inkcap 图标 + 提示文字 + 4 位大号数字格（自动提交校验）。
- **已认证视图**：
  - 顶部发送区：简洁文本框 +「发送」按钮；紧邻大按钮「拍照 / 选图」（手机自动唤醒相册/相机）与「选文件」（支持多选与桌面端拖拽）；活跃传输时显示原生进度条与「取消」按钮。
  - 下方收发流：按时间倒序展示本会话双向条目；文本一键复制，图片支持下载，文件一键下载（大文件走浏览器原生下载管理器）。

### 6.3 托盘与设置页整合

- **托盘菜单**（仅 `lan-share` 启用时展示）：新增 `局域网互传`（右对齐 `⇧⌘L`），原有菜单项零改动。
- **偏好设置窗口**（仅 `lan-share` 启用时新增「局域网互传」独立页签）：
  - 总开关（关闭立即停当前会话并注销热键）
  - 全局快捷键录制 pill（默认 `⇧⌘L`）
  - 优先端口（默认 `7890`）与空闲自动关闭时间（默认 `10 分钟`）
  - 默认接收目录（默认 `~/Downloads/Inkcap-Share`）与单文件上限（默认 `2048 MiB`）
  - 自动复制文字（默认开）、自动复制图片（默认关）、保存接收原图（默认开）三个独立开关

---

## 7. 分阶段实施计划、关键 macOS 风险点与验收测试清单

### 7.1 分阶段实施计划

| 阶段 | 主要交付内容 | 依赖关系 |
| :--- | :--- | :--- |
| **Phase 1：骨架与 Feature 隔离** | 新建 `crates/inkcap-share`（会话模型、网卡、认证、文件管理、二维码与单测）；在 `core` / `ui-web` / `app` 配齐 `lan-share` 与 `full` feature 门控 | 无 |
| **Phase 2：流式 HTTP/1.1 + SSE 服务** | 实现 `server.rs`（路由、Cookie、PIN 限流、`Range` 续传、128 KiB 分块上传、`.part` 原子落盘与清理、活跃传输重置空闲超时） | Phase 1 |
| **Phase 3：双端 UI 实现** | 编写零 CDN 远端 `remote_web.html` 与 桌面端 `share_panel.html` / `SharePanelHandle`；扩展 `settings.html`「局域网互传」页签 | Phase 2 |
| **Phase 4：主程序与入口联动** | 新增 `crates/inkcap-app/src/share_ctrl.rs`；极薄接入托盘、热键、剪贴板自动写入、Pin/OCR/AI/Finder 联动，以及编辑器、录屏快剪、剪贴板面板发送入口 | Phase 3 |
| **Phase 5：打包脚本与 CI 升级** | 两平台主程序和录屏子进程同步选择版本，Full 专属本地网络权限说明，四路测试及 Base 隔离检查 | Phase 4 |
| **Phase 6：全面测试与基线实测** | 运行四形态编译测试、体积与 RSS 对比、2 GB 大文件流式峰值测试与跨设备真机验收 | Phase 5 |

### 7.2 关键跨平台（macOS / Windows）风险点与规避策略

| 风险点 | 潜在影响 | 规避策略 |
| :--- | :--- | :--- |
| **macOS 15 本地网络权限拦截** | 首次监听或收发局域网流量时可能被系统静默阻断 | 仅在 Full 包注入 `NSLocalNetworkUsageDescription`；首次启动会话触发系统弹窗时在面板给出清晰引导 |
| **Windows Defender 防火墙首次放行** | 首次监听选定网卡时可能弹出系统防火墙授权框，误点取消将导致局域网设备连不上 | Windows 面板「连不上？」提示中给出专用网络入站放行引导；未来安装包可按需写入专用网络入站规则 |
| **企业 / 公共 Wi-Fi AP 隔离** | 同 Wi-Fi 下手机与电脑彼此无法互通 | 面板展示「连不上？」轻提示：建议改用手机热点或检查路由器 AP 隔离开关 |
| **VPN / 多虚拟网卡选错 IP** | 二维码生成了 `utun*` / `WSL` / `Tailscale` 等虚拟 IP 导致无法访问 | 按平台规则过滤虚拟网卡并优先物理 Wi-Fi/以太网；二维码强制用 IPv4；提供 IP 下拉手动切换并实时重绘 |
| **iOS Safari 拍照 HEIC / 超大图** | macOS 易处理；Windows 未装 HEIF 扩展时系统可能无法解码 HEIC 写剪贴板 | 保留收到的原始文件，按需调用平台解码器，解码失败时仍可下载原图 |
| **传输中断或关闭窗口误断大文件** | 留下半成品垃圾文件或让传到 90% 的大文件前功尽弃 | 写入 `.part` 异常断开即自动删除；存在活跃传输时关闭面板弹出轻量「后台传完 / 立即断开」确认 |

### 7.3 验收测试清单

- **自动化测试**：
  - `net.rs`：端口占用顺延逻辑、私网 IPv4 过滤与虚拟网卡排除；
  - `auth.rs`：`qr_token` 鉴权、4 位 PIN 正确/错误路径、5 次失败 IP 锁定 60s、一键轮换使旧 Cookie 失效；
  - `fs_util.rs`：路径穿越（`../../etc/passwd`、`\`、控制字符）净化、重名 `(1)` 递增、`.part` 清理；
  - `server.rs` / `tests.rs`：文本上传/下载、流式分块上传、超 `max_file_size_mb` 返回 `413` 并删 `.part`、`Range` 断点续传返回 `206`、SSE 事件广播；
  - 四形态编译与单测：`base` / 仅 `clipboard` / 仅 `lan-share` / `full` 均需通过。
- **体积与内存验收目标及测量方法**
  - 2 GiB 回环测试默认忽略，可单独执行 `cargo test --locked -p inkcap-share large_transfer -- --ignored --nocapture`。该测试验证传输路径，应用 RSS 与跨设备吞吐量需另测。
  - 在相同硬件、工具链、架构与构建参数下对照改造前 Base、当前 Base、仅剪贴板和 Full，分别记录主程序、录屏子进程和安装包字节数。验证 Base 的依赖树、资源及 plist。
  - 冷启动稳定后记录 RSS，分别测未开启、空闲连接、2 GiB 文件收发、超大图接收与主动解码、关闭后回落。单列 WebView 与子进程，记录并发数、峰值和测试时长。Full 闲置 RSS 目标 ≤ 20 MB，文件流式传输内存应与缓冲区和并发数相关，避免随文件大小线性增长。
  - 核对会话启动前和关闭后的进程监听端口，验证指定网卡与实际端口。以上预算和验收项均需附平台、版本及采样结果后才可作为实测结论。
- **端到端跨设备手动验收**：
  1. iPhone / Android 扫码免密进入极简网页，拍照/发文字/发多文件秒到 Mac；
  2. Windows / 另一台 Mac 浏览器输入 `<hostname>.local:7890` + 4 位 PIN 成功连入，与手机同时查看同一列表。验证下载 Range 续传、上传中断清理和整文件重发；
  3. 确认默认收到文本自动复制、收到图片保留原始字节且剪贴板内容不变，分别切换两个图片开关，Mac 面板内点击「置顶贴图 / Vision OCR / 问 AI / Finder 显示」全部可用；
  4. 从截图编辑器、录屏快剪窗、剪贴板面板（`⌘L`）推入内容并可在手机/电脑端正常下载；
  5. 一键「刷新口令 & 踢出设备」后旧设备立即需要重新认证；
  6. 仅保留 SSE 心跳至超时，另测主动关闭及等现有传输完成后停止，确认监听端口关闭、会话临时目录已清理、WebView 已销毁。

### 7.4 v1.4.1 开发基线（2026-12-30）

开发中工作区快照，版本 1.4.1，macOS 27.0.1 arm64，Rust 1.95.0。使用同一临时副本的 Release 配置构建。主程序取 Cargo 输出（打包签名前），DMG 取脚本生成的 Ad-hoc 签名包。单位均为字节。

| 构建 | 主程序 | arm64 DMG |
| --- | ---: | ---: |
| Base | 5,486,704 | 3,930,231 |
| 仅剪贴板 | 6,413,472 | 未打包 |
| Full | 6,783,248 | 4,310,617 |

Full 主程序较仅剪贴板增加 **369,776 字节**（约 361.1 KiB），超过 350 KB 预算。同环境下，改动前 Base 主程序为 5,518,128 字节，本次减少 31,424 字节。两份 DMG 均通过 SHA-256、磁盘映像及应用签名校验，挂载检查确认仅 Full 包含本地网络用途说明。

- macOS 四组测试分别通过 58 项（Base）、75 项（仅剪贴板）、80 项（仅互传）、98 项（Full）。另外单独运行 Release `large_transfer`，2 GiB 回环上传用时 1.749 秒，下载含逐块校验用时 1.013 秒。
- 独立 Release 测试进程连续启停 50 次，逐次检查端口释放与临时目录清理。随后以单客户端顺序上传、下载并校验 2 GiB 文件，每约 50 ms 采样一次，共 30 次。服务进程 RSS 起始 7,376 KiB、采样峰值 8,112 KiB、末次 6,912 KiB。此测量仅覆盖回环服务进程。
- 两个独立 Chromium 浏览器上下文连接同一回环服务，验证一次性二维码令牌登录、四位 PIN 登录、中文文本与多文件同步、轮换凭据后重新进入登录页。
- Windows x64 MSVC 目标的 Full 主程序、录屏组件及相关测试代码通过 `cargo check` 交叉检查。Windows 运行与安装、手机真机扫码、实际 Wi-Fi 吞吐、桌面主程序与 WebView 的完整 RSS 仍待实测。

### 7.5 v1.5.0 本地验证记录（2026-12-30）

macOS ARM64 Release，Rust 1.95.0。本机回环以 2 GiB 单文件依次上传、下载并逐块校验。每种缓冲区各测一次，服务进程 RSS 每约 50 ms 采样，以下为选型时的开发快照。

| 缓冲区 | 上传耗时 | 下载含校验 | 采样峰值相对起始增量 |
| --- | ---: | ---: | ---: |
| 64 KiB | 1.071 s | 0.723 s | 784 KiB |
| 128 KiB | 0.809 s | 0.497 s | 1,376 KiB |
| 256 KiB | 0.998 s | 0.364 s | 2,448 KiB |

选择 128 KiB。最终版本单独运行 `large_transfer`，上传 0.641 秒，下载含校验 0.501 秒。另一轮浏览器联调后的服务进程采样为 15,776 → 16,592 KiB（峰值），增量 816 KiB。实际无线网络速度取决于设备和路由器。

- 四种构建测试通过次数依次为 Base 58、仅剪贴板 75、仅互传 98、Full 116。Windows x64 MSVC 目标通过 Full 和相关测试代码交叉检查，待 Windows 真机运行。
- 两个独立 Chromium 上下文连接同一服务，通过扫码令牌、PIN、修改昵称、上传失败重试、嵌套目录、缩略图、批量 ZIP、单独撤销和轮换。另用 8 个客户端同时提交 4 个上传和 4 个下载任务，核对下载内容、ZIP 校验值及内层中文路径。手机相机、锁屏及跨 Wi-Fi 切换仍待真机测试。
- 主程序体积为 6,977,920 字节，同环境仅剪贴板构建为 6,397,040 字节，增加 580,880 字节，超过 350 KB 预算。远端单页构建时压缩后为 13,627 字节。
- 隔离的 Full 开发快照关闭剪贴板监听和全局快捷键，使用回环服务与不可见原生 WebView。连续 100 次打开、等待页面就绪、关闭。主进程 RSS 初始 76,464 KiB，首次关闭 90,928 KiB，第 40 次关闭 98,864 KiB，第 100 次关闭 94,672 KiB，3 秒后仍为 94,672 KiB。样本包含加载的框架和共享页，未计入独立 WebKit 进程。主进程 RSS 高于 20 MB 目标。可见窗口和大图编辑时的整机峰值待实测。

### 7.6 v1.6.0 开发版验证记录

- macOS ARM64 的 Base、仅剪贴板、仅互传、Full 组合累计通过 369 次测试。Windows x64 MSVC 通过交叉编译检查，尚待 Windows 实机验证。
- Release 下执行 `cargo test --locked --release -p inkcap-share -- --ignored --test-threads=1 --nocapture`。两个 mDNS 实例在回环接口完成发现与撤销。浏览器协议上传、下载校验和原生直传均完成 2 GiB 测试。该轮原生直传耗时 1.45 秒。
- 单独再次运行原生大文件测试，约每 50 ms 采样一次 RSS，共 54 次。发送、接收及两个 mDNS 实例在同一测试进程内，采样峰值 10,512 KiB。文件为稀疏测试文件，接收端校验长度，另有小文件逐字节校验。该数据仅用于回环传输路径，无法推算桌面端整体内存或实际 Wi-Fi 速度。
- Chromium、WebKit 通过模拟 IPC 的目标选择、剪贴板发送、拖放目标、取消及接收时限测试。macOS 原生弹窗通过接收、拒绝和 30 秒超时验证。跨机器传输、系统拖放和 iOS 分享菜单仍需实机验收。
