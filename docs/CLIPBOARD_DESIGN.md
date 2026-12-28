# Inkcap 剪贴板工具（Clipboard / Snippets / Quicklinks）方案设计文档

> **版本**：v1.0 Design Spec
> **更新日期**：2026-12-29
> **关联文档**：[Inkcap PRD](PRD.md)
> **目标形态**：通过 Cargo Feature（`clipboard`）支持 **Base 基础包（默认，零新增）** 与 **Full 全量包（完整三层能力）** 双形态打包

---

## 1. 概述、目标与硬性约束

### 1.1 设计目标

在保持 Inkcap 现有「轻量、瞬时、纯本地」体验的前提下，参照 Raycast 的剪贴板工作流模型，为 Inkcap 新增可选的三层剪贴板能力，并与 Inkcap 原生 AI、Vision OCR 及置顶贴图深度联动：

1. **Clipboard History（剪贴板历史）**：自动采集文本（识别链接 / Email / 颜色）、图片、文件列表；支持模糊搜索、类型筛选、Pin 钉选（免淘汰）、就地编辑先改再贴、转存为 Snippet、发送至 Inkcap AI、图片一键 Vision OCR、置顶贴图。
2. **Snippets（文本片段与全局展开）**：支持面板内搜索插入、行内增删改、关键词全局自动展开（默认建议配合 `;` 或 `!` 前缀防误触），内置 `{clipboard}` / `{date}` / `{time}` / `{cursor}` 占位符。
3. **Quicklinks（剪贴簿驱动快捷跳转）**：支持面板内搜索触发与增删改，使用 `{clipboard}`（自动 URL 编码）与 `{raw}` 占位符拼接目标网址或 URI Scheme 并交由系统打开。

### 1.2 三条硬性红线

| 约束 | 具体要求 | 保障手段 |
| :--- | :--- | :--- |
| **1. 零侵入现有功能** | 截图、编辑器、缩略卡、`F3` 贴图、录屏 `inkcap-rec`、托盘「最近历史 (`0/10`)」`MemoryHistory` 均保持原样，交互与行为零变化 | 独立 crate + 独立数据目录 + 独立全局快捷键（`⇧⌘V`）+ 独立菜单与设置页签 |
| **2. 极简与低内存** | 零 SQLite 依赖；全量包开启且闲置时 RSS 增量 **≤ 1 MB**（整体仍守住 **≤ 20 MB** 红线）；关闭总开关时真零占用 | 轻量 JSON 索引 + 图片原图/缩略图落盘按需懒加载 + `wry` WebView 隐藏 20 秒自动销毁 + 关闭总开关时彻底停线程/释放内存/卸载钩子 |
| **3. 双形态编译打包** | 打包时支持产出只含原有功能的 **Base 基础包** 与包含剪贴板全套能力的 **Full 全量包** | Cargo `clipboard` feature 编译期彻底裁剪；`scripts/package-macos.sh --variant base\|full\|all` 与 CI 同步产出 |

### 1.3 明确不做（反臃肿边界）

- ❌ 不引入 SQLite / RocksDB / 全文搜索引擎等嵌入式数据库；
- ❌ 不做跨设备云同步、账号体系、卡片式视觉时间轴；
- ❌ 不做 App 级排除黑名单管理 UI 或正则敏感信息拦截引擎（极简遵循 macOS 隐私标记 + 一键暂停监听/清空历史）。

---

## 2. 双形态打包与编译期裁剪方案（Base vs Full）

### 2.1 Cargo Feature 依赖与传递设计

新增独立 crate `crates/inkcap-clipboard`，在 Workspace 各相关 crate 中以显式 `clipboard` feature 控制编译期裁剪，`inkcap-app` 保持 `default = []`：

