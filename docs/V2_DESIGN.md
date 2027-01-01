# Inkcap V2.0 技术储备与 V1.x 设计边界

> **版本**　Rev 4 · 2026-12-31
>
> **状态**　技术储备（Deferred）。原 V2.0 整体立项与 M0–M5 排期暂缓。
>
> **关联文档**　[产品路线图](TOOLBOX_ROADMAP.md) · [PRD](PRD.md) · [剪贴板设计](CLIPBOARD_DESIGN.md) · [局域网互传设计](LAN_SHARE_DESIGN.md)

## 当前决策

[v1.9.0](../README.md) 已发布，重点改善截图加工与交付。已保存截图检索转入需求储备。V1.10–V1.12 为独立复评的候选方向。V2.0 的范围待实际需求与双端验证结果明确后再定。原方案将捕获保护并入 Base、增加三个 Full 扩展并同步改造录屏和剪贴板的安排已暂停。

本文前半部分定义当前设计边界。文末保留 Rev 2 方案及其接口、示例和测试设想，供单项复评时查阅。出现冲突时以本文前半部分和[产品路线图](TOOLBOX_ROADMAP.md)为准。

## V1.7 · 核心体验与稳定性

V1.7 优化已随 v1.8.0 交付，见[验收记录](V1.7_QA.md)。以 v1.6.1 为对照，按问题复现频率和影响选择修复项。每项记录系统版本、硬件、构建形态、复现步骤、修复前后结果。验收指标采用 [PRD §1.2](PRD.md) 和路线图第一节的统一口径。

| 既有流程 | 验证重点 |
| :--- | :--- |
| 截图、标注、贴图 | 热键到首帧、多屏坐标与缩放、连续编辑及保存、取消和复制后的内存回落 |
| OCR、AI | 识别、复制和失败提示，关闭面板后的资源回收 |
| 录屏与快剪 | 区域和窗口录制、取消、导出、子进程退出 |
| Full 剪贴板与互传 | 搜索、复制和删除历史，连接、传输、取消与失败恢复 |

## V1.8 · 文字处理与图片检索

v1.8.0 已发布，开发阶段的验证记录见 [V1.8 验收报告](V1.8_QA.md)。

### 文字贴图

通过 F3 或剪贴板历史打开文字贴图。滚轮浏览长文，Shift 加滚轮更改字号，Alt 或 Option 加滚轮调整透明度。双击编辑，支持取消和恢复创建时原文。复制和问 AI 优先使用选区，保存可见区域为 PNG 或导出全文为 TXT。以多屏缩放下可读、滚动与原有窗口缩放操作可区分、图片贴图交互正常为验收重点。自动播放、穿透锁定与稿件管理归入独立提词器储备。

### AI 文本处理

托盘、手动粘贴、文字贴图、OCR 成功提示及自定义快捷键可打开文字面板。Full 增加剪贴板历史和局域网接收文字。用户检查服务与模型，编辑文字后点击润色精简、中英互译、总结要点、结构化整理或解释代码/报错发起请求。复用现有模型、密钥与取消流程。

- 仅提交用户确认的本次内容。取消、失败和关闭面板时保留原剪贴板；复制失败显示原因并保留结果。
- 本阶段的操作范围止于用户主动复制。跨应用选区读取、焦点切换、按键注入及临时剪贴板事务均归入 T3。
- 验收覆盖手动输入、历史文本、模型请求失败、生成中取消、中文输入法选词与复制结果。

### Full 剪贴板图片 OCR 搜索

仅处理用户在剪贴板历史中主动执行 OCR 的图片。首次保留文字前说明本地保存范围并征得用户选择。用户可仅完成本次识别。自动复制时跳过对应的剪贴板变更，避免重复收录。开启后以明文保存在本机索引和备份中。关闭时默认勾选清理，也可取消勾选保留，重新开启后恢复检索。设置页可单独清理识别文字。

1. 复用已有图片历史条目和搜索框。将识别任务关联到原条目及图片版本，完成时核对条目仍存在且内容一致。
2. 用户同意保存后，OCR 文字随图片条目参与现有关键词匹配。旧条目缺少该字段时按空值读取，仍可预览与复制图片。
3. 删除、容量淘汰、清空历史时一并移除相关文字和搜索缓存。延迟返回的结果不得恢复已删除的记录。钉选沿用原条目规则。
4. 验收包括中文与英文关键词找回、重启后检索、识别失败、拒绝保存、识别途中清空、升级读取旧历史及清理后重新启动。

这一阶段沿用现有历史存储。后台自动 OCR、扫描保存目录、独立 JSONL 索引及 Finder 注释写入均在范围外。

## V1.9 · 截图加工与交付效率

以用户主动打开的编辑器和面板为入口。图片处理、标注、OCR 整理和 AI 指令覆盖 Base 与 Full，互传入口仅在 Full 提供。按需加载预览和编码任务，沿用现有截图首帧、普通复制和快速保存路径。以下为规划范围，实施前逐项核对已有入口与双端差异。

### P0 · 图片快捷处理

1. 在编辑器中选择裁剪区域、等比调整输出像素尺寸，预览并另存 PNG 或 JPEG。截图、剪贴板图片和互传图片进入编辑器后共用同一处理流程。默认另存副本，取消时保留原图和编辑状态。
2. 用原图像素坐标记录裁剪框，将标注和遮挡合成到最终画面，再裁剪、缩放和编码。预览标明成品尺寸、格式及 JPEG 透明区域所用的背景色。避免高分屏下重复换算缩放比例。
3. JPEG 支持输入目标大小，明确显示单位和对应字节数。限制试编码次数，按实际结果判断是否达标。在可接受的质量范围内仍超限时，显示当前大小，由用户选择降低分辨率或调整目标。PNG 提供无损导出。
4. 大图处理放在后台，限制并发及中间缓冲区数量。修改参数后废弃过期预览，关闭时取消待处理任务。导出先写临时文件，成功后再提交，失败时清理残留并允许重试。

### P0 · 标注增强

优先提供实心遮挡、常用样式记忆和编号起始值。实心遮挡在合成时使用完全不透明的填充，复制、另存和发送均使用已合成的成品。编辑期间可撤销和重做。只记忆样式参数，旧配置缺失字段时沿用原默认值。编号需覆盖手动设置起点、连续创建、复制递增和撤销重做。

验收时用带有可识别测试文字的截图，在不同显示缩放下执行遮挡、裁剪、缩小和导出。检查遮挡边缘、剪贴板内容、导出图片和接收端实际文件，确保交付内容中没有附带未遮挡原图或可移除的标注图层。聚光灯、局部放大和多对象对齐留待后续评估。

### P1 · 离线 OCR 整理

识别完成后保留原文，用户主动选择合并断行、清理空格、提取网址或数字，预览后可复制选区或全文，随时恢复原文。整理只作用于当前结果，Full 历史中的原图及 OCR 搜索文字沿用 V1.8 规则。用中英文混排、段落空行、代码缩进、前导零和无匹配结果验证。提取为空时保留当前内容并提示。

### P1 · AI 自定义快捷指令

按文字和图片分别管理名称与提示词，支持新增、编辑、删除、排序及置顶。保留内置操作，旧配置缺少自定义列表时按空列表加载。复用模型和密钥配置，提示词仅作模型输入。

- 文字入口沿用 V1.8 的编辑确认流程。图片入口预览准备发送的成品，明确展示服务与模型。用户点击指令后才发起请求。
- 验证旧配置升级、中文指令、模型缺少图片能力、请求取消和重试。重试使用上次确认的内容与指令，修改后再次确认。失败时保留输入与现有结果。

### P1 · Full 局域网互传联动

截图编辑器发送合成后的图片，图片贴图发送当前图片，文字贴图发送当前文字，剪贴板历史发送选中条目，录屏快剪发送已成功导出的 MP4 或 GIF。先复用电脑间直传，手机沿用扫码会话。复用已有设备发现时限、接收确认和传输记录。

发送前展示目标与内容摘要。点击发送时固定本次内容，异步任务持有文件直至结束。设备离线、拒收、取消或传输失败时显示原因，保留原始内容，允许用户重新选择设备。重试前核对文件及目标。验证关闭来源窗口、切换历史条目和中途断网时的行为。Base 构建检查互传入口和依赖隔离。

### V1.9 验收与回归

在 macOS、Windows 分别对比 v1.8.0 与候选版的 Base、Full，按[路线图性能与架构约束](TOOLBOX_ROADMAP.md)记录截图首帧、闲置及退出后内存、包体与启动权限。另测连续处理 10 张 4K 图片时的峰值内存、取消后的回落和普通截图响应。对照任务记录完成步骤、耗时、切换应用次数及失败原因。

