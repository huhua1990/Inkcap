<div align="center">

<img src="docs/assets/inkcap.png" width="84" alt="Inkcap">

# Inkcap

**macOS 与 Windows 上的轻量截图、标注和录屏工具**

截图后即可标注、置顶对照、离线 OCR 或录屏快剪。<br>
按需接入自己的 AI，翻译截图、提取表格，或先编辑文字再交给模型处理。<br>
Full 版额外提供剪贴板历史、电脑局域网直传，以及扫码与手机互传原图、文字和文件。

[![最新版本](https://img.shields.io/github/v/release/huhua1990/Inkcap?style=flat&color=3478F6)](https://github.com/huhua1990/Inkcap/releases)
[![GitHub Stars](https://img.shields.io/github/stars/huhua1990/Inkcap?style=flat&color=F59E0B)](https://github.com/huhua1990/Inkcap/stargazers)
[![macOS 与 Windows 持续集成](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/huhua1990/Inkcap/actions/workflows/ci.yml?query=branch%3Amain)
[![GPL-3.0 + 商业双协议](https://img.shields.io/badge/license-GPL--3.0--only%20%2F%20Commercial-3478F6)](LICENSE)

[**下载 Inkcap**](#下载与安装)　·　[功能预览](#功能预览)　·　[局域网互传](#局域网互传)　·　[快捷键](#默认快捷键)　·　[数据与隐私](#数据与隐私)　·　[本地开发](#本地开发)　·　[支持项目](#支持项目)

![Inkcap 深色标注编辑器。用编号、红框和箭头标出访问量与流量峰值，用马赛克遮住邮箱](docs/assets/annotate.png)

</div>

写周报时，框出增长数字，用箭头指向流量峰值，再给邮箱打上马赛克。**标好重点，直接复制到文档。**

| 日常场景 | Inkcap 能帮你做什么 |
| --- | --- |
| 对照资料写文档 | 按 `F3` 把图片或文字置顶。图片可缩放，长文可滚动、调整字号和双击编辑。 |
| 复制图片里的文字 | 系统 OCR 在本机识别。需要翻译、提取表格或解释报错时，可以把截图交给自己的 AI 模型。 |
| 演示一段操作 | 框选录制范围，分别控制系统声音和麦克风，剪去首尾，导出 MP4 或 GIF。 |
| 找回刚复制的内容 | Full 版可搜索图片、文字和链接，还能用片段填写模板，用快链打开搜索结果。 |
| 把手机照片放进文档 | 用电脑直传或手机扫码发送原图与文件，在电脑上直接标注、提取文字或复制到文档。需要 Full 版。 |

Inkcap 使用 Rust 编写，复用系统的文字识别、音视频编码和 WebView 能力。**截图、标注、贴图、OCR 和录屏都能离线使用**。AI 服务按需接入。

## 下载与安装

**Base** 支持截图、标注、贴图、OCR、AI 和录屏。**Full** 额外提供局域网互传、剪贴板历史、片段和快链。Full 首次启动时默认开启剪贴板监听。

### v1.10.0 本地候选版

Base 和 Full 共用下列能力。下方下载表对应已发布的 v1.9.1。

- **继续编辑**　在托盘「最近历史」中打开截图，按 `V` 选择标注，双击文字或气泡改字。浏览时用 `Page Up` 和 `Page Down` 翻页。重新打开后，撤销从这次编辑开始。
- **突出细节**　拖框创建原地放大镜，拖开镜面显示连接线。按需切换圆形、方形及 1.5、2、3、4 倍。选中聚光灯后按 `1` 至 `9` 调整暗度。
- **标注与旋转**　拖箭头中点调弧度，切换单向或双向。气泡尖端可独立拖动。输入三位或六位 HEX 后按回车确认。矩形和椭圆可分别设置描边色、填充色和填充透明度。左右旋转 90° 后文字、编号和气泡保持正向。
- **读取二维码**　框选后执行 OCR，在结果中选择二维码复制。HTTP(S) 网址需点击后才会打开。

写入截图历史时，实心遮挡、马赛克和模糊会合入底图。镜面内添加的遮挡会同步到原图及引用该区域的其他镜面。更早独立保存的文件和剪贴板副本各自保留。裁剪会保留跨界普通标注的完整内容，包括画布外的文字，可拖回继续编辑。详见 [V1.10 验收记录](docs/V1.10_QA.md)。

### 正式版 v1.9.1

- **编辑剪贴板图片**　复制图片后，按 macOS `⌃⌥⌘E` 或 Windows `Ctrl+Alt+E` 直接打开编辑器。可在「设置 → 快捷键」中改键、清除或恢复默认。
- **托盘菜单**　为「AI 文本处理」和「编辑剪贴板图片」增加图标，菜单右侧显示当前快捷键。
- **截图编辑器**　用双滑杆图标替换「加工」文字，悬停时显示「裁剪与压缩」提示。

#### v1.9 系列主要功能

- **图片加工**　在编辑器中裁剪、等比缩放、导出 PNG 或 JPEG。指定 JPEG 大小时先预览，若需降低分辨率会先征求确认。
- **标注与遮挡**　新增实心遮挡、编号起点调整和样式记忆。遮挡作用于导出成品，先前保存的原图和历史记录仍可能包含原始信息。
- **离线 OCR 整理**　在识别结果中合并断行、清理空格、提取网址和数字，随时恢复原文。
- **AI 快捷指令**　可自定义文字和图片指令，预览后点击发送。AI 文本处理默认使用 macOS `⌃⌥⌘T` 或 Windows `Ctrl+Alt+T`。旧配置保留已有绑定和空值，可在「设置 → 外接 AI」中启用默认键。
- **局域网互传（Full）**　从编辑器、贴图、剪贴板历史和录屏快剪发起互传，发送前核对成品与目标，失败后可重试。

Apple 芯片 Mac 推荐 ARM64，Intel Mac 请选择通用版。Windows 可以直接安装，也可以下载 ZIP 解压使用。

| 系统 | Base 基础版 | Full 全量版 |
| --- | --- | --- |
| macOS · Apple 芯片 | [ARM64 DMG](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-arm64.dmg) | [ARM64 DMG](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-full-arm64.dmg) |
| macOS · Intel 与 Apple 芯片 | [通用 DMG](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-universal.dmg) | [通用 DMG](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-full-universal.dmg) |
| Windows 10 / 11 x64 · 安装版 | [EXE](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-windows-x64-setup.exe) | [EXE](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-full-windows-x64-setup.exe) |
| Windows 10 / 11 x64 · 便携版 | [ZIP](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-windows-x64.zip) | [ZIP](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/Inkcap-1.9.1-full-windows-x64.zip) |

[版本说明](https://github.com/huhua1990/Inkcap/releases/tag/v1.9.1) · [SHA-256 校验清单](https://github.com/huhua1990/Inkcap/releases/download/v1.9.1/SHA256SUMS.txt) · [全部版本](https://github.com/huhua1990/Inkcap/releases)

<details>
<summary><strong>macOS 安装与权限</strong></summary>

1. 打开 DMG，将 Inkcap 拖到「应用程序」并启动。点击菜单栏中的 Inkcap 图标进入设置。
2. 首次截图时，在「系统设置 → 隐私与安全性 → 屏幕录制」中允许 Inkcap。部分系统将此项称为「屏幕与系统音频录制」。按系统提示重新打开应用。
3. 录制旁白时允许访问麦克风。Full 用户如需回车直接粘贴或全局关键词展开，请在「辅助功能」中允许 Inkcap。

</details>

<details>
<summary><strong>Windows 安装与运行环境</strong></summary>

1. 运行安装程序，或将便携版 ZIP 完整解压到固定目录。启动 `inkcap.exe`，将录屏程序 `inkcap-rec.exe` 保留在同一目录。
2. 从任务栏通知区域打开 Inkcap。设置、AI 和剪贴板面板使用 Microsoft Edge WebView2，缺少运行时时按安装器提示安装。
3. 录制旁白前，在系统隐私设置中允许桌面应用访问麦克风。

</details>

## 功能预览

以下预览由 Inkcap 界面和渲染器生成，图表、剪贴板内容、互传记录和 AI 回复均为示例。

### 截下来，直接用

按 `⌥⌘A` 或 `Ctrl+Shift+A` 拖出选区。只要图片，按 `Enter` 复制。想加说明，按 `E` 或空格打开编辑器。要把数据留在手边，点「贴图」，切换到文档时也能对照着看。

![框选访问数据后，工具栏提供贴图、OCR、保存、复制和编辑操作](docs/assets/select.png)

**精确框选**　拖动时按住 `Shift` 画正方形，按住空格移动整个选区，松开后继续框选。按 `C` 可取色，支持 HEX 和 RGB。

**快速标注**　用箭头指出位置，用编号串起操作步骤，用模糊或马赛克遮住敏感内容。按住 `Option` 或 `Alt` 拖动即可复制标注，复制编号时会自动递增。

**置顶对照**　复制图片或文字后按 `F3`。图片贴图用滚轮缩放，双击恢复原始大小。两种贴图都可以按住 `Option` 或 `Alt` 滚动调节透明度。

**文字贴图**　拖动顶栏移动，拖动边缘调整大小。滚轮浏览长文，按住 `Shift` 滚动调整字号。双击编辑，点「完成」只更新当前贴图，按 `Esc` 取消本次修改。在「···」菜单中可以恢复创建时的原文，也可以将可见区域保存为 PNG，或将全文导出为 TXT。文件写入设置中的截图保存目录。

<details>
<summary>编辑器微调与截图后的默认动作</summary>

- 在选择模式下双击已有文字即可修改。方向键每次移动 1 像素，按住 `Shift` 时每次移动 10 像素。拖动过程中按 `Esc` 取消这次移动。
- 按 `⌘S` 或 `Ctrl+S` 保存。截图后默认显示悬浮缩略卡，也可以在「设置 → 常规」选择截图后直接进入编辑器、自动复制或自动保存。

</details>

### 从图片里取文字，也能接着问

**离线 OCR** 适合复制无法选中的文字。框住截图里的地址、订单号或报错信息，Inkcap 会调用 macOS Vision 或 Windows OCR 在本机识别。

**外接 AI** 适合需要理解上下文的任务。比如把上面的趋势图交给模型，先让它提取数字、整理成周报，再追问「哪些数据还需要核实？」。内置操作还包括翻译、提取表格与代码、公式转 LaTeX 和解释报错。

**AI 文本处理**　从托盘菜单打开面板，粘贴文字，或点击 OCR 成功提示中的「AI 处理」。从文字贴图点「问 AI」时，优先带入选区，未选择时带入全文。Full 还支持从剪贴板历史和局域网收到的文字打开面板。

面板打开时只预览文字。确认服务和模型，删去敏感内容后点击预设发送。回复会逐步显示，支持停止、复制和追问。修改正文后需再次点击预设，后续追问和重试使用最近确认的正文。

![Inkcap 本地 AI 面板示例，提取访问次数和独立访客数，整理为周报](docs/assets/assistant.png)

<details>
<summary>接入本地模型或云端服务</summary>

打开「设置 → 外接 AI」，选择服务类型，填写接口地址、模型名称和服务要求的密钥。处理截图时请选择支持图片输入的模型。

- **本地**　启动兼容 OpenAI 接口的本地服务并加载模型。使用 Ollama 时，地址可填 `http://127.0.0.1:11434/v1`。
- **云端**　支持兼容 OpenAI 或 Anthropic 的接口。发起请求时，所选图片或文字及提示词会发送到配置的服务。

</details>

### 录下操作，剪出关键几秒

演示设置步骤时，只框住需要展示的窗口。按 `⌥⌘R` 或 `Ctrl+Shift+R` 进入录屏，选择区域或全屏，按 `Enter` 开始。系统声音和麦克风默认关闭，可分别开启。

![录屏框选示例，选中设置窗口，开启系统声音和麦克风，使用 MP4 格式](docs/assets/recorder.png)

中途可以暂停，再按录屏快捷键结束。打开快剪窗口，拖动起止点去掉等待时间。**带旁白的教程选 MP4，适合循环播放的短操作选 GIF。**

### 把复制过的内容找回来

Full 版按 `⇧⌘V` 或 `Ctrl+Shift+V` 打开剪贴板。即使刚刚又复制了链接，也能找回之前那张图，直接粘贴、识别文字或交给 AI。

![剪贴板面板预览已钉选的访问趋势图，左侧按类型筛选历史，右侧可粘贴、复制、OCR 或问 AI](docs/assets/clipboard.png)

- **历史搜索**　输入 `访问 增长` 同时匹配两个词。按 `⌘1` 至 `⌘9`（Windows 用 `Ctrl`）粘贴前九条结果中的对应一条，按 `Esc` 清空搜索。常用内容可以钉选。
- **图片文字搜索**　选中图片，点击「OCR」或按 `⌘O` / `Ctrl+O`。首次识别可选择「仅本次识别」或「开启图片搜索并识别」。开启后，按图片里的文字搜索会显示「OCR 命中」，按回车粘贴原图。自动复制的识别结果不会重复收录为文字条目。
- **常用片段**　将 `{date} {time} 收到反馈：{clipboard}，处理人：{cursor}` 存为模板。展开时自动填入日期、时间和剪贴板内容，光标停在「处理人」后面。
- **快链**　将常用网站的搜索地址保存为 `https://example.com/search?q={clipboard}`。打开时自动填入经过 URL 编码的剪贴板文本。需要直接插入原文时可用 `{raw}`。

### 局域网互传

Full 版可在可信局域网内免登录收发原图、文字和文件，支持电脑间直传与手机浏览器扫码共享。

![局域网互传面板：左侧展示扫码二维码、局域网地址与 PIN，右侧可选择附近 Inkcap 设备直传或会话共享并查看收发记录](docs/assets/share.png)

- **电脑直传**　两台电脑均打开互传面板即可发现附近设备，选中设备或直接将文件/文件夹拖到设备上发送；接收端弹出系统窗口逐个确认（30 秒超时自动拒绝），直传记录仅保留在接收端。
- **找不到设备时**　点击发送目标旁的「刷新」，或选「手动添加」输入对方互传面板上的地址，如 `192.168.1.9:7890`。省略端口时默认使用 7890。连接成功后，选中目标再发送。
- **扫码与 PIN 共享**　手机扫码或另一台电脑用浏览器输入地址与 4 位 PIN 加入会话；支持拍照、相册、文件、文件夹上传（单文件默认上限 2 GiB）、断网重试与多选打包下载。
- **直接衔接后续处理**　右键收到的图片可编辑、转 PNG、贴图、OCR 或问 AI；iPhone 也可配合 [分享菜单快捷指令](docs/shortcuts/README.md) 快速发送。

<details>
<summary>发现范围、连接与安全说明</summary>

- **允许发现**：默认仅在互传面板打开时搜索与广播；可在「设置 → 局域网互传 → 允许发现」设为关闭，或选择 10 / 30 / 60 分钟及「整个会话期间」用于后台接收。
- **附近设备**　新版支持 mDNS、UDP 子网广播和 HTTP 双向发现。最多缓存 10 个最近验证成功的地址，有效期 30 天，重新连接时会再次验证。
- **网络与文件**：多网卡时请选择同一子网的 IP，首次使用请允许本地网络访问（Windows 选择专用网络）。拖入桌面面板的文件夹会自动打包为 ZIP，浏览器上传文件夹会按相对路径逐个保存。
- **权限与生命周期**：点击设备数可单独撤销授权，刷新口令可断开全部设备；隐藏窗口可保留会话，默认空闲 10 分钟自动结束。HTTP 为明文传输，请仅在可信局域网中使用并妥善保管二维码和 PIN。

</details>

## 默认快捷键

| 操作 | macOS | Windows |
| --- | --- | --- |
| 框选截图 | `⌥⌘A` | `Ctrl+Shift+A` |
| 全屏截图 | `⇧⌘1` | `Ctrl+Shift+1` |
| 将剪贴板图片或文字置顶 | `F3` | `F3` |
| 编辑剪贴板图片 | `⌃⌥⌘E` | `Ctrl+Alt+E` |
| 识别屏幕文字 | `⌃⌥⌘O` | `Ctrl+Alt+O` |
| AI 文本处理 | `⌃⌥⌘T` | `Ctrl+Alt+T` |
| 开始或停止录屏 | `⌥⌘R` | `Ctrl+Shift+R` |
| 打开剪贴板历史（Full） | `⇧⌘V` | `Ctrl+Shift+V` |
| 局域网互传（Full） | `⇧⌘L` | `Ctrl+Shift+L` |

在「设置 → 快捷键」中可以改键，也可以为重复上次选区、截取当前窗口和延迟截图分配快捷键。AI 文本处理也可在「设置 → 外接 AI」中改键。升级时保留已有绑定和空值，未绑定时点击「默认」即可单独启用该快捷键。Mac 键盘上的 `⌘`、`⌥`、`⌃` 和 `⇧` 分别代表 Command、Option、Control 和 Shift。

## 数据与隐私

截图历史和剪贴板历史各自保存。前者随应用退出而清空，后者会在本地保留，方便下次使用。打开包含剪贴板内容的快链时，目标网站会收到网址中的文本。

| 数据 | 保存和使用方式 |
| --- | --- |
| 截图文件 | 默认保存到 `~/Pictures/Inkcap`。文件名模板默认为 `SCR-%Y%m%d-%H%M%S`，可在光标处插入宽度 `%w`、高度 `%h` 和序号 `%seq`。 |
| 截图历史 | 保存在内存中，退出应用后清空。默认保留 10 条，最多可设 20 条。较早的大图在后台压缩，超过 128 MiB 预算时优先淘汰旧图，保留最新一张。 |
| 剪贴板历史（Full） | 本机以明文 JSON 和图片文件保存。未钉选记录默认保留 200 条，其中图片最多 30 张，单张上限 10 MB。可从菜单暂停监听，清空历史时可保留钉选项。 |
| 图片 OCR 搜索（Full） | 默认关闭。开启后仅在手动识别时将文字以明文写入本机历史索引和备份，随原图删除或淘汰。关闭时默认勾选清理，取消勾选可保留数据供重新开启后搜索。在「设置 → 剪贴板」可单独清除识别文字并保留图片。 |
| 局域网互传（Full） | 收到的文件和原图默认保存在 `~/Downloads/Inkcap-Share`，会话结束后保留。默认自动复制文字，图片自动复制默认关闭，可在互传设置中分别调整。 |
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
# 检查 Base 依赖并测试 Base、仅剪贴板、仅互传、Full（Windows 使用 Git Bash）
bash scripts/test-features.sh

# Base
cargo build --locked --release -p inkcap-app -p inkcap-rec

# 仅剪贴板
cargo build --locked --release -p inkcap-app -p inkcap-rec --features inkcap-app/clipboard

# 仅局域网互传
cargo build --locked --release -p inkcap-app -p inkcap-rec --features inkcap-app/lan-share,inkcap-rec/lan-share

# Full
cargo build --locked --release -p inkcap-app -p inkcap-rec --features inkcap-app/full,inkcap-rec/full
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
| [inkcap-share](crates/inkcap-share) · [互传设计](docs/LAN_SHARE_DESIGN.md) | 可信局域网会话、扫码与 PIN 认证、流式收发和浏览器页面 |
| [inkcap-clipboard](crates/inkcap-clipboard) · [inkcap-ai](crates/inkcap-ai) | 剪贴板历史、片段、快链和 AI 流式请求 |

[架构图](docs/assets/architecture.svg) · [产品设计](docs/PRD.md) · [工作区依赖](Cargo.toml) · [持续集成](.github/workflows/ci.yml)

## 反馈与贡献

欢迎通过 [Issues](https://github.com/huhua1990/Inkcap/issues) 提交建议或报告问题。请附上操作系统、Inkcap 版本、Base 或 Full、复现步骤和实际结果。提交 [Pull Request](https://github.com/huhua1990/Inkcap/pulls) 前，请运行对应版本的测试。

## 支持项目

如果 Inkcap 帮你在日常截图、标注、录屏或传文件上省下了时间，欢迎点个免费的 [**Star ⭐**](https://github.com/huhua1990/Inkcap) —— 这是项目持续维护和被更多人看到的最大动力。

独立维护一款跨 macOS 与 Windows 的原生开源工具并不容易。如果你愿意请作者喝杯咖啡（完全自愿），欢迎通过微信赞赏支持后续迭代：

<div align="center">
  <img src="docs/assets/sponsor-wechat.jpg" width="220" alt="微信赞赏码">
</div>

## 许可

Inkcap 采用 **GPL-3.0-only + 商业双协议**：

- **开源许可**：默认采用 [GNU General Public License v3.0（GPL-3.0-only）](LICENSE)。个人与企业均可在日常工作中免费使用；修改并分发衍生版本时须遵守 GPL-3.0 条款并开放对应源码。
- **商业授权**：如需闭源分发、集成到专有/商业产品或定制企业授权，请联系版权方获取[商业许可](LICENSE-COMMERCIAL.md)（[GitHub Issues](https://github.com/huhua1990/Inkcap/issues)）。
- **商标保留**：`Inkcap` 名称与图标归版权方保留，未经书面许可不得用于第三方重新打包上架。