| Crate | Feature 定义 | 启用 `clipboard` 时的变化 | 未启用（Base 包）状态 |
| :--- | :--- | :--- | :--- |
| `crates/inkcap-clipboard` | 新增独立 crate | 编译数据模型、哈希去重、FIFO 淘汰、JSON 原子存储、占位符引擎、Quicklink 编码器 | **不参与编译** |
| `crates/inkcap-core` | `clipboard = []` | `AppConfig` 增加 `#[serde(default)] pub clipboard: ClipboardConfig`（或独立反序列化兼容字段，见下） | 字段不存在或被忽略，读取 Full 生成的 `config.toml` 不报错 |
| `crates/inkcap-platform` | `clipboard = []` | 编译 `src/macos/clipboard_bridge.m`（`NSPasteboard` 扩展读写、`CGEventTap`、辅助功能检测、事件注入）并在 `build.rs` 条件链接 `ApplicationServices` | **不编译 Obj-C 桥接文件，不链接额外符号** |
| `crates/inkcap-ai` | 默认支持 | `AiRequest` 的 `image` 字段调整为 `Option<AiImagePayload>`，兼容纯文本流式对话（零额外依赖） | 现有图文调用路径不变 |
| `crates/inkcap-ui-web` | `clipboard = []` | 编译 `ClipboardPanelHandle` 与内嵌 `assets/clipboard_panel.html`；`settings.html` 注入「剪贴板」页签 | **不打入 `clipboard_panel.html` 资源**，设置页不显示「剪贴板」页签 |
| `crates/inkcap-app` | `default = []`<br>`clipboard = ["dep:inkcap-clipboard", "inkcap-core/clipboard", "inkcap-platform/clipboard", "inkcap-ui-web/clipboard"]` | 挂载剪贴板管理器、后台监听、快捷键、托盘入口及 `AppEvent` 分支 | **0 字节额外代码、0 字节额外资源、0 字节额外内存** |

**`config.toml` 双向兼容策略**：
- `AppConfig` 上使用 `#[serde(default)]` 读取配置（`toml` 反序列化默认忽略未知键，无 `deny_unknown_fields`）。
- 用户先使用 Full 包写入 `[clipboard]` 段后切回 Base 包，Base 包可正常加载其余配置且不会报错或崩毁；切回 Full 包时若 `[clipboard]` 缺失则自动回填 `ClipboardConfig::default()`。

### 2.2 打包脚本与 CI 发版矩阵

`scripts/package-macos.sh` 新增 `--variant base|full|all` 参数（默认值：`base`）：

| `--variant` | 构建命令 | DMG 产物命名 | 说明 |
| :--- | :--- | :--- | :--- |
| `base`（默认） | `cargo build --workspace --release` | `Inkcap-{VERSION}-{ARCH}.dmg` | 基础包，与历史版本 100% 一致，零新增体积与内存 |
| `full` | `cargo build --release -p inkcap-app --features clipboard && cargo build --release -p inkcap-rec` | `Inkcap-{VERSION}-full-{ARCH}.dmg` | 全量包，含完整剪贴板 / 片段 / 快链与 AI/OCR/贴图联动 |
| `all` | 依次执行 `base` 与 `full` | 同时产出上述两套 DMG + 各自 `.sha256` | 便于本地与 CI 一次性验证双形态 |

同步更新 `.github/workflows/release.yml`：
- 测试阶段分别执行：
  - `cargo test --workspace`（验证 Base 形态）
  - `cargo test -p inkcap-clipboard -p inkcap-app --features inkcap-app/clipboard`（验证 Full 形态）
- 构建阶段调用 `--variant all` 产出 `arm64` 与 `universal` 共 4 个 DMG 包及统一 `SHA256SUMS.txt`：
  - `Inkcap-{VERSION}-arm64.dmg` / `Inkcap-{VERSION}-universal.dmg`
  - `Inkcap-{VERSION}-full-arm64.dmg` / `Inkcap-{VERSION}-full-universal.dmg`
- 注：`inkcap-rec` 独立硬编录屏子进程在两种形态下均保持不变（512 KB）。

---

## 3. 系统架构与模块拆分

### 3.1 总体架构图（冷热分离 + 按需销毁）

```mermaid
flowchart TD
    subgraph BG["后台监听层 (仅 Full 且 enabled=true 时运行)"]
        PB["NSPasteboard changeCount 轮询 (350ms)"]
        ET["CGEventTap 全局监听 (仅已授权且开启自动展开)"]
        HK["全局热键 Shift+Cmd+V"]
    end

    subgraph CORE["核心状态与存储层 (crates/inkcap-clipboard)"]
        SVC["ClipboardManager (状态协调与去重/淘汰)"]
        IDX["轻量内存元数据索引 (200条 < 100 KB)"]
        DISK["磁盘持久化 (~/Library/Application Support/Inkcap/clipboard/)"]
        TPL["Snippet 占位符引擎 & Quicklink 编码器"]
    end

    subgraph UI["按需 UI 层 (crates/inkcap-ui-web)"]
        PANEL["ClipboardPanelHandle (隐藏 20s 自动销毁 -> 0 MB)"]
        SET["SettingsWindowHandle (剪贴板页签)"]
    end

    subgraph LINK["现有 Inkcap 原生联动层 (零改动复用)"]
        AI["AiPopoverHandle + inkcap-ai (扩展纯文本流)"]
        OCR["NativeOcr (macOS Vision 离线识别)"]
        PIN["PinManager (置顶贴图)"]
        SYS["系统 open / 模拟 Cmd+V (AXIsProcessTrusted)"]
    end

    PB -->|"变化 & 非隐私标记 & 非内部写回"| SVC
    ET -->|"命中关键词 (非 Inkcap 前台)"| TPL
    TPL -->|"展开文本 + 占位符"| SYS
    SVC --> IDX
    SVC -->|"防抖原子写"| DISK
    DISK -.->|"打开面板按需懒加载缩略图/原图"| PANEL
    HK -->|"记录原前台 PID"| PANEL
    PANEL <-->|"IPC 消息"| SVC
    SET <-->|"配置变更 / 开关启停"| SVC
    PANEL -->|"回车直贴 / 降级复制"| SYS
    PANEL -->|"发送 AI"| AI
    PANEL -->|"图片识别"| OCR
    PANEL -->|"置顶贴图"| PIN
    PANEL -->|"打开快链"| SYS
```