| 任务 | 验收要点 |
| :--- | :--- |
| 遮挡订单信息，裁剪并导出 500 KB 以内的 JPEG | 按界面约定的字节上限核对文件，检查文字可读性和遮挡效果。另测极小目标、磁盘空间不足和取消 |
| 从截图复制订单号或整理多段正文 | 前导零保留、可恢复原文，离线完成。回归 V1.8 历史搜索和关闭时清理 |
| 用自定义指令生成缺陷报告 | 预览时无请求，确认后发送指定内容，取消或失败后可继续编辑 |
| 将标注图和快剪结果发往另一台电脑 | Full 核对接收端成品、拒收和重试，回归扫码会话及原有手动发送 |

## V1.10–V1.12 · 候选设计边界

| 方向 | 首轮范围 | 复评重点 |
| :--- | :--- | :--- |
| V1.10 · Full 图文操作文档（④） | 主动开始记录，截图或导入图片，复用标注，自动编号，编辑说明、排序和删除，导出 Markdown 配套图片目录或独立 HTML | 用 Bug 复现和培训说明验证。原图暂存磁盘、列表按需加载缩略图，验证异常恢复、清理、HTML 转义和成品遮挡。自动监听点击与读取控件另评 |
| V1.11 · 贴图区域刷新与截图对比（①） | 为每张来自截图的贴图记录原屏幕和区域，手动刷新当前可见画面。双图并排或分隔线对比，支持同步缩放和平移 | 验证多屏缩放、遮挡、贴图自捕获与屏幕断开。区域失效时保留原图并提示重选。定时刷新、后台窗口捕获与会议共享分别验证资源成本 |
| V1.12 · 录屏内容处理（⑧） | 录制完成后按需提取音频，用户确认服务和发送范围后转写，生成带时间戳的文字，可选 AI 总结，导出 TXT、SRT 或 Markdown | 验证长音频分段、时间戳、费用提示、任务取消、断网重试和临时文件清理。实时字幕及语音直输单独评估 |

## 需求储备 · 已保存截图检索（③）

**启动条件**　V1.8 试用或用户反馈表明，用户需要按图内文字找回已落盘且超出剪贴板历史范围的截图。先记录典型任务与当前找回难点，再决定是否启动 Full 小范围验证。

- **最小范围**　默认关闭。用户在获知 OCR 文本会持久保存在本机后主动开启，仅处理开启后成功保存的截图。提供关键词检索、复制图片、贴图、定位和清空入口。
- **接入方式**　以最终落盘路径提交有界任务，单并发离线 OCR。队列满时优先保证原图保存并提示漏索引。索引失败独立反馈。按记录数与文件字节数限制容量，明确关闭和清空的区别。
- **验证方法**　同设备比较关闭和开启时连续保存 10 张 4K 截图的耗时、峰值 RSS、退出回落及丢任务情况。使用真实中英文文本测量找回率和检索耗时。验证删除、同路径覆盖、清空、崩溃重启和队列满载。
- **取舍**　只有在核心性能符合 PRD、清理可验证且实际找回任务得到改善后，再评估扩大范围。历史目录补建、高级排序、多目录与更多联动另行评估。Spotlight 需独立复评。

## 储备功能的复评条件

| 方向 | 重新评估的前提 | 原方案仍需验证或修正之处 |
| :--- | :--- | :--- |
| **T2 独立提词器** | 文字贴图试用表明存在持续自动滚动与播放控制需求 | 从纯文本、置顶、滚动、字号、透明度和暂停开始。验证多屏定位与热键失效可恢复，独立于捕获保护立项 |
| **T3 捕获保护** | 有明确使用场景和可验证的平台支持范围 | 区分自身截图、运行中录屏与第三方捕获。启动参数只覆盖初始窗口。验证动态新建、重建和保护切换时的过滤更新确认、首帧、单窗失败回退及 Windows 窗口资格，确认前禁止显示保护已生效 |
| **T3 全局抓取与原地回写** | 手动文本处理无法满足高频需求，双端能可靠确认输入目标和内容来源 | 撤销原 §4.2 仅凭标题和时间允许回写的例外。控件、选区或光标不可验证时仅保留结果供主动复制。覆盖集成终端、敏感输入、同窗切换与并发复制。序列号仅说明变化，写入失败必须停止粘贴 |
| **独立索引扩展** | 已保存截图轻量检索通过验证且有扩大规模的需求 | 入队时绑定 generation，清空后废弃旧任务。追加前修复尾部半行，用独立锁文件协调写入。覆盖从未命中的失效记录与明文压缩清理 |
| **T3 Spotlight 同步** | 已证实需要系统级检索，用户明确接受文件元数据传播 | 独立授权，验证保留已有注释、撤销写入、关闭后在途任务失效、清空本地索引与移除注释的不同效果 |

各项独立决定是否进入原型验证。复评记录应包含需求证据、支持范围、失败处理、性能对照及双端维护成本。

---

## 附录 · 原 V2.0 详细技术方案

<details>
<summary>展开 Rev 2 历史设计（已暂缓，示例与验收项仅供复评参考）</summary>

## 0. Rev 2 修订记录（历史方案，风险仍待验证）

| 级别 | 编号 | 原方案缺陷 | Rev 2 修订方案 |
| :---: | :---: | :--- | :--- |
| **P0** | #1 | macOS 依赖已废弃的 `NSWindowSharingNone` 并承诺第三方/自身完全隐身 | 改为分级 `CaptureProtection`；Inkcap 自身录屏由 `inkcap-rec` 通过 `--exclude-window-ids` 显式排除主进程窗口；macOS 第三方捕获列为 **M0 预研**，严禁虚报「已防共享」 |
| **P0** | #2 | 误以为 Win10 < 2004 传入 `WDA_EXCLUDEFROMCAPTURE` 会报错并回退 | 实际旧版会静默成功并按 `WDA_MONITOR` 渲染黑框；改为调用前 `RtlGetVersion` 校验 Build ≥ 19041、校验顶层自有 `HWND`、首帧前设置并 `GetWindowDisplayAffinity` 回读验证 |
| **P0** | #3 | AI 改写仅记 PID/HWND + 固定等待 `70ms` 后盲贴 | 引入 `SelectionSnapshot`（含 `window_title` 与焦点控件/选区范围）；激活校验与目标一致性校验任一失败即**自动降级为仅复制** |
| **P0** | #4 | 抓取阶段只快照纯文本、无条件恢复、单 `AtomicI64` 抑制竞态 | 引入 `ClipboardTransaction` 租约与剪贴板所有权校验；不可无损恢复的非纯文本格式禁止覆盖；模拟复制后二次敏感检测 |
| **P1** | #5 | 空选区判空规则受 VS Code 整行复制与终端 `Ctrl+C` 干扰 | 引入 `SelectionResult` 六态分类；终端应用禁止盲发复制；未知整行由用户确认模式；处理 IME 组合态防误触 |
| **P1** | #6 | OCR 队列积压 16 份原始 RGBA（4K/5K 峰值 506–900 MiB） | 改为轻量路径任务队列 `IndexJob { path, mtime, size }` + 单并发 Worker 按需解码降采样并立即释放缓冲 |
| **P1** | #7 | JSONL 压缩 `tmp + rename` 与并发写入可能丢新增记录 | 改为唯一 `IndexWriter` 单写入者（`mpsc::Sender<IndexCommand>`）串行处理全部变更，补充半行损坏恢复、文件锁与 `generation` 取消 |
| **P1** | #8 | 1,000 条中文内存估为 0.3–0.6 MB 且无容量上限 | 按 UTF-8 实算给出透明内存表；增加规模分级策略与默认容量上限 `max_entries: 10_000` |
| **P1** | #9 | 持久 OCR 索引偏离 PRD 内存历史边界；原图删除后明文残留；IPC 直传 `path` | 默认关闭（Opt-in）并明示本地持久化风险；删除检测触发持久化清除；Spotlight 保留原有注释；IPC 改传不透明 `entry_id: u64` |
| **P2** | #10 | `Saves::complete` 未返回实际去重落盘路径；Retina 尺寸错配 | 重构为 `SaveCompletion { save, saved_path }` 并覆盖 `shutdown` 路径，基于实际落盘文件做索引 |
| **P2** | #11 | `screenshot-search` 隐式依赖 `lan-share` 的 `image`/`base64` | 显式声明 `dep:` 传递依赖，放宽 `ImageAction::Edit` 门控，增加交叉组合构建测试与 Base 产物检查 |
| **P2** | #12 | 提词器穿透解锁后错误跳转至 `Playing` 态 | 拆分为正交状态 `playback` 与 `click_through`，热键注册失败禁止穿透，补齐坐标与多屏边界 |

---

## 1. 概述、目标与硬性约束

### 1.1 设计目标

原方案曾将以下能力组合为一个版本。各项现按文首决策独立复评。