### 3.2 受影响的 Workspace Crate 与文件清单

| 路径 | 类型 | 归属 | 职责说明 |
| :--- | :--- | :--- | :--- |
| `crates/inkcap-clipboard/Cargo.toml` | 新建 | Full | 独立剪贴板逻辑 crate |
| `crates/inkcap-clipboard/src/lib.rs` | 新建 | Full | 对外导出统一接口与单元测试 |
| `crates/inkcap-clipboard/src/model.rs` | 新建 | Full | `ClipboardEntry`、`ClipboardKind`、`Snippet`、`Quicklink`、`ClipboardConfig` 定义 |
| `crates/inkcap-clipboard/src/classify.rs` | 新建 | Full | 内容分类（Files / Image / Color / Link / Email / Text）与哈希去重 |
| `crates/inkcap-clipboard/src/store.rs` | 新建 | Full | JSON 原子落盘、防抖保存、FIFO 淘汰、孤儿文件清理、图片/缩略图按需读写 |
| `crates/inkcap-clipboard/src/snippet.rs` | 新建 | Full | 关键词匹配缓冲与 `{clipboard}` / `{date}` / `{time}` / `{cursor}` 占位符解析 |
| `crates/inkcap-clipboard/src/quicklink.rs` | 新建 | Full | Quicklink `{clipboard}` URL Percent-encode 与 `{raw}` 拼接 |
| `crates/inkcap-core/Cargo.toml` & `src/config.rs` | 修改 | Base/Full | 新增 `clipboard` feature 及 `#[cfg(feature = "clipboard")]` 配置字段（双向兼容） |
| `crates/inkcap-ai/src/provider.rs` & 各 adapter | 修改 | Base/Full | `AiRequest` 支持 `image: Option<AiImagePayload>` 以兼容纯文本对话 |
| `crates/inkcap-platform/Cargo.toml` & `build.rs` | 修改 | Base/Full | 新增 `clipboard` feature，条件编译 `clipboard_bridge.m` 并链接 `ApplicationServices` |
| `crates/inkcap-platform/src/macos/clipboard_bridge.m` | 新建 | Full | `NSPasteboard` 隐私标记检查、文件/图片/来源 App 读取、`CGEventTap`、`AXIsProcessTrusted`、合成按键注入 |
| `crates/inkcap-platform/src/macos/clipboard_ext.rs` | 新建 | Full | 上述 Obj-C 桥接的安全 Rust 封装 |
| `crates/inkcap-ui-web/Cargo.toml` & `src/lib.rs` | 修改 | Base/Full | 新增 `clipboard` feature 与 `ClipboardPanelHandle`（支持显示/隐藏/销毁 TTL） |
| `crates/inkcap-ui-web/src/assets/clipboard_panel.html` | 新建 | Full | 零 CDN 剪贴板/片段/快链统一浮窗（双栏预览 + 就地编辑 + 浅/深色自适应） |
| `crates/inkcap-ui-web/src/assets/settings.html` | 修改 | Base/Full | Full 形态下注入「剪贴板」独立页签（通过初始化标记显隐控制，Base 零可见入口） |
| `crates/inkcap-app/Cargo.toml` | 修改 | Base/Full | 定义 `default = []` 与 `clipboard` feature 传递链 |
| `crates/inkcap-app/src/clipboard_ctrl.rs` | 新建 | Full | 整合轮询线程、WebView 20s TTL 生命周期、热键、直贴、Snippet 展开、AI/OCR/Pin 联动 |
| `crates/inkcap-app/src/main.rs` / `tray.rs` / `hotkeys.rs` | 修改 | Base/Full | 通过 `#[cfg(feature = "clipboard")]` 极薄接入事件、托盘菜单与快捷键 |
| `scripts/package-macos.sh` | 修改 | Base/Full | 新增 `--variant base\|full\|all`（默认 `base`） |
| `.github/workflows/release.yml` | 修改 | Base/Full | 增加 Full 测试与 `base` + `full` 双形态发版构建 |