1. **② 分级捕获保护与刘海提词器**：
   - **分级捕获保护（Base / Full 通用）**：明确区分「对 Inkcap 自身采集排除」「系统级尽力排除（Windows 10 2004+ `WDA_EXCLUDEFROMCAPTURE`）」「不支持/失败」，严禁向用户展示与实际保护能力不符的虚假安全徽章。
   - **刘海提词器（`teleprompter`）**：自动贴靠刘海/工作区顶部居中，支持纯文本与轻量 Markdown 讲稿（本地 JSON 多稿保存）、匀速自动滚动 + 滚轮接管微调、字号/透明度/窗宽调节，以及正交状态下的**鼠标穿透锁定**。
2. **⑥ 全局 AI 写作与安全原地改写（`ai-rewrite`）**：在支持读取/验证焦点与选区的应用中一键呼出指令浮窗，流式预览后执行带**目标一致性校验**的原地替换或追加；任意校验失败、目标应用不支持或缺少权限时，**自动平滑降级为保留结果 + 一键复制**。
3. **③ 截图内容「零库秒搜」（`screenshot-search` + `crates/inkcap-search`）**：默认关闭（Opt-in）以尊重 [PRD.md](PRD.md) 内存历史边界；开启后通过轻量路径队列 + 单并发 `NativeOcr`（macOS Vision / Windows WinRT）异步写入单写入者 JSONL 索引，按需打开独立 Spotlight 风格浮窗秒搜并联动现有动作；macOS 额外提供默认关闭且保留原有注释的 Spotlight 同步开关。

### 1.2 硬性约束与工程承诺边界

| 约束 | 可验收目标 | 保障手段 |
| :--- | :--- | :--- |
| **Base 体积隔离** | Base 包仅合入轻量分级捕获保护接口；三大新扩展 **0 代码、0 资源、0 新增权限字段**进入 Base | `default = []` + `scripts/test-features.sh` 依赖树断言 + **构建产物资源/符号检查** |
| **闲置内存治理** | 整体闲置 RSS 目标 **≤ 20 MB**；面板关闭并过 TTL 后**无持续 RSS 增长**（允许分配器与 WebView 运行时保留少量缓存，不承诺绝对 `0 MB`） | 按需启停；`wry` WebView 关窗或 TTL（默认 20s）销毁；索引随搜索面板 TTL 释放；50 次开关循环压测 |
| **零启动权限弹窗** | 启动时不新增任何系统权限弹窗 | 仅在用户主动触发对应功能且缺少辅助功能权限时友好引导 |
| **诚实的能力边界** | UI 状态精确反映系统真实保护能力与回写校验结果 | 禁用含糊的「已防共享」「100% 自动回写」文案，改用枚举状态映射与可解释降级提示 |
| **双端分层与合规** | macOS + Windows 核心逻辑共用，平台差异收敛在 `inkcap-platform`；延续 `GPL-3.0-only` | 零新增重型第三方依赖，全部复用 workspace 现有 crate 与原生系统 API |

### 1.3 明确不做（反臃肿边界）

- ❌ 不引入 SQLite / RocksDB / Tantivy 等嵌入式数据库或全文检索引擎；
- ❌ 不做常驻文件系统监听（`FSEvents` / `ReadDirectoryChangesW`）扫描外部图片；
- ❌ 不做提词器语音跟读自动滚动（曾考虑由独立子进程 `inkcap-voice` 承担）；
- ❌ 不做跨设备云同步、账号体系、服务端中转；
- ❌ 不做跳过预览或跳过目标校验的强制静默覆盖；
- ❌ 不为 `teleprompter` 与 `ai-rewrite` 创建空壳独立 crate；
- ❌ **不在 macOS 未经 M0 实机验证前承诺对第三方会议/录屏软件「完全隐身」**。

---

## 2. 双形态治理、Cargo Feature 矩阵与 Workspace 架构

### 2.1 Crate 拆分原则

- **新建 `crates/inkcap-search`**：截图秒搜包含单写入者 JSONL 引擎、半行损坏恢复、原子压缩、多词分词打分、高亮摘要提取与目录扫描计划，独立 crate 便于无 UI 单元测试和 Base 编译期彻底剔除。
- **不新建 `inkcap-teleprompter` / `inkcap-rewrite`**：提词器与 AI 改写按现有分层收敛进 `inkcap-core` / `inkcap-platform` / `inkcap-ui-web` / `inkcap-app` 并以独立 feature 隔离。

### 2.2 Cargo Feature 传递矩阵（显式声明全部可选依赖）

当前 [inkcap-app/Cargo.toml](../crates/inkcap-app/Cargo.toml) 中 `image`、`base64`、`serde_json`、`chrono`、`tempfile` 均为可选依赖。每个新 feature 必须显式列出自身依赖，**禁止隐式蹭用 `lan-share` 或 `clipboard`**：

| Crate | Feature 定义 | 启用对应 feature 时的变化 | 未启用（Base 包）状态 |
| :--- | :--- | :--- | :--- |
| `crates/inkcap-core` | `teleprompter = []`<br>`ai-rewrite = []`<br>`screenshot-search = []` | `AppConfig` 增加 `#[cfg(feature = "...")] #[serde(default)]` 的 `teleprompter`、`ai_rewrite`、`screenshot_search` 段；`GeneralConfig` 常驻 `default_exclude_from_capture: bool`（默认 `false`） | 三个扩展字段不编译；`toml_edit` 保留未知顶层配置段，跨构建切换零丢失 |
| `crates/inkcap-platform` | **无门控（Base/Full 共用）**：`CaptureProtection`、`set_window_capture_excluded`、`is_capture_exclusion_supported`<br>`teleprompter = []`<br>`ai-rewrite = ["clipboard"]`<br>`screenshot-search = []` | • 通用：Windows Build 校验 + `SetWindowDisplayAffinity` + 回读；macOS 能力探测与窗口 ID 查询（`CGWindowID`）<br>• `teleprompter`：刘海安全区/工作区查询 + 点击穿透 `set_window_click_through`<br>• `ai-rewrite`：复用 `clipboard` 桥接（无 `inkcap-clipboard` 依赖），增加 `SelectionSnapshot`、AX/UIA 选区与范围查询、前台校验、剪贴板事务辅助<br>• `screenshot-search`：macOS Spotlight xattr 读改写 | 仅编译基础捕获保护能力查询与窗口 ID 接口；不编译穿透、选区抓取、Spotlight xattr 符号 |
| `crates/inkcap-search` | 新建独立纯逻辑 crate | 单写入者 JSONL 引擎、压缩、恢复、检索、摘要高亮、扫描计划；仅依赖 workspace 已有 `serde` / `serde_json` / `chrono` / `thiserror` / `tokio` | **不参与编译** |
| `crates/inkcap-ui-web` | `teleprompter = ["inkcap-core/teleprompter"]`<br>`ai-rewrite = ["inkcap-core/ai-rewrite"]`<br>`screenshot-search = ["inkcap-core/screenshot-search"]` | 延续 [crates/inkcap-ui-web/build.rs](../crates/inkcap-ui-web/build.rs) 条件块裁剪 `settings.html`，按需使用 `miniz_oxide` 打包 `teleprompter_panel.deflate`、`ai_rewrite_panel.deflate`、`search_panel.deflate` | **不打入任何 V2 面板 HTML**，设置页无对应页签或分区 |
| `crates/inkcap-app` | 详见下方显式 TOML 片段 | 挂载 `teleprompter_ctrl`、`rewrite_ctrl`、`search_ctrl`、对应 `HotkeyAction`、托盘入口及联动分支 | 依赖树完全排除 `inkcap-search` 及 3 个可选 feature |

`crates/inkcap-app/Cargo.toml` 新增 Feature 显式定义：

```toml
[features]
default = []
full = ["clipboard", "lan-share", "teleprompter", "ai-rewrite", "screenshot-search"]
teleprompter = [
    "dep:serde_json",
    "inkcap-core/teleprompter",
    "inkcap-platform/teleprompter",
    "inkcap-ui-web/teleprompter",
]
ai-rewrite = [
    "dep:serde_json",
    "inkcap-core/ai-rewrite",
    "inkcap-platform/ai-rewrite",
    "inkcap-ui-web/ai-rewrite",
]
screenshot-search = [
    "dep:inkcap-search",
    "dep:image",
    "dep:base64",
    "dep:serde_json",
    "inkcap-core/screenshot-search",
    "inkcap-platform/screenshot-search",
    "inkcap-ui-web/screenshot-search",
]
```

**联动门控同步调整**：[image_jobs.rs](../crates/inkcap-app/src/image_jobs.rs) 中的 `ImageAction::Edit` / `ImageResult::Edit` / `ImageJobs.edit` 条件编译从 `#[cfg(feature = "lan-share")]` 放宽为 `#[cfg(any(feature = "lan-share", feature = "screenshot-search"))]`，确保单独构建 `screenshot-search` 时「打开编辑器标注」完整可用。

`crates/inkcap-ui-web/build.rs` 需同步识别成对标记：

```text
<!-- teleprompter -->      ... <!-- end -->   /   // teleprompter      ... // end
<!-- ai-rewrite -->        ... <!-- end -->   /   // ai-rewrite        ... // end
<!-- screenshot-search --> ... <!-- end -->   /   // screenshot-search ... // end
```