---

## 4. 数据模型、本地存储与内存预算

### 4.1 磁盘目录结构

统一存放于 `~/Library/Application Support/Inkcap/clipboard/`（首次启用时创建）：

```text
~/Library/Application Support/Inkcap/clipboard/
├── history.json          # 仅存元数据与文本索引（不含图片二进制）
├── snippets.json         # 用户文本片段列表
├── quicklinks.json       # 用户快捷跳转列表
├── blobs/
│   └── <entry_id>.png    # 原图（单图落盘上限 10 MB；超过则降采样/压缩或跳过）
└── thumbs/
    └── <entry_id>.jpg    # 240px 缩略图（JPEG 质量 ~75%，打开面板按需懒加载）
```

> 说明：Base 包完全不创建或读写该目录。

### 4.2 核心 Rust 数据结构

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardKind {
    Text,
    Link,
    Email,
    Color,
    Image,
    Files,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,                 // 单调时间戳 + 短随机后缀
    pub kind: ClipboardKind,
    pub content_hash: String,       // 内容哈希（用于去重）
    pub preview: String,            // 列表展示摘要（截断至前 160 字符）
    pub text: Option<String>,       // Text/Link/Email/Color 的完整文本
    pub files: Option<Vec<String>>, // Files 类型的绝对路径列表
    pub color_hex: Option<String>,  // Color 类型归一化后的 HEX 值（用于色卡展示）
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub byte_size: u64,             // 原图或文本字节数
    pub source_app: Option<String>, // 来源应用名称
    pub source_bundle_id: Option<String>,
    pub pinned: bool,               // 钉选状态（免受淘汰）
    pub created_at: i64,            // Unix 毫秒时间戳（复制或再次复制时刷新）
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub keyword: String,            // 如 ";addr" 或 "!mail"
    pub content: String,            // 支持 {clipboard} / {date} / {time} / {cursor}
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quicklink {
    pub id: String,
    pub name: String,
    pub template: String,           // 如 "https://jira.example.com/browse/{clipboard}"
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardConfig {
    pub enabled: bool,              // 默认 true（Full 包）
    pub hotkey: String,             // 默认 "Shift+Super+V"
    pub max_history: usize,         // 默认 200（范围 20..=2000）
    pub max_images: usize,          // 默认 30（范围 5..=200）
    pub max_image_mb: usize,        // 默认 10（范围 1..=50）
    pub snippet_auto_expand: bool,  // 默认 true
    pub panel_idle_ttl_secs: u64,   // 默认 20（WebView 隐藏后自动销毁秒数）
}
```

### 4.3 内存控制、去重与淘汰机制

- **哈希去重**：新条目计算 `content_hash`（文本用 UTF-8 哈希，文件用排序路径哈希，图片用解码/原始字节哈希）。命中已存在条目时，不新增记录，仅刷新 `created_at`、更新来源 App 并移至顶部，**保留原有 `pinned` 状态**。
- **FIFO 淘汰**：
  - 每次写入后检查非 Pin 条目数量：总条数超过 `max_history`（默认 200）或图片数量超过 `max_images`（默认 30）时，从最旧的非 Pin 条目开始移除；
  - `pinned == true` 的条目豁免淘汰；
  - 移除条目或执行清空历史时，同步删除对应 `blobs/<id>.png` 与 `thumbs/<id>.jpg`。
- **孤儿文件清理**：启动加载时扫描 `blobs/` 与 `thumbs/`，自动删除未被 `history.json` 引用的残留文件。
- **原子落盘与写防抖**：所有 JSON 更新通过防抖窗口（约 300ms）合并，先写入同目录 `.tmp` 文件再执行原子 `rename`，避免崩溃损坏索引。
- **单图上限策略**：写入图片前检测大小；若 PNG 超过 `max_image_mb`（默认 10 MB），优先尝试按比例压缩/降采样至上限内；仍超限或编码失败则跳过采集并记录 warn 日志。
- **总开关关闭时的彻底回收流程（`enabled: true -> false`）**：
  1. 发送退出信号并 join `NSPasteboard` 轮询线程；
  2. 立即销毁 `ClipboardPanelHandle` WebView 及其计时器；
  3. 卸载并释放 `CGEventTap` 与关联 RunLoop source；
  4. 注销剪贴板全局快捷键（默认 `⇧⌘V`）；
  5. 先完成未刷盘数据的原子落盘，再 `drop` 内存元数据索引（`Vec` 清空并 `shrink_to_fit`）。

### 4.4 内存预算对比表

| 运行形态 / 状态 | 预期 RSS | 较 Base 闲置增量 | 说明 |
| :--- | :---: | :---: | :--- |
| **Base 包闲置** | ~12–18 MB（≤ 20 MB） | 0 MB | 无剪贴板代码与资源 |
| **Full 包 · 总开关关闭** | ~12–18 MB（≤ 20 MB） | ~0 MB | 无监听线程、无内存索引、无 WebView、无 EventTap |
| **Full 包 · 开启且闲置** | ~13–19 MB（≤ 20 MB） | ≤ 1 MB | 仅轻量轮询 + 200 条元数据索引（< 100 KB）；无常驻图片与 WebView |
| **Full 包 · 面板打开中** | ~55–90 MB（临时峰值） | 临时 WebView 开销 | `wry` 系统 WebView + 当前可见缩略图按需加载 |
| **Full 包 · 隐藏 20 秒后** | 回落至 ~13–19 MB | ≤ 1 MB | TTL 到期自动销毁 WebView，释放全部前端与图片缓存 |

---

## 5. 核心子系统详细设计

### 5.1 剪贴板监听、内容分类与极简隐私过滤

1. **低开销轮询**：
   - 独立后台线程每 **350 ms** 读取一次 `NSPasteboard.generalPasteboard.changeCount`；
   - `changeCount` 未变化时**零内存分配、零对象解码**，直接休眠下一周期。
2. **内部写回防回环**：
   - 执行「回车直贴」、「复制条目」、「OCR 回写」、「Snippet 展开暂存/恢复」时，原子标记预期忽略状态（记录写回后的 `changeCount` 或短时间忽略窗口），轮询线程检测到该次变化直接跳过采集。
3. **极简隐私过滤**：
   - 读取内容前先检查 pasteboard `types`，若包含以下任一隐私/临时标记则**直接跳过**：
     - `org.nspasteboard.ConcealedType`
     - `org.nspasteboard.TransientType`
     - `org.nspasteboard.AutoGeneratedType`
     - `com.agilebits.onepassword`
   - 不做 App 黑名单 UI 与正则拦截；用户随时可通过托盘或面板右上角**一键暂停监听**或**清空历史**。
4. **内容分类优先级**（自高向低）：
   1. `Files`：包含 `NSFilenamesPboardType` / 文件 URL 列表（`public.file-url`）。
   2. `Image`：包含图像类型（PNG / TIFF / JPEG）；读取时在 Obj-C 侧尽早转为压缩 PNG 并限制单图内存峰值，同时异步生成 240px `thumbs/<id>.jpg`。
   3. `Color`：单行文本匹配 `#RGB`、`#RRGGBB`、`#RRGGBBAA`、`rgb(...)`、`rgba(...)`、`hsl(...)`（校验分量合法范围并归一化 `color_hex`）。
   4. `Link`：单行无空白且以 `http://` 或 `https://` 开头。
   5. `Email`：单行无空白且符合基础邮箱格式。
   6. `Text`：其余非空纯文本。
5. **来源应用元数据**：采集瞬间通过 `NSWorkspace.sharedWorkspace.frontmostApplication` 获取 `localizedName` 与 `bundleIdentifier`。

### 5.2 Snippets 引擎与全局自动展开

1. **占位符解析**：
   - `{clipboard}`：读取当前系统剪贴板纯文本（空则替换为空串）。
   - `{date}`：本地日期（`YYYY-MM-DD`）。
   - `{time}`：本地时间（`HH:mm:ss`）。
   - `{cursor}`：记录光标最终应停留的字符偏移（相对于展开文本末尾的回退字符数 `M`）；展开后移除占位符本身并发送 `M` 次 `LeftArrow`。
2. **`CGEventTap` 全局监听与安全边界**：
   - **激活条件**：仅当 `enabled && snippet_auto_expand && AXIsProcessTrusted()` 同时满足时创建；任一条件失效立即卸载。
   - **缓冲管理**：维护最大 64 字符的滑动环形缓冲；遇到鼠标点击、切换前台应用、`Cmd`/`Ctrl` 修饰键或方向键/回车/Esc 时立即清空缓冲。
   - **防误触**：前台应用为 Inkcap 自身时直接跳过匹配（避免在编辑 Snippet 关键词时原地自我展开）。
   - **超时自恢复**：回调收到 `kCGEventTapDisabledByTimeout` 或 `kCGEventTapDisabledByUserInput` 时立即调用 `CGEventTapEnable(tap, true)` 恢复监听。
   - **防递归安全标记**：所有由 Inkcap 合成的键盘事件均通过 `CGEventSetIntegerValueField(evt, kCGEventSourceUserData, INKCAP_EVENT_TAG)` 打标；`CGEventTap` 回调遇到 `INKCAP_EVENT_TAG` 直接放行。
3. **展开执行时序**：
   1. 检测到缓冲尾部精确匹配某条 Snippet 的 `keyword`（长度 `N`）；
   2. 立即清空缓冲，避免连续重触发；
   3. 连续注入 `N` 次 `Backspace` 删除已输入关键词；
   4. 暂存当前剪贴板内容（仅纯文本/变更计数安全快照，避免破坏大对象）；
   5. 写入展开后文本到剪贴板并标记忽略采集；
   6. 注入 `⌘V` 粘贴；
   7. 若存在 `{cursor}` 偏移 `M > 0`，注入 `M` 次 `LeftArrow`；
   8. 延迟约 **150 ms** 后恢复原剪贴板内容（同样标记忽略采集）。

### 5.3 Quicklinks 与 Inkcap 原生能力联动

1. **Quicklink 触发**：
   - 占位符：`{clipboard}` 对当前剪贴板文本执行 RFC 3986 Percent-encoding；`{raw}` 原样替换；
   - 拼接后校验非空并调用系统 `open <url>` 启动默认浏览器或对应协议处理器（如 `https://`、`mailto:`、自定义 Scheme）。
2. **发送至 Inkcap AI**：
   - 扩展 `inkcap-ai` 的 `AiRequest`：`image` 改为 `Option<AiImagePayload>`（OpenAI 兼容 / Anthropic / Gemini 三个 adapter 分别支持纯文本 messages/parts 结构，保留现有带图请求完全兼容）；
   - 复用现有 `AiPopoverHandle` 浮窗，按条目类型自动匹配快捷预设：
     - **图片条目**：直接走现有 `open_ai_for_image` 链路；
     - **文本条目**：支持「翻译」「润色」「总结」「结构化整理」「解释代码」等快捷预设与自由追问。
3. **图片一键 Vision OCR**：
   - 从磁盘 `blobs/<id>.png` 按需解码 RGBA → 调用现有 `NativeOcr::recognize_text_with_options` → 识别文本写入剪贴板（正常入历史或由用户直接粘贴），完成后立即释放 RGBA 临时内存。
4. **一键置顶贴图（Pin）**：
   - 图片条目从 `blobs/<id>.png` 按需读取交由 `PinManager::add_pin`；
   - 文本条目复用 `render_pin_text_card` 渲染后交由 `PinManager::add_pin`。

### 5.4 渐进式辅助功能权限与回车直贴

1. **零强制弹窗**：启动时不主动弹系统权限窗口，绝不阻塞截图/录屏等原有功能。
2. **呼出快照**：按下 `⇧⌘V`（或从托盘打开）前，通过 `NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier` 记录原前台应用 PID。
3. **回车直贴流程**：
   1. 将选中内容写回剪贴板（标记忽略采集）；
   2. 隐藏面板（启动 20 秒销毁倒计时）；
   3. 根据记录的 PID 调用 `activateWithOptions:` 激活原前台应用；
   4. 若 `AXIsProcessTrusted()` 为 `true`：延迟约 **60 ms** 合成并发送 `⌘V`；
   5. 若未授权：静默降级为「仅复制到剪贴板」，并在面板底部状态栏提供低侵入提示与「前往辅助功能设置」快捷入口。

---

## 6. UI 交互规范与现有入口整合

### 6.1 统一浮窗面板（`740 × 480`，按需 WebView）

视觉复用 [settings.html](file:///Users/huhua/study/ai/Inkcap/crates/inkcap-ui-web/src/assets/settings.html) 的 CSS Design Tokens（自适应浅/深色模式、系统字体、圆角与磨砂边框，零外部 CDN）。默认热键 `⇧⌘V` 呼出，居中偏上显示，无 Dock 图标抢占。

- **顶部栏**：实时搜索输入框 + 轻量三 Tab 切换（`剪贴板` / `片段` / `快链`）+ 右侧「暂停监听」切换按钮与「+ 新建」按钮（片段/快链页签）。
- **剪贴板 Tab（双栏布局）**：
  - **左栏（列表 + 类型筛选条）**：紧凑类型筛选（全部 / 文本 / 图片 / 链接 / 颜色 / 文件）；每条显示类型图标（颜色显示小色块）、单行摘要、Pin 标记、来源 App 与相对时间；
  - **右栏（预览与编辑）**：文本完整预览 / 图片缩略图与尺寸元数据 / 颜色大图色卡（HEX 与 RGB）/ 文件路径列表；进入编辑模式切换为 `<textarea>` 就地修改后再贴。
- **片段 Tab**：搜索、列表展示关键词徽标与内容摘要，支持行内新增、编辑、删除与一键插入。
- **快链 Tab**：搜索、列表展示名称与 URL 模板（预览实时替换结果），支持行内新增、编辑、删除与回车直开。
- **底部状态栏**：极简快捷键提示；未获辅助功能权限时显示「仅复制模式 · 点此开启直贴」。

#### 面板键盘快捷键映射

| 快捷键 | 动作 | 适用页签 |
| :--- | :--- | :--- |
| `↑` / `↓` | 切换选中项 | 全部 |
| `Tab` / `⇧Tab` | 切换 `剪贴板` / `片段` / `快链` 页签 | 全部 |
| `Enter` | 直贴（有权限）或复制并隐藏；快链直接打开 | 全部 |
| `⌘C` | 仅复制到剪贴板并隐藏 | 剪贴板 / 片段 |
| `⌘P` | 切换 Pin 钉选状态 | 剪贴板 |
| `⌘E` | 进入/退出就地编辑模式（编辑态 `Enter` 换行） | 剪贴板 |
| `⌘S` | 将当前文本条目转存为 Snippet（弹出简短名称/关键词输入） | 剪贴板 |
| `⌘I` | 发送当前文本或图片至 Inkcap AI 浮窗 | 剪贴板 |
| `⌘O` | 对当前图片执行 Vision OCR 并复制文本 | 剪贴板（图片） |
| `⌘⇧P` | 将当前条目置顶贴图（Pin Window） | 剪贴板 |
| `⌘⌫` | 删除当前选中条目 | 全部 |
| `Esc` | 编辑态先退出编辑；否则隐藏面板并启动 20 秒销毁计时 | 全部 |

### 6.2 现有入口整合

1. **托盘菜单（仅 Full 包新增两项，原有项完全不动）**：
   - 新增 `剪贴板历史`（带右对齐快捷键 `⇧⌘V`）
   - 新增 `暂停剪贴板监听`（`CheckMenuItem`）
   - 原有 `最近历史 (0/10)` 内存截图历史、`F3` 剪贴板贴图、录屏、OCR、偏好设置等保持 100% 不变。
2. **偏好设置窗口（仅 Full 包新增「剪贴板」页签）**：
   - **总开关**：启用剪贴板工具（关闭时立即停线程、释内存、卸钩子、注快捷键）；
   - **全局快捷键**：默认 `⇧⌘V`（复用现有快捷键录制 pill 组件）；
   - **保留策略**：历史上限（默认 `200`）、图片上限（默认 `30`）、单图大小上限（默认 `10 MB`）；
   - **Snippets**：开启全局关键词自动展开开关；
   - **辅助功能权限**：实时显示「已授权 / 未授权」徽标 + 「打开系统设置」与「重新检测」按钮；
   - **维护**：显示当前磁盘占用摘要与「清空历史数据」按钮。

---

## 7. 分阶段实施计划、风险点与验收测试清单

### 7.1 分阶段实施计划

| 阶段 | 主要交付内容 | 依赖关系 |
| :--- | :--- | :--- |
| **Phase 1：骨架与 Feature 隔离** | 新建 `crates/inkcap-clipboard`（model / classify / store / snippet / quicklink + 单测）；在 `core` / `platform` / `ui-web` / `app` 配齐 `clipboard` feature 门控，验证 Base 包零改动可编过 | 无 |
| **Phase 2：macOS 原生桥接** | 新增 `clipboard_bridge.m` 与 `clipboard_ext.rs`（`changeCount` 读取、隐私标记过滤、多类型读取、来源 App、`AXIsProcessTrusted`、原前台 PID 激活、`CGEventTap` 与合成按键注入） | Phase 1 |
| **Phase 3：AI 纯文本扩展与 UI 面板** | 扩展 `inkcap-ai` 支持纯文本 `AiRequest`；实现 `clipboard_panel.html` 与 `ClipboardPanelHandle`（含 20s TTL 自动销毁）；扩展 `settings.html` 剪贴板页签 | Phase 1 |
| **Phase 4：主程序整合** | 新增 `crates/inkcap-app/src/clipboard_ctrl.rs`；极薄接入 `main.rs` / `tray.rs` / `hotkeys.rs`，打通直贴、Snippet 展开、Quicklink 打开、AI / OCR / Pin 联动与总开关彻底回收 | Phase 2, 3 |
| **Phase 5：双形态打包与 CI** | 更新 `scripts/package-macos.sh` 支持 `--variant base\|full\|all`；更新 `.github/workflows/release.yml` 产出双形态 DMG 与 `SHA256SUMS.txt` | Phase 4 |
| **Phase 6：全面测试与内存/体积实测** | 运行 Base/Full 双单测、双形态 Release 打包对比体积与 RSS 基线、执行端到端验收清单 | Phase 5 |

### 7.2 关键 macOS 风险点与规避策略

| 风险点 | 潜在影响 | 规避策略 |
| :--- | :--- | :--- |
| **大 TIFF / 延迟渲染剪贴板** | 从 Figma/截图工具复制大图时读取 raw TIFF 可能导致瞬时内存飙升 | 优先请求 `public.png` / `public.jpeg`，仅回退 TIFF；超 `max_image_mb` 时压缩/降采样或跳过，读完立即释放临时缓冲 |
| **`CGEventTap` 超时自动禁用** | 系统繁忙时回调稍慢会被 macOS 内核静默禁用，导致 Snippet 突然失效 | 回调保持微秒级纯内存操作，且监听 `kCGEventTapDisabledByTimeout` / `ByUserInput` 自动重新启用 |
| **中文 IME 输入法组合态** | 拼音未上屏时触发按键监听可能误匹配关键词或误删拼音 | 检测到键盘事件属于非 ASCII 组合/未上屏上下文或按下修饰键/方向键/点击/切换应用时清空关键词缓冲 |
| **WebView 隐藏再显示失焦** | 20s 内复用窗口重新显示时，搜索框可能未获得焦点或按键不响应 | 每次显示时先调用 `activateIgnoringOtherApps` 与 `window.set_focus()`，并向 JS 派发聚焦搜索框与重置列表选中态指令 |
| **Accessory 应用切回原前台 App** | 回车粘贴时 `⌘V` 可能发给了 Inkcap 自身而非目标应用 | 呼出前记录原前台 PID；隐藏面板后显式按 PID 激活目标应用并等待约 60ms 再发送 `⌘V` |
| **内部写回引发采集回环** | 直贴或 Snippet 展开暂存/恢复剪贴板被自己重新收录为新历史 | 内部写回前后原子更新忽略计数（匹配写回后的 `changeCount`），轮询线程直接跳过 |

### 7.3 验收测试清单

- **自动化测试**：
  - `classify.rs`：验证 Files / Image / Color（HEX/RGB/RGBA/HSL）/ Link / Email / Text 分类优先级与归一化；
  - `store.rs`：验证哈希去重保留 Pin、FIFO 上限（200 条 / 30 张图 / Pin 免淘汰）、孤儿文件清理、原子落盘与损坏恢复；
  - `snippet.rs`：验证关键词匹配边界、`{clipboard}` / `{date}` / `{time}` / `{cursor}` 替换与光标回退计数；
  - `quicklink.rs`：验证 `{clipboard}` Percent-encode 与 `{raw}` 拼接；
  - `inkcap-ai`：验证无图纯文本请求序列化（OpenAI / Anthropic / Gemini）；
  - 双编译验证：`cargo test --workspace` 与 `cargo test -p inkcap-clipboard -p inkcap-app --features inkcap-app/clipboard` 均通过。
- **体积与内存基线对比**：
  - Base Release 包体积与改造前一致（~5.4 MB），闲置 RSS ≤ 20 MB；
  - Full Release 包关闭总开关时闲置 RSS 与 Base 持平；开启且闲置时 RSS ≤ 20 MB；面板隐藏 20 秒后 RSS 自动回落至基线附近。
- **端到端手动验收**：
  - Base 包：托盘与设置中完全无剪贴板入口，`⇧⌘V` 无占用，所有截图/编辑/贴图/OCR/AI/录屏功能正常；
  - Full 包：
    1. 复制文本、URL、Email、HEX/RGB 色值、图片、文件，历史分类与来源 App 准确；
    2. 模拟密码管理器写入 `ConcealedType` 内容，确认不会被记录；
    3. Pin 钉选条目超过上限仍保留；就地编辑再贴生效；一键转存 Snippet 生效；
    4. 已授权辅助功能时：`Enter` 直贴原应用生效、全局输入 Snippet 关键词自动展开并保留/恢复原剪贴板、Inkcap 窗口内不误展开；
    5. 未授权辅助功能时：无报错降级为仅复制到剪贴板，现有功能不受影响；
    6. Quicklink 打开 `{clipboard}` URL 编码正确；
    7. 剪贴板图片/文本发送到 Inkcap AI、图片一键 Vision OCR、图片/文本置顶贴图全部可用；
    8. 关闭总开关后确认轮询停止、快捷键注销、再次开启数据完整恢复；
    9. 托盘原有 `最近历史 (0/10)` 与 `F3` 贴图不受影响。