### 2.3 `scripts/test-features.sh`、交叉组合与构建产物检查

1. **依赖树断言**：
   ```bash
   if grep -E '^inkcap-(share|clipboard|search) |^inkcap-.*\[[^]]*(lan-share|clipboard|teleprompter|ai-rewrite|screenshot-search)' <<< "$base_tree" >&2; then
     echo "Base unexpectedly enables an optional module" >&2
     exit 1
   fi
   ```
2. **测试矩阵（macOS + Windows CI）**：

   | 构建形态 | Exclude | 显式 Features | 验证目标 |
   | :--- | :--- | :--- | :--- |
   | Base | `inkcap-clipboard`、`inkcap-share`、`inkcap-search` | 无 | 默认零扩展依赖，基础捕获保护可编译可用 |
   | 仅提词器 | 同上 | `inkcap-app/teleprompter` | 独立裁剪编译 |
   | 仅 AI 改写 | 同上 | `inkcap-app/ai-rewrite` | 不依赖 `inkcap-clipboard` 与 `inkcap-search` |
   | 仅截图秒搜 | `inkcap-clipboard`、`inkcap-share` | `inkcap-app/screenshot-search` | `inkcap-search` 单元测试 + 独立依赖完整性 |
   | 联动：AI 改写 + 剪贴板 | `inkcap-share`、`inkcap-search` | `inkcap-app/ai-rewrite,inkcap-app/clipboard` | 验证剪贴板事务抑制租约协同 |
   | 联动：截图秒搜 + 局域网互传 | `inkcap-clipboard` | `inkcap-app/screenshot-search,inkcap-app/lan-share,inkcap-rec/lan-share` | 验证搜索结果直传与 `ImageAction::Edit` 共存 |
   | 仅剪贴板 / 仅互传 | 维持现状 | 维持现状 | 防止现有模块回归 |
   | Full | 无 | `inkcap-app/full,inkcap-rec/full` | 全部 5 大扩展共存与端到端联动 |

3. **Base 构建产物检查**（补充 `cargo tree` 盲区）：在打包脚本中校验 Base Release 二进制不包含 `teleprompter_panel` / `ai_rewrite_panel` / `search_panel` 资源标识、设置页不包含对应页签标题字符串、macOS Base `Info.plist` 不包含 `NSLocalNetworkUsageDescription` 等扩展权限键。

### 2.4 全局快捷键、托盘菜单与设置页收纳

| 功能 | macOS 默认热键 | Windows 默认热键 | 注册生命周期 | 冲突避让说明 |
| :--- | :---: | :---: | :--- | :--- |
| 刘海提词器（显示/隐藏） | `⌃⌥⌘T` | `Ctrl+Alt+T` | 常驻（`enabled=true` 时） | 避开浏览器 `⌘T` / 终端快捷键 |
| 提词器：播放 / 暂停 | `⌥⌘Space` | `Ctrl+Alt+Space` | **仅提词器打开期间动态注册** | 关窗即注销 |
| 提词器：锁定 / 解锁鼠标穿透 | `⌥⌘L` | `Ctrl+Alt+L` | **仅提词器打开期间动态注册** | 注册失败则禁止进入穿透态 |
| 全局 AI 写作 / 改写 | `⌃⌥⌘W` | `Ctrl+Alt+W` | 常驻（`enabled=true` 时） | 避开关闭标签 `⌘W` / `Ctrl+W` |
| 截图内容零库秒搜 | `⌃⌥⌘F` | `Ctrl+Alt+F` | 常驻（`enabled=true` 时） | 避开页内查找 `⌘F` / `Ctrl+F` |

- **托盘菜单**（[tray.rs](../crates/inkcap-app/src/tray.rs) 新增「工具」分组，仅在对应 feature 开启且 `enabled=true` 时展示）：`截图秒搜`、`AI 写作 / 改写`、`刘海提词器`（穿透态下额外显示 `解锁提词器穿透`）。
- **设置页**：
  - **通用**：新增「默认启用捕获保护（Pin 与 AI 浮窗）」开关及真实平台能力说明（Base / Full 均可见）。
  - **AI**：在现有 AI 页签内折叠新增「全局写作与安全改写」分区。
  - **提词器**（`teleprompter` 条件块）：开关、热键、默认字号/速度/透明度、记住位置。
  - **截图秒搜**（`screenshot-search` 条件块）：**默认关闭开关 + 首次开启本地持久化告知**、热键、保留期限/容量上限、索引统计、补建历史索引（进度/取消）、压缩/清空索引、macOS 可选「同步追加 Spotlight 注释」。

---

## 3. 模块一：分级捕获保护与刘海提词器（②）

### 3.1 分级捕获保护底座（Base / Full 共用，修正 P0 #1 & P0 #2）

#### 能力分级状态枚举（`crates/inkcap-platform`）

严禁向用户展示含糊的「已防共享」承诺，所有窗体必须持有并渲染真实的保护级别：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureProtection {
    /// 未启用保护
    Disabled,
    /// 仅保证在 Inkcap 自身截图与 inkcap-rec 录屏中被排除（macOS 默认安全边界）
    OwnCaptureOnly,
    /// 系统级尽力排除（Windows 10 2004+ WDA_EXCLUDEFROMCAPTURE 校验成功，
    /// 第三方捕获软件行为仍受其捕获后端影响）
    SystemBestEffort,
    /// 当前操作系统版本或窗口类型不支持系统级排除（例如 Win10 < 2004）
    Unsupported,
    /// API 调用或回读校验失败
    Failed,
}
```

| 枚举状态 | UI 徽章 / 文案 | 用户可信赖的保护范围 |
| :--- | :--- | :--- |
| `Disabled` | （无徽章） | 正常可见 |
| `OwnCaptureOnly` | 「仅避开 Inkcap 采集」 | **仅** Inkcap 自身截图与 `inkcap-rec` 排除该窗；**第三方会议/录屏仍可能看到** |
| `SystemBestEffort` | 「系统捕获排除（尽力）」 | Windows 合成器已确认 `WDA_EXCLUDEFROMCAPTURE`，常见共享/录屏不可见（仍建议重要场合实测） |
| `Unsupported` | 「当前系统不支持」 | 窗口保持正常可见，避免产生虚假安全感或黑框 |
| `Failed` | 「保护启用失败」 | 窗口保持正常可见，tooltip 展示原因 |

#### macOS 真实技术方案（修正 P0 #1）

1. **废弃 `NSWindowSharingNone` 作为核心承诺**：Apple 官方已将 `NSWindowSharingNone` 标注为不再保证用于屏蔽屏幕捕获的遗留常量（*A legacy constant that macOS no longer uses*）。**V2.0 不在主路径承诺 macOS 下对 Zoom / 腾讯会议 / Teams / OBS 完全隐身**。
2. **修复 Inkcap 自身录屏排除漏洞（高可靠）**：
   - 现状证据：[macos_rec_bridge.m](../crates/inkcap-rec/src/macos_rec_bridge.m#L1517-L1522) 中 `pid_t myPid = getpid();` 仅获取了独立子进程 `inkcap-rec` 自身 PID，**主进程创建的 Pin 贴图、AI 浮窗与提词器均未被 `SCContentFilter` 排除**。
   - 修订方案：在 [recording.rs](../crates/inkcap-app/src/recording.rs) 启动 `inkcap-rec` 时，收集当前处于保护状态的主进程窗口 `CGWindowID`，通过新 CLI 参数 `--exclude-window-ids id1,id2,...` 传入；`macos_rec_bridge.m` 构建 `SCContentFilter` 时遍历 `content.windows`，将命中 ID 的 `SCWindow` 合并进 `excludingWindows:`（对应 `initWithDisplay:excludingApplications:exceptingWindows:` 的等效排除接口或 `initWithDisplay:excludingWindows:`，在 M0 验证具体 `ScreenCaptureKit` 重载）。
3. **Inkcap 自身截图排除**：全屏/区域/活动窗口截图前，记录受保护窗口的 `CGWindowID`；若走 `xcap` 抓取的整屏合成图无法直接按单窗剔除，则在截图采集前后临时隐藏受保护窗口或切换为排除列表（在 M0 实测无闪烁体验与耗时）。
4. **macOS 第三方会议/录屏兼容预研（M0 门禁）**：在 M0 阶段单独编写原型，实测目标 macOS 版本上 Zoom / 腾讯会议 / Teams / OBS 对受保护窗口的真实表现；只有拿到实机证据后，才在设置说明中列出「已实测兼容性表」，否则 macOS 统一如实标记为 `OwnCaptureOnly`。

#### Windows 真实技术方案（修正 P0 #2）

1. **调用前主动校验系统版本**：通过 `ntdll.dll` 的 `RtlGetVersion`（避免受应用清单影响导致 `GetVersionExW` 失真）获取真实 `dwBuildNumber`：
   - `Build < 19041`（Windows 10 2004 之前）：**绝对禁止传入 `WDA_EXCLUDEFROMCAPTURE`**（否则 API 会静默成功并按 `WDA_MONITOR` 渲染成黑色遮挡框），直接跳过调用并返回 `CaptureProtection::Unsupported`。
2. **调用前校验窗口资格**：检查 `hwnd` 非空、属于当前进程（`GetWindowThreadProcessId`）且为顶层窗口（`GetAncestor(hwnd, GA_ROOT) == hwnd`）；不满足返回 `Failed`。
3. **首帧前设置 + 调用后回读校验**：
   - 窗口**首次 `ShowWindow` 之前**即完成 `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`，防止首帧画面短暂泄露进共享流。
   - 调用后立即通过 `GetWindowDisplayAffinity(hwnd, &actual)` 回读确认：
     - 期望排除且 `actual == WDA_EXCLUDEFROMCAPTURE` → `SystemBestEffort`；
     - 否则 → `Failed`（尝试恢复 `WDA_NONE` 防止残留异常状态）。
4. **Inkcap 自身录屏排除**：Windows 端同步支持 `--exclude-window-ids`（传入受保护 `HWND` 值）以便非 `WDA_EXCLUDEFROMCAPTURE` 路径同样对齐；对于启用了 `WDA_EXCLUDEFROMCAPTURE` 的窗口，WGC 与 DXGI 捕获本身也会排除。

#### 覆盖窗体与默认策略

| 窗体 | 默认策略 | 切换入口 | 状态呈现 |
| :--- | :--- | :--- | :--- |
| **刘海提词器**（`teleprompter`） | 默认请求开启保护 | 顶栏保护图标按钮 | 如实显示 `OwnCaptureOnly` / `SystemBestEffort` / `Unsupported` |
| **Pin 贴图**（[pin_manager.rs](../crates/inkcap-app/src/pin_manager.rs)） | 跟随 `general.default_exclude_from_capture`（默认 `false`） | 右键菜单「捕获保护」勾选项 + 窗内快捷键 `⌘E` / `Ctrl+E` | `softbuffer` 缓冲右上角 14×14 极轻角标（区分颜色/图标） |
| **AI 浮窗**（[ai_session.rs](../crates/inkcap-app/src/ai_session.rs)） | 跟随 `general.default_exclude_from_capture`（默认 `false`） | 顶栏保护图标按钮 | 顶栏紧凑徽章 |
| **AI 改写浮窗**（`ai-rewrite`） | 跟随 `general.default_exclude_from_capture`（默认 `false`） | 顶栏保护图标按钮 | 顶栏紧凑徽章 |

### 3.2 刘海提词器（`teleprompter` Feature，修正 P2 #12）

#### 正交状态模型（消除解锁穿透误播放 bug）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Editing,
    Paused,
    Playing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeleprompterState {
    pub playback: PlaybackState,
    pub click_through: bool,
    pub capture_protection: CaptureProtection,
}
```

```mermaid
stateDiagram-v2
    [*] --> Open: "唤起 (创建 wry + 注册动态热键)"
    state Open {
        state "playback (播放态)" as PB {
            Editing --> Playing: "点击播放 / 播放热键"
            Playing --> Paused: "暂停 / 滚轮微调 / 到达末尾"
            Paused --> Playing: "继续播放"
            Paused --> Editing: "点击编辑"
            Editing --> Paused: "退出编辑"
        }
        --
        state "click_through (穿透态)" as CT {
            Interactive --> PassThrough: "锁定穿透 (仅解锁热键已注册成功)"
            PassThrough --> Interactive: "解锁热键 / 托盘解锁"
        }
    }
    Open --> [*]: "关闭 (自动保存草稿 + 注销动态热键 + 销毁 WebView)"
```

- **正交保证**：进入或解除 `PassThrough` **完全不改动** `playback` 状态；若在 `Paused` / `Editing` 下锁定穿透，解锁后仍保持原 `Paused` / `Editing` 状态与滚动位置。
- **热键失败门禁**：尝试进入穿透前必须确认「解锁穿透」动态全局热键已成功注册；若注册失败（如被其他应用占用），**禁止进入穿透模式**并弹出提示引导修改热键。
- **生命周期约束**：提词器可见或播放期间**禁止任何闲置 TTL 自动销毁**；仅在用户显式关闭时保存未保存草稿、注销动态热键并销毁 WebView。

#### 坐标转换、刘海贴靠与多屏边界

- **macOS**：遍历 `NSScreen.screens` 选取光标所在屏（回退主屏）。注意 AppKit 原点在左下角而 `tao` 窗口坐标通常以主屏左上角为原点，须显式做 Y 轴翻转转换：
  - `tao_y = primary_screen.frame.height - (target_max_y - window_offset_from_top)`
  - 若 `target.safeAreaInsets.top > 0`（带刘海 MacBook）：`target_max_y = target.frame.maxY - target.safeAreaInsets.top - 4`；
  - 否则：`target_max_y = target.visibleFrame.maxY - 6`。
- **Windows**：复用 [capture.rs](../crates/inkcap-platform/src/windows/capture.rs) 中的显示器枚举与 `GetDpiForMonitor` 缩放比，使用 `MonitorFromPoint` + `GetMonitorInfoW` 的 `rcWork` 计算逻辑坐标贴靠顶部居中，并在混合 DPI 副屏下显式校准窗口尺寸与位置。
- **热插拔/分辨率变化**：收到显示器配置变更或窗口重新显示时，校验缓存偏移量是否仍在任一可见工作区内；越界则自动复位至光标所在屏顶部居中。

#### 鼠标穿透锁定陷阱规避

- **macOS**：`[nsWindow setIgnoresMouseEvents:enabled]`，保持 `NSFloatingWindowLevel` 与 `hidesOnDeactivate = NO`。
- **Windows**：直调 Win32 API 增删 `GWL_EXSTYLE` 中的 `WS_EX_TRANSPARENT`（保留 `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`），随后 `SetWindowPos(..., SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED)`。**禁止**在之后调用 `tao` 的 `set_visible` 或 `set_ignore_cursor_events`（见 [window_ext.rs](../crates/inkcap-platform/src/windows/window_ext.rs#L211-L212) 已知覆盖问题）。
- **双重保险**：穿透态下右上角显示极小提示 pill（如 `⌥⌘L 解锁穿透`），托盘菜单同步提供「解锁提词器穿透」与「关闭提词器」。

#### 多稿存储与未保存保护

- 存储路径：`<app_data_dir>/teleprompter/scripts.json`（原子写盘，上限 10 份，每份正文 ≤ 64 KB）。
- 未保存处理：编辑态输入停顿 `800ms` 自动防抖落盘；关闭窗口前若仍有脏缓冲，同步 flush 写入后再销毁 WebView。
- 排版与滚动：前端自研轻量转义渲染器（`# / ##`、`**加粗**`、`==高亮==`、`---`）；`requestAnimationFrame` 时间戳驱动匀速滚动，`wheel` 实时接管微调；支持宽度（360–900）、高度（110–420）、字号（16–36 px）、速度（15–120 px/s）、透明度（0.35–0.95）、视线参考线及 1 行 CSS 左右镜像开关（`transform: scaleX(-1)`）。

```rust
#[cfg(feature = "teleprompter")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeleprompterConfig {
    pub enabled: bool,
    pub hotkey: String,              // macOS: Control+Alt+Super+T / Win: Control+Alt+T
    pub toggle_play_hotkey: String,  // macOS: Alt+Super+Space / Win: Control+Alt+Space
    pub toggle_lock_hotkey: String,  // macOS: Alt+Super+L / Win: Control+Alt+L
    pub exclude_from_capture: bool,  // 默认 true（实际能力受平台限制）
    pub font_size: u16,              // 默认 22
    pub speed_px_per_sec: u16,       // 默认 38
    pub opacity: u8,                 // 35..=95，默认 78
    pub width: u32,                  // 默认 560
    pub height: u32,                 // 默认 170
    pub remember_position: bool,     // 默认 false
    pub offset_x: i32,
    pub offset_y: i32,
    pub active_script_id: String,
}
```

---

## 4. 模块二：全局 AI 写作与安全原地改写（⑥，`ai-rewrite`）

> 评审结论明确指出：AI 纯文本调用链路（OpenAI Compat / Anthropic / Gemini + `SecretStore`）已在当前代码库验证可靠；**真正的高风险集中在「跨应用选区抓取、剪贴板完整保护、以及回写目标一致性校验」**。本章按「宁可降级复制，绝不误贴或丢数据」原则重新设计。

### 4.1 选区抓取分类、终端与 VS Code 边界（修正 P1 #5）

```rust
#[derive(Debug, Clone)]
pub enum SelectionResult {
    /// 通过 AX/UIA 等语义接口确认为真实用户选区
    Selected(String),
    /// 明确确认无选区（光标态）→ 自动进入起草写作模式
    Empty,
    /// 通过剪贴板兜底拿到文本但无法确认是否为真实选区
    /// （如 VS Code editor.emptySelectionClipboard 复制的整行）→ 浮窗内由用户确认模式
    Unknown(String),
    /// 目标应用禁止自动模拟复制（如终端）或不支持
    Unsupported { reason: &'static str },
    /// 当前剪贴板或抓取内容命中敏感隐私标记，禁止自动抓取/覆盖
    Sensitive,
    /// macOS 缺少辅助功能权限
    NoPermission,
}
```

- **终端与高危应用黑名单**：按 Bundle ID / 进程名识别常见终端（macOS：`com.apple.Terminal`、`com.googlecode.iterm2`、`dev.warp.Warp-Stable`、`org.alacritty`、`net.kovidgoyal.kitty`、`com.github.wez.wezterm`；Windows：`WindowsTerminal.exe`、`cmd.exe`、`powershell.exe`、`pwsh.exe`、`ConEmu*.exe`）。在未取得 AX/UIA 选区时**绝对禁止发送模拟 `Ctrl+C`**（防止中断正在执行的进程），直接返回 `Unsupported`。
- **VS Code 等空选区整行复制防误判**：若 L1（AX / UIA）未明确报告非空选区而退回 L2 模拟复制拿到了文本，一律包装为 `SelectionResult::Unknown(text)`——浮窗显示「检测到以下文本，请确认操作：**改写此内容** / **忽略并进入起草**」，避免用户光标停在代码行上误把整行发给模型。
- **输入法（IME）组合态保护**：前端所有 `keydown` 处理（`Enter` / `⇧Enter` / 数字键预设）均先检查 `if (e.isComposing || e.keyCode === 229) return;`，防止中文/日文输入法选词按回车误触提交或写回。

### 4.2 目标一致性校验与安全降级（修正 P0 #3）

```rust
#[derive(Debug, Clone)]
pub struct SelectionSnapshot {
    pub process_id: u32,
    pub window_id: u64,
    /// 用于拦截浏览器切标签页、IDE 切文件等 PID/HWND 不变但上下文已变的场景
    pub window_title: Option<String>,
    pub focused_element: Option<ElementIdentity>,
    pub selected_text: String,
    pub selection_range: Option<TextRange>,
    pub captured_at: Instant,
}
```

```mermaid
flowchart TD
    A["用户确认改写 (Enter / Shift+Enter)"] --> B["隐藏浮窗并恢复原窗口"]
    B --> C{"实际前台 PID + WindowID 匹配?"}
    C -- "否 (超时或系统拒绝切换)" --> H["自动降级: 保留结果 + 一键复制并说明原因"]
    C -- "是" --> D{"window_title 未变化?"}
    D -- "否 (如浏览器已切标签页)" --> H
    D -- "是" --> E{"焦点控件和选区或插入位置可验证且一致?"}
    E -- "否 (光标移走/内容已改/范围变)" --> H
    E -- "是" --> F["执行 ClipboardTransaction 安全写回 (替换/追加)"]
    F --> G["校验所有权后恢复原剪贴板"]
```

- **激活校验替代盲等 `70ms`**：调用 `activate_app_by_pid` / `SetForegroundWindow` 后，每 `15ms` 轮询实际前台窗口（上限 `300ms`），**验证真实前台 PID 与 WindowID 均匹配**；Windows 若 `SetForegroundWindow` 失败或被系统前台锁拦截，直接进入降级复制，绝不继续模拟按键。
- **原例外已撤销**　即使 PID、窗口标题和时间均匹配，只要无法复核控件、选区或插入位置，就保留结果供用户主动复制。
- **三种落盘模式**：
  - `Enter` **原地替换**：校验通过 → 写入结果 → 模拟 `⌘V`/`Ctrl+V` → 延迟 `250ms` 安全恢复；
  - `⇧Enter` **追加在原文下方**：校验通过 → 发 `Right` 取消选区 → 粘贴 `"\n\n" + result`（**绝不模拟物理 `Enter` 键**，防微信/飞书/Slack 误发消息）→ 延迟 `250ms` 安全恢复；
  - `⌘C` / `Ctrl+C` **仅复制**：用户主动写入剪贴板，失败时保留结果并提示重试。

### 4.3 统一剪贴板临时事务与防竞态保护（修正 P0 #4）

#### 解决现有 `clipboard_ctrl.rs` 抑制竞态

现有 [clipboard_ctrl.rs](../crates/inkcap-app/src/clipboard_ctrl.rs#L159) 仅维护单个 `ignore_change_count: Arc<AtomicI64>`，无法覆盖 AI 改写连续多步的剪贴板变更（模拟复制 → 恢复 → 写入结果 → 模拟粘贴 → 再次恢复）。

原方案拟在 `inkcap-platform` / `inkcap-app` 之间引入统一的 **剪贴板抑制租约（`ClipboardSuppressGuard`）**：

- 共享状态：`suppress_depth: Arc<AtomicU32>` + `ignore_change_count: Arc<AtomicI64>`（Drop 时原子递减并在归零前刷新最新 `changeCount` / 序列号）。
- [clipboard_ctrl.rs](../crates/inkcap-app/src/clipboard_ctrl.rs) 后台轮询线程看到 `suppress_depth > 0` 时直接跳过本轮采集；租约归零后以最新 `changeCount` 对齐基准，彻底避免多步操作间歇漏网污染剪贴板历史。

#### 完整格式保护与所有权校验协议

1. **操作前安全预检（绝不毁掉用户图片/文件/富文本）**：
   - 检查敏感隐私标记（macOS `ConcealedType` / `TransientType` / `AutoGeneratedType` / 1Password；Windows `ExcludeClipboardContentFromMonitorProcessing` / `Clipboard Viewer Ignore` / `CanIncludeInClipboardHistory == 0`）→ 命中则直接返回 `SelectionResult::Sensitive`，**禁止任何自动模拟复制或覆盖**。
   - 检查剪贴板格式构成：
     - **完全空** 或 **仅含可无损恢复的小体积纯文本（如 ≤ 1 MiB）** → 允许进入 L2 剪贴板兜底与回写恢复事务；
     - **含图片、文件列表、HTML/RTF 富文本、Excel 单元格或 IDE 自定义二进制格式** → 无法保证 100% 无损恢复时，**默认禁止自动覆盖剪贴板**（抓取阶段直接降级，回写阶段提示「剪贴板含非纯文本内容，请确认是否覆盖或手动粘贴」）。
2. **模拟复制后二次敏感检测**：L2 模拟复制取得新剪贴板内容后，再次执行隐私类型检查；若目标应用（如密码管理器）写入了敏感标记，立即丢弃结果并返回 `Sensitive`，禁止将敏感文本送入 AI。
3. **两阶段严格所有权校验**：
   - 记录每次 Inkcap 写入后的预期 `expected_seq`（macOS `changeCount` / Windows `GetClipboardSequenceNumber()`）。
   - **无论是抓取阶段还是写回 `250ms` 后恢复阶段**，在执行恢复前必须重新读取当前系统序列号：仅当 `current_seq == expected_seq` 时才执行恢复；若已不等（说明用户在期间主动复制了新内容），**立即放弃恢复**，绝不覆盖用户新数据。
4. **异常收尾规则**：超时、请求取消、窗口关闭或连续热键重入（Mutex 串行化事务）时，均在租约 Drop 阶段尝试基于所有权校验安全恢复原纯文本快照，确保监听抑制计数必定归零。

### 4.4 模型配置与预设指令

沿用已验证可用的 `inkcap-ai` 纯文本流（`openai_compat.rs` / `anthropic.rs` / `gemini.rs` 均支持空 `image_bytes`）与 `SecretStore`。

```rust
#[cfg(feature = "ai-rewrite")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiRewriteConfig {
    pub enabled: bool,
    pub hotkey: String,                    // macOS: Control+Alt+Super+W / Win: Control+Alt+W
    pub provider_override: Option<String>, // None = 跟随 ai.active_provider
    pub model_override: Option<String>,    // None = 跟随所选 provider 默认 model
    pub restore_clipboard: bool,           // 默认 true
    pub panel_idle_ttl_secs: u64,          // 默认 20
    pub presets: Vec<AiRewritePreset>,     // 默认内置 6 项：润色/互译/正式/口语/纠错/扩写
}
```

浮窗尺寸 `560 × 400`，展示模式徽章（改写 / 确认 / 起草 / 仅复制降级）、当前模型与本地/云端标识、捕获保护徽章、流式输出与中断重试、补充指令输入框与键位提示。

---

## 5. 模块三：截图内容「零库秒搜」（③，`screenshot-search` + `crates/inkcap-search`）

### 5.1 总体架构与单写入者路径队列（修正 P1 #6、#7 & P2 #10）

```mermaid
flowchart TD
    subgraph IN["触发与重构挂接"]
        SAVE["Saves::complete -> SaveCompletion\n(含去重后的真实 saved_path)"]
        BACK["手动「补建历史索引」\n(扫描 save_dir, 可取消)"]
    end

    subgraph OCRW["轻量路径队列 + 单并发 OCR"]
        Q["IndexJob { path, mtime, size }\n(有界路径队列, 不持有积压 RGBA)"]
        W["OCR Worker (单并发)\n按需解码 -> 最长边 2560 降采样 -> NativeOcr -> 立即释放"]
    end

    subgraph WRITER["唯一单写入者 (crates/inkcap-search)"]
        CMD["mpsc::Sender[IndexCommand]\nUpsert | Remove | PruneMissing | Compact | Clear(gen) | Flush | Shutdown"]
        LOCK["文件锁 (多实例协调) + 原子写"]
        JSONL["screenshot_index.jsonl"]
        SPOT["macOS 可选 Spotlight 注释追加\n(默认关闭, 保留原注释)"]
    end

    subgraph READ["按需检索 (TTL 释放)"]
        HK["热键 ⌃⌥⌘F / Ctrl+Alt+F"]
        UI["SearchPanelHandle (820×540 wry)\nIPC 仅传不透明 entry_id"]
    end

    SAVE --> Q
    BACK --> Q
    Q --> W --> CMD
    W -.->|"sync_spotlight_comment=true"| SPOT
    CMD --> LOCK --> JSONL
    HK --> UI
    JSONL -.->|"按需加载 (规模分级)"| UI
```

### 5.2 `Saves::complete` 返回值重构与 Retina 一致性（修正 P2 #10）

现状 [image_jobs.rs](../crates/inkcap-app/src/image_jobs.rs#L144) 的 `complete` 仅返回 `(Save, bool)`，丢失了 [main.rs](../crates/inkcap-app/src/main.rs#L1853) `save_rgba_file` 重名去重后的真实路径。

```rust
pub struct SaveCompletion {
    pub save: Save,
    pub saved_path: Option<PathBuf>,
}

impl Saves {
    pub fn complete(&mut self, result: Result<PathBuf, String>) -> SaveCompletion { ... }
}
```

- 同时覆盖正常运行与 `Saves::shutdown` 两种保存完成分支。
- 仅在 `screenshot_search.enabled == true` 且 `saved_path` 为 `Some(path)` 时构造 `IndexJob { path, mtime, size }` 入队，保证索引记录的路径、文件大小与 Retina 降采样后的最终图片尺寸 **100% 与磁盘一致**。

### 5.3 OCR 峰值内存治理（修正 P1 #6）

4K/5K 原始 RGBA 每像素 4 字节，若积压 16 份原始缓冲会导致峰值高达 **506–900 MiB**，严重违背 [image_jobs.rs](../crates/inkcap-app/src/image_jobs.rs#L102) 现有的连续 4K 治理红线。

- **修订方案**：队列**统一只保存轻量 `IndexJob { path, mtime, size }`**（每条约 100–200 字节，上限 64 条）。
- 单并发 Worker 取出任务后：校验文件仍存在且 `(mtime, size)` 匹配 → 解码图片 → 最长边 > `2560px` 等比降采样 → 调用 `NativeOcr` → **立即 drop 解码与降采样缓冲**。
- 同一时刻内存里最多只有 **1 张**工作图像（最坏 5K 解码峰值远低于积压模式，且与前台保存队列彻底解耦）。

### 5.4 单写入者（Single-Writer）一致性模型（修正 P1 #7）

所有索引变更严禁直接并发写文件或独立 `tmp + rename`，一律通过唯一后台任务 `IndexWriter` 串行消费：

```rust
pub enum IndexCommand {
    Upsert { generation: u64, entry: IndexEntry },
    Remove { path: PathBuf },
    PruneMissing { entries: Vec<(PathBuf, i64, u64)> },
    Compact,
    Clear { new_generation: u64 },
    Flush { reply: oneshot::Sender<()> },
    Shutdown { reply: oneshot::Sender<()> },
}
```

一致性与崩溃恢复保障：
- **消除压缩丢数据**：`Compact` 与 `Upsert` 在同一 `IndexWriter` 串行队列内执行，绝不会在压缩 `tmp → rename` 窗口期间覆盖新写入记录。
- **半行恢复补充**　取得独立写锁后，首次追加前检查尾行。完整记录缺换行时补齐换行，截断残行则回退到最后一条完整记录的边界。中间坏行跳过并在压缩时清理。
- **格式版本与迁移**：每条记录携带 `"v": 1`，不识别版本按规则迁移或安全跳过。
- **清空与关闭竞争防护**：`Clear` 原子递增 `generation` 并取消当前补建 `CancellationToken`；所有旧 `generation` 的在途 OCR 结果到达 `IndexWriter` 时被直接丢弃。功能关闭后拒绝创建新索引文件。
- **多实例写入协调**：通过轻量咨询式文件锁（Unix `flock` / Windows 锁文件）保护 `Compact` 与追加写入。
- **退出策略**：应用退出时丢弃尚未开始的队列任务，给在途写入最多 `500ms` 的 `Shutdown` 排空预算。

### 5.5 基于 UTF-8 实算的内存预算与规模分级（修正 P1 #8）

Rev 1 估算「1,000 条 0.3–0.6 MB」过于乐观。按中文 UTF-8（每汉字 3 字节）重新估算 1,000 条**纯正文**体积（不含路径、元数据、HashMap 与搜索中间开销）：

| 单张截图 OCR 平均体量 | 1,000 张纯文本大小 | 备注 |
| :--- | :---: | :--- |
| 100 汉字 | ~0.29 MiB | 极简 UI/提示弹窗 |
| 300 汉字 | ~0.86 MiB | 日常文档/聊天片段 |
| 1,000 汉字 | ~2.86 MiB | 长代码/网页正文 |
| 3,000 汉字 | ~8.58 MiB | 密集文档/表格 |
| 达 16 KiB 上限 | ~15.63 MiB | 极端最坏情况 |

规模分级与容量策略（最终分界值由 M3 Release Benchmark 校准）：

| 索引规模 | 检索与内存策略 |
| :--- | :--- |
| `≤ 1,000` 条 | 按需全量加载到紧凑内存表，面板 TTL 释放 |
| `1,000 – 10,000` 条 | 紧凑索引结构（小写归一化文本按需/惰性匹配），限制返回 Top-K（默认 50 条） |
| `> 10,000` 条 | 分片或流式分批读取检索，避免一次性驻留全量文本 |
| 超过容量上限（默认 `max_entries: 10_000`） | 提示用户清理或自动淘汰最旧记录；支持可选 `retention_days` 自动过期 |

### 5.6 隐私规则、文件一致性校验与 IPC 安全加固（修正 P1 #9）

- **默认关闭（Opt-in）**：`ScreenshotSearchConfig.enabled` 默认为 `false`；用户首次开启时以明确提示告知「将把截图内识别到的文字持久保存在本地 JSONL 索引中」。
- **与内存历史的关系**：明确区分「托盘最近截图（仅内存，退出清空）」与「截图秒搜索引（持久化磁盘，需在搜索设置或面板单独清空）」。
- **原图删除与同路径覆写防护**：
  - 每次展示候选与执行动作前校验文件存在且 `(mtime, size)` 与索引一致；
  - 若原图已删除 → 过滤展示并异步派发 `IndexCommand::PruneMissing` 持久化清除 OCR 明文残留；
  - 若同路径文件 `(mtime, size)` 已变更 → 标记为过期不展示旧 OCR 文字，可选触发重索引。
- **Spotlight 注释安全规则**：
  - 默认 `false`，在设置中明确提示「Finder 注释可能随文件复制、AirDrop 或云盘同步离开本机」。
  - 开启时**先读取原有 `kMDItemFinderComment`**，使用受控分隔块（如 `<!--inkcap-ocr-->...<!--/inkcap-ocr-->`）更新/追加，**绝不覆盖用户原有注释**。
- **安全 IPC（禁止前端直传任意路径）**：
  - 搜索结果列表为每条结果分配本次会话内不透明 `entry_id: u64`；
  - 前端所有操作仅传递 `entry_id`，由 Rust 后端从可信索引表解析真实路径并再次复核文件状态。

```rust
#[cfg(feature = "screenshot-search")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotSearchConfig {
    pub enabled: bool,                // 默认 false (Opt-in)
    pub hotkey: String,               // macOS: Control+Alt+Super+F / Win: Control+Alt+F
    pub panel_idle_ttl_secs: u64,     // 默认 20
    pub sync_spotlight_comment: bool, // 仅 macOS 生效，默认 false
    pub max_text_bytes: usize,        // 默认 16384
    pub max_entries: usize,           // 默认 10000
    pub retention_days: Option<u32>,  // None = 仅按 max_entries 控制
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SearchPanelIpc {
    Hide,
    Query { text: String, limit: usize },
    RequestPreview { entry_id: u64 },
    CopyImage { entry_id: u64 },
    CopyText { entry_id: u64 },
    PinImage { entry_id: u64 },
    EditImage { entry_id: u64 },
    SendToAi { entry_id: u64 },
    #[cfg(feature = "lan-share")]
    ShareImage { entry_id: u64 },
    RevealFile { entry_id: u64 },
    StartBackfill,
    CancelBackfill,
    CompactIndex,
    ClearIndex,
}
```

检索打分（`crates/inkcap-search/src/query.rs`）：空格分词 AND 匹配（忽略 ASCII 大小写），文件名命中加权 + 词频密度 + 时间新鲜度；提取带前后文偏移的高亮区间并由前端安全转义后包裹 `<mark>`。

---

## 6. 安全隐私、可复现性能验收与双端坑点清单

### 6.1 隐私与安全基线

- **本地优先**：截图 OCR、JSONL 索引、提词器多稿 100% 本地存储；AI 改写仅将用户确认的文本发送至用户自选 Provider，顶栏明确标注本地/云端。
- **诚实的捕获保护**：macOS 未经 M0 实测确认前不宣称对第三方会议/录屏隐身；Windows 旧版本绝不使用 `WDA_MONITOR` 制造黑块。
- **剪贴板卫生**：敏感标记与非纯文本内容默认禁覆；两阶段所有权校验防竞态覆盖；抑制租约协调监听线程。
- **XSS 防护**：提词器轻量 Markdown 与搜索高亮 `<mark>` 均先做 HTML 实体转义再生成标签。

### 6.2 可复现性能基准协议（替代无依据绝对指标）

| 指标 | 参考目标（以 M0/M3 实测校准） | 验收方法 |
| :--- | :---: | :--- |
| Base 包体积增量 | 对比 v1.6.1 实测记录 | 同硬件、同架构、同 Release 参数，统计主程序、资源、图标与平台桥接总增量 |
| Full 包体积增量 | 参考 ≤ 250–350 KB（实测修正） | 对比仅 `clipboard + lan-share` 构建 |
| 闲置常驻 RSS | 目标 ≤ 20 MB | 分别统计**主进程**与 **WebView 子进程**，静置 60s 采样 |
| 面板反复开关稳定性 | **无持续 RSS 增长** | 连续打开/关闭提词器、改写、搜索面板各 **50 次**，观察 TTL 回收后内存曲线 |
| 1,000 条 JSONL 冷加载与检索 | 记录 P50 / P95 / Max | 使用**真实中英文混排截图 OCR 数据集**（覆盖 100/300/1000/3000 汉字档位）运行 Release Benchmark |
| 面板唤醒延迟 | 记录 P50 / P95 / Max | 严格区分**首次冷启动**、**热重开**、**TTL 销毁后重开**三组数据 |
| 连续 4K 截图 OCR 峰值内存 | 严格受控在单图级别 | 连续快速保存 10 张 4K 截图，采样主进程峰值 RSS 与队列长度 |

### 6.3 双端真实工程坑点总表

| 坑点 | 影响范围 | 对策 |
| :--- | :--- | :--- |
| macOS `NSWindowSharingNone` 已废弃 | macOS 捕获保护 | 如实标注 `OwnCaptureOnly`；`inkcap-rec` 显式 `--exclude-window-ids`；第三方捕获进 M0 预研 |
| `inkcap-rec` `getpid()` 仅排除子进程 | macOS 自身录屏 | 主进程传递受保护 `CGWindowID` 列表由 `SCContentFilter` 排除 |
| Win10 < 19041 传 `WDA_EXCLUDEFROMCAPTURE` 静默变黑框 | Windows 捕获保护 | 调用前 `RtlGetVersion` 校验 Build ≥ 19041，旧版跳过并返回 `Unsupported` |
| 浏览器切标签页时 PID/HWND 不变 | 双端 AI 改写 | `SelectionSnapshot` 纳入 `window_title` 与控件/选区校验，失败降级复制 |
| `SetForegroundWindow` 可能被系统拒绝 | Windows AI 改写 | 轮询校验真实前台窗口而非固定等 `70ms`，失败降级复制 |
| 剪贴板非纯文本（图片/文件/Excel）被覆盖 | 双端 AI 改写 | 预检发现不可无损恢复格式默认禁覆；两阶段所有权校验 |
| VS Code 无选区复制整行 / 终端 `Ctrl+C` 杀进程 | 双端 AI 改写 | 终端直接 `Unsupported`；L2 未知文本标 `Unknown` 由用户确认；IME 组合态忽略快捷键 |
| 16 张 4K/5K RGBA 积压达 506–900 MiB | 双端截图秒搜 | 轻量路径队列 + 单并发按需解码降采样并立即释放 |
| 压缩 `tmp + rename` 与新增并发丢记录 | 双端截图秒搜 | 唯一 `IndexWriter` 单写入者串行处理全部变更 + 文件锁 + `generation` |
| `tao` `apply_diff` 覆盖 `GWL_EXSTYLE` | Windows 提词器 | 直调 Win32 API 并 `SWP_FRAMECHANGED`，之后禁调 `tao` 对应方法 |
| 原生 OCR 文本随 Finder 注释同步泄露 | macOS 截图秒搜 | 默认关闭，明示传播风险，更新时保留原有注释 |

---

## 7. 原 M0 → M5 实施路线（已暂停）

```mermaid
flowchart TD
    A["M0 高风险技术验证原型"] --> B["M1 Feature 与基础设施"]
    B --> C["M2 刘海提词器"]
    B --> D["M3 截图零库秒搜"]
    B --> E["M4 全局 AI 写作与安全改写"]
    C --> F["M5 双端集成与性能验收"]
    D --> F
    E --> F
    F --> G["原发布节点（已撤销）"]
```

| 阶段 | 主要内容 | 核心验收重点 |
| :--- | :--- | :--- |
| **M0 · 高风险技术验证原型** | • macOS 实机验证 `SCContentFilter` 排除主进程 `CGWindowID` 与第三方会议/录屏真实表现<br>• Windows 验证 `RtlGetVersion` + `SetWindowDisplayAffinity` + `GetWindowDisplayAffinity` 回读<br>• 双端验证 AX/UIA `SelectionSnapshot`、VS Code 空选区、终端过滤与剪贴板所有权事务原型 | 产出平台能力实测矩阵；明确 macOS 第三方防共享是否发布或保持 `OwnCaptureOnly` |
| **M1 · Feature 脚手架与基础设施** | • `inkcap-app/Cargo.toml` 显式依赖矩阵 + 放宽 `ImageAction::Edit` 门控<br>• `inkcap-ui-web/build.rs` 条件块 + `scripts/test-features.sh` 交叉矩阵与 Base 产物检查<br>• 重构 `Saves::complete -> SaveCompletion`<br>• 通用分级 `CaptureProtection`、`inkcap-rec --exclude-window-ids` 与防忘角标 | 全 Feature 矩阵编译通过；Base 产物零残留；`inkcap-rec` 确实排除受保护主进程窗口；Pin/AI 徽章文案诚实 |
| **M2 · 刘海提词器（`teleprompter`）** | • 正交状态机 `TeleprompterState` + 热键失败禁穿透门禁<br>• macOS 坐标翻转与刘海贴靠 + Windows 混合 DPI 定位 + 热插拔重定位<br>• 滚动引擎、多稿防抖自动保存、关窗销毁 | 暂停态进出穿透不误播放；热键冲突禁止穿透；穿透期间可点击下方窗口；热插拔不丢窗 |
| **M3 · 截图零库秒搜（`inkcap-search`）** | • 单写入者 `IndexWriter` + 崩溃半行恢复 + 原子压缩 + 文件锁 + `generation` 取消<br>• 轻量路径队列 + 单并发 OCR Worker + `entry_id` 安全 IPC<br>• Opt-in 默认关闭 + 删除持久化清理 + Spotlight 保留原注释<br>• Release Benchmark 校准规模阈值 | 并发压缩零丢数据；连续 10 张 4K 截图峰值内存受控；原图删除后明文清除；Spotlight 不覆盖原注释；联动全通 |
| **M4 · AI 写作与安全改写（`ai-rewrite`）** | • `SelectionResult` 六态 + 终端黑名单 + VS Code `Unknown` 确认 + IME 防护<br>• `SelectionSnapshot` 窗口/标题/控件一致性校验与失败降级复制<br>• `ClipboardSuppressGuard` 租约与非纯文本禁覆/二次敏感检测 | 浏览器切标签页、系统拒切前台、图片剪贴板、终端触发、中文 IME 选词等异常路径**零误贴、零丢剪贴板、零杀进程** |
| **M5 · 双端集成与性能验收** | • 同硬件对比 v1.6.1 的体积、RSS（主进程 + WebView）、冷/热/TTL 延迟 P50/P95/Max<br>• 50 次面板反复开关稳定性测试 + 真实中英文数据集基准<br>• 异常路径回归清单签署 | 满足第 6.2 节基准协议，无持续 RSS 增长；双端打包校验通过后提交复评 |


</details>
