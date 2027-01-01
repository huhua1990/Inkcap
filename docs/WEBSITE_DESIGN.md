# Inkcap 推广网站设计与部署方案

> 文档状态：方案已确认，待实施  
> 基准版本：`v1.8.0`（当前最新正式版，见 [README.md](../README.md) 与 git tag `v1.8.0`；`Cargo.toml` 当前开发版本为 `1.9.0`）  
> 目标仓库：`https://github.com/huhua1990/Inkcap`

本文档沉淀 Inkcap 产品介绍与推广官网的免费托管选型结论、信息架构、视觉与双语方案、智能下载版本同步机制、工程目录规范以及后续多平台平滑迁移指南。

---

## 1. 目标与约束条件

| 维度 | 决策结论 |
| --- | --- |
| **网站定位** | 精品单页推广落地页（Landing Page），聚焦产品价值种草、实机功能展示与下载转化 |
| **目标用户** | 中国大陆用户为主，兼顾海外用户（优先保证大陆免代理直连体验） |
| **成本与域名** | 完全 0 成本起步，暂不购买自定义域名；预留后续绑定自定义域名平滑升级能力 |
| **运行形态** | 100% 纯静态官网，零后端运维、不休眠、免绑定信用卡 |
| **语言策略** | 中英双语（默认简体中文，右上角一键切换 English） |
| **视觉策略** | 明暗双主题自适应（跟随系统 + 手动切换），延续 Inkcap 钴蓝→青蓝主色与桌面软件质感 |
| **工程选型** | 仓库内 `website/` 目录，零依赖纯 HTML + CSS + 原生 JS（不引入 `node_modules`） |
| **版本同步** | 静态内置最新正式版（`v1.8.0`）兜底，前端静默请求 GitHub Latest Release API 自动追新 |

---

## 2. 免费托管与服务器选型分析

在「**国内为主兼顾海外 + 不购买自定义域名 + 纯静态零成本**」三重约束下，2026 年主流免费静态托管平台横向对比如下：

| 托管平台 | 免费默认域名 | 国内直连实况 | 海外速度 | 备案 / 合规限制 | 关键坑点与结论 |
| --- | --- | --- | --- | --- | --- |
| **GitHub Pages** | `https://huhua1990.github.io/Inkcap/` | 多数地区可直连，偶发慢或波动 | 极快 | 无需备案 | **一期首选**：永久免费、无需新账号、与当前仓库及 GitHub Actions 原生一体 |
| **Cloudflare Pages** | `*.pages.dev` | 默认域名普遍被 DNS 污染/阻断 | 极快 | **绑定自定义域名无需备案** | **二期首选**：一旦绑上自定义域名，国内外均可稳定直连且全球无限流量免费 |
| **腾讯云 EdgeOne Pages** | 平台默认预览域名 | 极快（国内/边缘节点） | 快 | 大陆加速区需 ICP 备案；全球（不含大陆）免备案 | **无自定义域名时默认链接在国内仅 3 小时有效（超时返回 401）**，长期公开必须绑域名 |
| **阿里云 ESA Pages** | 平台默认预览域名 | 极快（国内/边缘节点） | 快 | 大陆加速区需 ICP 备案；全球（不含大陆）免备案 | 与 EdgeOne 类似，无已备案自定义域名无法享受稳定国内节点直连 |
| **Vercel / Netlify** | `*.vercel.app` / `*.netlify.app` | 默认域名直连困难或超时 | 极快 | 绑定自定义域名无需备案 | 默认域名在国内访问体验差，不适合作为无域名一期方案 |
| **Gitee Pages** | — | 不可用 | — | — | 免费版公开仓库静态托管已下线 |
| **Zeabur** | — | 不可用 | — | — | 平台已停止运营 |
| **Render** | `*.onrender.com` | 国内被阻断 | 良好 | — | 默认域名无法在国内直连 |

### 2.1 核心结论

在「**完全不买自定义域名**」的前提下，目前不存在同时满足「100% 国内秒开 + 永久有效 + 免费」的平台默认域名。因此最务实的方案是采用**纯静态可移植架构**，按阶段平滑演进：

1. **阶段一（零成本先行上线）**：部署到 **GitHub Pages**（`https://huhua1990.github.io/Inkcap/`），通过 `.github/workflows/pages.yml` 自动构建发布。零新账号、零费用、随时可对外推广。
2. **阶段二（免备案国内提速）**：后续购买一个低价自定义域名后，零代码改动迁移或同步接入 **Cloudflare Pages**，免备案实现全球无限流量与更稳定的国内外直连。
3. **阶段三（极致国内秒开，可选）**：若自定义域名完成工信部 ICP 备案，可接入 **腾讯云 EdgeOne Pages** 或 **阿里云 ESA Pages** 的中国大陆加速区，获得国内毫秒级访问体验。

### 2.2 多平台可移植性原则

为保证从 GitHub Pages 子路径（`/Inkcap/`）迁移到 Cloudflare Pages / EdgeOne Pages 根路径（`/`）时不改动一行代码，`website/` 必须遵循以下规范：

- 所有静态资源引用（CSS、JS、图片、favicon）一律使用 **100% 相对路径**（如 `./styles.css`、`./assets/inkcap.png`），严禁硬编码 `/assets/...` 等绝对根路径。
- 不依赖服务端路由重定向（SPA History fallback），采用纯单页锚点导航（`#features`、`#download` 等）。
- 不依赖构建工具链强绑定，直接将 `website/` 作为最终静态产物目录发布。
- `website/assets/` 自包含所有网站所需图片，不向上引用 `../docs/assets/`。

---

## 3. 页面信息架构（单页 Landing Page）

页面所有事实、快捷键、存储路径与协议条款严格对齐仓库 [README.md](../README.md) 与 [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md)。

### 区块顺序与内容设计

#### 1. 顶部固定导航栏（Sticky Header）
- 左侧：应用图标（`inkcap.png`）+ `Inkcap` 品牌标识。
- 中间锚点导航：`功能预览`、`版本对比`、`下载`、`快捷键`、`隐私`、`支持项目`（移动端收敛为折叠菜单或精简按钮）。
- 右侧工具区：
  - 中/英语言切换（`中 / EN`）；
  - 明/暗主题切换按钮；
  - GitHub 仓库图标链接；
  - 主操作按钮：`下载`（锚点跳转 `#download`）。

#### 2. Hero 首屏
- 主标题：清晰传达核心定位——「macOS 与 Windows 上的轻量截图、标注和录屏工具」。
- 副标题：强调 Rust 编写、原生离线（截图 / 标注 / 贴图 / OCR / 录屏）、按需外接 AI，以及 Full 版剪贴板与局域网互传。
- CTA 按钮组：
  - 主按钮：**系统自动识别下载按钮**（如 macOS 下推荐 `Inkcap v1.8.0 · macOS ARM64` 并提示通用版可选；Windows 下推荐安装版并提示便携 ZIP 可选；未知平台指向 `#download`）；
  - 次按钮：`查看全部版本`（跳转 `#download`）与 `GitHub`。
- 信任徽章行：`v1.8.0`（支持异步追新）、`macOS & Windows`、`核心功能离线可用`、`GPL-3.0 + 商业双协议`。
- 主视觉：深色标注编辑器实机截图 `annotate.png`（带柔和钴蓝/青蓝光晕与精致阴影框）。

#### 3. 高频场景速览（5 大场景卡片）
对应 README 日常场景表：
1. **对照资料写文档**：按 `F3` 将图片或文字置顶；图片可缩放，长文可滚动、调字号、双击编辑。
2. **复制图片里的文字**：系统 OCR 本机识别；需要翻译、提取表格或解释报错时，再交给自己的 AI 模型。
3. **演示一段操作**：框选录制范围，分别控制系统声音与麦克风，快剪去首尾，导出 MP4 或 GIF。
4. **找回刚复制的内容（Full）**：搜索图片、文字、链接，支持**图片 OCR 文字搜索**、片段模板与快链。
5. **把手机照片放进文档（Full）**：电脑局域网直传或手机扫码发送原图与文件，在电脑上直接标注、OCR 或复制。

#### 4. 核心功能交互展示（Tab 切换 + Lightbox 大图预览）
点击任意截图可弹出无依赖原生 Lightbox 查看高清大图（支持 `Esc` / 点击遮罩关闭）：

| Tab | 标题 | 核心亮点 | 配图 |
| --- | --- | --- | --- |
| 1 | 截下来，直接用 | 精确框选（`Shift` 正方形 / 空格移框 / `C` 取色 HEX/RGB）、快速标注（箭头 / 编号自动递增 / 马赛克 / 模糊 / 方向键微调）、图片与**文字贴图**（滚轮看长文、`Shift` 滚轮调字号、双击编辑、恢复原文、保存 PNG / 导出 TXT） | `select.png`、`annotate.png` |
| 2 | 离线 OCR 与 AI | 本机 macOS Vision / Windows OCR；外接兼容 OpenAI（含 Ollama 本地 `http://127.0.0.1:11434/v1`）与 Anthropic 接口；**AI 文本处理**（先预览去敏再选预设：润色精简、中英互译、总结要点、结构化整理、解释代码或报错） | `assistant.png` |
| 3 | 录屏与快剪 | `⌥⌘R` / `Ctrl+Shift+R` 框选或全屏录制，独立开关系统声音与麦克风，中途可暂停，快剪裁剪首尾，导出 MP4 或 GIF | `recorder.png` |
| 4 | 剪贴板与快链（Full） | `⇧⌘V` / `Ctrl+Shift+V` 多词历史搜索与钉选、**图片文字搜索**（手动 OCR 后按图内文字搜回原图）、常用片段模板（`{date}` / `{time}` / `{clipboard}` / `{cursor}`）与快链（`{clipboard}` / `{raw}`） | `clipboard.png` |
| 5 | 局域网互传（Full） | **电脑直传**（mDNS / UDP / HTTP 自动发现 + 手动添加地址如 `192.168.1.9:7890` + 拖放直传 + 30 秒超时确认）；**扫码与 PIN 共享**（浏览器上传/文件夹/多选打包下载）；右键衔接编辑、OCR、AI；iPhone 快捷指令支持 | `share.png` |

#### 5. Base vs Full 版本对比表
清晰界定基础版与全量版边界：

| 能力 | Base 基础版 | Full 全量版 |
| --- | :---: | :---: |
| 框选 / 全屏截图、精确取色 | ✓ | ✓ |
| 标注编辑器（箭头、编号、马赛克、模糊、文字） | ✓ | ✓ |
| 图片贴图与文字贴图（编辑 / PNG / TXT） | ✓ | ✓ |
| 离线 OCR（Vision / Windows OCR） | ✓ | ✓ |
| 外接 AI 与 AI 文本处理（本地 / 云端） | ✓ | ✓ |
| 区域 / 全屏录屏与快剪（MP4 / GIF） | ✓ | ✓ |
| 剪贴板历史、多词搜索与钉选 | — | ✓ |
| 图片 OCR 文字搜索（默认关闭，按需开启） | — | ✓ |
| 常用片段（Snippets）与快链（Quicklinks） | — | ✓ |
| 局域网电脑直传与手机扫码 / PIN 互传 | — | ✓ |

#### 6. 智能下载中心（`#download`）
- 版本摘要栏：展示当前最新版本号（兜底 `v1.8.0`）、发布说明链接、[`SHA256SUMS.txt`](https://github.com/huhua1990/Inkcap/releases/download/v1.8.0/SHA256SUMS.txt) 校验清单与全部历史版本入口。
- **`v1.8.0` 核心更新亮点**：
  - **文字贴图**：双击编辑，选中复制或问 AI，可见区域存 PNG / 全文导出 TXT；
  - **AI 文本处理**：先检查文字与模型再按预设发送（润色、翻译、总结、结构化、解释代码/报错）；
  - **图片文字搜索（Full）**：开启后手动 OCR 图片，下次用图内关键词直接找回原图；
  - 同时包含 `v1.7` 截图性能、历史内存、录屏与快剪改进（可链向 `docs/V1.7_QA.md` 与 `docs/V1.8_QA.md`）。
- **8 个标准下载产物矩阵**（兜底基准 `v1.8.0`）：

| 平台与架构 | Base 基础版 | Full 全量版 |
| --- | --- | --- |
| macOS · Apple 芯片（推荐） | `Inkcap-1.8.0-arm64.dmg` | `Inkcap-1.8.0-full-arm64.dmg` |
| macOS · Intel 与通用版 | `Inkcap-1.8.0-universal.dmg` | `Inkcap-1.8.0-full-universal.dmg` |
| Windows 10/11 x64 · 安装版 | `Inkcap-1.8.0-windows-x64-setup.exe` | `Inkcap-1.8.0-full-windows-x64-setup.exe` |
| Windows 10/11 x64 · 便携版 | `Inkcap-1.8.0-windows-x64.zip` | `Inkcap-1.8.0-full-windows-x64.zip` |

- **安装与权限折叠指引**：
  - macOS：拖入「应用程序」；「屏幕录制 / 屏幕与系统音频录制」权限；旁白需麦克风权限；Full 回车直贴/全局关键词需「辅助功能」权限。
  - Windows：安装或完整解压 ZIP（保持 `inkcap.exe` 与 `inkcap-rec.exe` 同目录）；WebView2 运行时说明；麦克风隐私设置。

#### 7. 默认快捷键速查（`#shortcuts`）

| 操作 | macOS | Windows |
| --- | --- | --- |
| 框选截图 | `⌥⌘A` | `Ctrl+Shift+A` |
| 全屏截图 | `⇧⌘1` | `Ctrl+Shift+1` |
| 将剪贴板图片或文字置顶 | `F3` | `F3` |
| 识别屏幕文字 | `⌃⌥⌘O` | `Ctrl+Alt+O` |
| 开始或停止录屏 | `⌥⌘R` | `Ctrl+Shift+R` |
| 打开剪贴板历史（Full） | `⇧⌘V` | `Ctrl+Shift+V` |
| 局域网互传（Full） | `⇧⌘L` | `Ctrl+Shift+L` |

补充说明：可在「设置 → 快捷键」中改键，并可为重复上次选区、截取当前窗口、延迟截图及 **AI 文本处理**（默认未绑定）分配快捷键。

#### 8. 数据与隐私承诺（`#privacy`）
- **截图文件**：默认保存至 `~/Pictures/Inkcap`（模板 `SCR-%Y%m%d-%H%M%S`）。
- **截图历史**：仅保存在内存中，退出即清空（默认 10 条、上限 20 条，128 MiB 预算自动压缩/淘汰旧图）。
- **剪贴板历史（Full）**：本机明文 JSON 与图片保存，可随时暂停监听；未钉选默认保留 200 条（图片最多 30 张、单张上限 10 MB）。
- **图片 OCR 搜索（Full）**：默认关闭；仅手动识别时写入本机索引，随原图删除/淘汰，支持在设置中单独清除文字保留图片。
- **局域网互传（Full）**：默认保存至 `~/Downloads/Inkcap-Share`；HTTP 明文仅建议可信局域网使用。
- **AI 请求与密钥**：仅主动发起时将所选内容发送至用户自配服务；API 密钥保存在 macOS 钥匙串或 Windows 凭据管理器。
- 折叠展示跨平台配置与剪贴板数据目录路径（macOS `~/Library/Application Support/Inkcap/`；Windows `%APPDATA%\Inkcap\` 与 `%LOCALAPPDATA%\Inkcap\clipboard\`）。

#### 9. 常见问题 FAQ
采用原生 `<details>` / `<summary>` 折叠面板，覆盖：
- 快捷键没有反应怎么办？（检查菜单触发、冲突提示、Mac `Fn+F3`）
- 为什么找不到剪贴板面板？（确认文件名带 `-full-` 及监听是否暂停）
- 为什么录屏没有声音？（检查系统声音/麦克风开关、系统权限、保留音频选 MP4）

#### 10. 支持项目 + 开源与商业双协议 & 页脚
- **支持项目轻量区块（`#support`）**：
  - 免费支持：醒目的 GitHub Star 引导按钮（`https://github.com/huhua1990/Inkcap`）；
  - 自愿赞赏：复用微信赞赏码 `sponsor-wechat.jpg`（中文视图直接展示；英文视图默认折叠或仅突出 GitHub Star 引导）。
- **许可与商业授权**：
  - 默认开源协议：`GPL-3.0-only`（个人与企业日常免费使用；修改分发须遵守 GPL-3.0 并开放对应源码）；
  - 商业授权：闭源分发、专有产品集成、OEM/重新上架或定制合规需求须获取商业许可，咨询入口统一指向 [GitHub Issues](https://github.com/huhua1990/Inkcap/issues) 与 [LICENSE-COMMERCIAL.md](https://github.com/huhua1990/Inkcap/blob/main/LICENSE-COMMERCIAL.md)；
  - 商标保留：`Inkcap` 名称、图标与吉祥物归版权方保留。
- **页脚**：版本信息、文档/Releases/Issues/PR 链接、版权声明 `Copyright © 2026 huhua`。

---

## 4. 视觉设计系统与国内访问性能优化

### 4.1 色彩与主题
延续 [inkcap.png](./assets/inkcap.png) 图标与 [annotate.png](./assets/annotate.png) 工具界面质感：

- **品牌主色**：钴蓝 `#3465ED` → 青蓝 `#0A84A8` 渐变（主 CTA、高亮指示、Hero 柔光背景）。
- **浅色主题（Light）**：清爽浅灰白画布（`#F8FAFC`）、纯白卡片（`#FFFFFF`）、柔和 1px 描边（`#E2E8F0`）、深石板正文（`#0F172A`）。
- **深色主题（Dark）**：深炭黑画布（`#0B0F17`）、抬升卡片面（`#131A26`）、细微高光描边（`rgba(255,255,255,0.08)`）、高可读冷白文字（`#F1F5F9`）。
- **主题切换实现**：
  - CSS Custom Properties 定义全部色彩与阴影变量；
  - 初始跟随 `prefers-color-scheme`；
  - 手动切换写入 `localStorage`（key: `inkcap-theme`）；
  - 在 `<head>` 放入极短同步内联脚本，在首帧渲染前应用 `data-theme`，杜绝刷新白屏闪烁。

### 4.2 国内加载性能硬性规范
- **严禁引入** Google Fonts 或任何境外公共 CDN JS/CSS（如 unpkg、jsdelivr、cdnjs 等），避免国内访问卡死或白屏。
- 字体使用本地系统高质量无衬线与等宽字体栈：
  - 正文：`-apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI", Roboto, sans-serif`
  - 代码/快捷键：`ui-monospace, SFMono-Regular, "JetBrains Mono", Menlo, Consolas, monospace`
- 首屏主视觉 `annotate.png` 正常加载，其余功能截图与赞赏码启用 `loading="lazy"` 与 `decoding="async"`，并显式标明宽高比防止布局抖动（CLS）。
- 后续实施时评估 PNG 体积（当前 `docs/assets/` 中单张截图约 180 KB–325 KB，已较轻；若进一步提速可考虑转 WebP 并在 `<picture>` 中提供 PNG 回退，或保持 PNG 保证零兼容成本）。

---

## 5. 中英双语（i18n）设计

- **默认语言**：简体中文（`zh-CN`）。
- **切换机制**：右上角 `中 / EN` 切换按钮，支持三种来源优先级：
  1. URL 查询参数 `?lang=en` / `?lang=zh`（便于分享英文版链接到 GitHub / Product Hunt）；
  2. `localStorage` 记忆值（key: `inkcap-lang`）；
  3. 默认简体中文 `zh-CN`。
- **架构实现**：集中式字典文件 `website/i18n.js`，通过 `data-i18n`（文本）、`data-i18n-html`（少量含内联标签文案）、`data-i18n-attr`（`alt` / `title` / `aria-label`）统一替换，并同步更新：
  - `<html lang="zh-CN">` ↔ `<html lang="en">`
  - `<title>`
  - `<meta name="description">`
  - 支持项目区块对赞赏码的展示策略（中文默认展开，英文可折叠并突出 Star）。

---

## 6. 智能系统识别与 GitHub Releases 版本同步机制

### 6.1 静态兜底配置（保证零降级）
在 `website/app.js` 顶部集中维护一份兜底配置（与 `.github/workflows/release.yml` 产物命名完全一致）：

```js
const REPO = 'huhua1990/Inkcap';
const FALLBACK_RELEASE = {
  tag: 'v1.8.0',
  version: '1.8.0',
  publishedAt: '', // 可选展示
  htmlUrl: `https://github.com/${REPO}/releases/tag/v1.8.0`,
};

function buildAssetUrls(tag) {
  const ver = tag.replace(/^v/, '');
  const base = `https://github.com/${REPO}/releases/download/${tag}`;
  return {
    macArmBase: `${base}/Inkcap-${ver}-arm64.dmg`,
    macArmFull: `${base}/Inkcap-${ver}-full-arm64.dmg`,
    macUniBase: `${base}/Inkcap-${ver}-universal.dmg`,
    macUniFull: `${base}/Inkcap-${ver}-full-universal.dmg`,
    winExeBase: `${base}/Inkcap-${ver}-windows-x64-setup.exe`,
    winExeFull: `${base}/Inkcap-${ver}-full-windows-x64-setup.exe`,
    winZipBase: `${base}/Inkcap-${ver}-windows-x64.zip`,
    winZipFull: `${base}/Inkcap-${ver}-full-windows-x64.zip`,
    checksums: `${base}/SHA256SUMS.txt`,
  };
}
```

### 6.2 异步静默追新流程
1. 页面首屏立即用 `FALLBACK_RELEASE`（`v1.8.0`）完成渲染，零等待、零空白。
2. 检查 `sessionStorage` 缓存（例如 TTL 30 分钟），命中则直接复用，避免用户频繁刷新触发 GitHub API 匿名限流（60 次/小时/IP）。
3. 未命中时使用 `AbortController` 发起带短超时（如 4 秒）的 `fetch('https://api.github.com/repos/huhua1990/Inkcap/releases/latest')`：
   - 成功且返回合法 `tag_name`：更新版本号徽章、版本说明链接与全部 8 个下载按钮 `href`（优先匹配 API 返回的 `assets[].browser_download_url`，缺失时回退到 `buildAssetUrls(tag)`）。
   - 网络失败、超时或触发限流：静默忽略，无缝保持静态兜底链接。

### 6.3 客户端系统识别规则
- 检测 `navigator.userAgentData?.platform` 与 `navigator.userAgent`：
  - **macOS**：主按钮推荐 `macArmFull`（或 `macArmBase` 并在副提示说明「Apple 芯片推荐；Intel 请在下方选通用版，含 Base / Full」）。由于浏览器 UA 在 Apple Silicon 上通常无法 100% 区分芯片架构，不隐藏通用版入口。
  - **Windows**：主按钮推荐 `winExeFull`（并在副提示说明「Windows 10/11 x64 安装版；便携 ZIP 与 Base 版见下方」）。
  - **其他平台（Linux / 移动端）**：主按钮文案改为「查看 macOS 与 Windows 下载」，平滑滚动至 `#download`。

---

## 7. 工程目录结构、CI/CD 与多平台迁移操作指南

### 7.1 推荐目录结构
保持主仓库 Rust 工作区纯净，不添加 `package.json` 或 `node_modules`：

```text
Inkcap/
├── .github/
│   └── workflows/
│       └── pages.yml          # 新增：自动发布 website/ 到 GitHub Pages
├── docs/
│   └── WEBSITE_DESIGN.md      # 本文档
└── website/                   # 纯静态、零依赖、独立自包含官网目录
    ├── index.html             # 语义化单页结构 + 首屏防闪烁主题脚本 + SEO meta
    ├── styles.css             # 响应式布局、明暗双主题 CSS 变量、动效与 Lightbox
    ├── i18n.js                # 中英双语集中字典与切换逻辑
    ├── app.js                 # 系统识别、GitHub Release 追新、Tab、Lightbox、交互
    └── assets/                # 从 docs/assets/ 同步（保证 website/ 独立部署）
        ├── inkcap.png
        ├── annotate.png
        ├── select.png
        ├── assistant.png
        ├── recorder.png
        ├── clipboard.png
        ├── share.png
        └── sponsor-wechat.jpg
```

### 7.2 `.github/workflows/pages.yml` 规划
使用 GitHub 官方 Pages Actions，在 `main` 分支修改 `website/**`、修改本工作流或手动 `workflow_dispatch` 时触发自动部署：

```yaml
name: Deploy Website to GitHub Pages

on:
  push:
    branches: ['main']
    paths:
      - 'website/**'
      - '.github/workflows/pages.yml'
  workflow_dispatch:

permissions:
  contents: read
  pages: write
  id-token: write

concurrency:
  group: pages
  cancel-in-progress: true

jobs:
  deploy:
    environment:
      name: github-pages
      url: ${{ steps.deployment.outputs.page_url }}
    runs-on: ubuntu-latest
    steps:
      - name: Checkout repository
        uses: actions/checkout@v4

      - name: Setup Pages
        uses: actions/configure-pages@v5

      - name: Upload website artifact
        uses: actions/upload-pages-artifact@v3
        with:
          path: website

      - name: Deploy to GitHub Pages
        id: deployment
        uses: actions/deploy-pages@v4
```

### 7.3 首次启用与后续迁移参数

| 阶段 / 平台 | 操作步骤与配置参数 |
| --- | --- |
| **GitHub Pages（一期）** | 打开仓库 `Settings → Pages → Build and deployment`，将 `Source` 选为 `GitHub Actions`；推送代码到 `main` 后自动上线至 `https://huhua1990.github.io/Inkcap/` |
| **Cloudflare Pages（二期，免备案）** | 新建项目连接 `huhua1990/Inkcap`；`Framework preset`: `None`；`Build command`: 留空；`Build output directory`: `website`；绑定自定义域名即可国内外直连 |
| **腾讯云 EdgeOne Pages / 阿里云 ESA Pages（三期，可选）** | 连接仓库或上传 `website/`；无构建命令、输出目录 `website`；域名完成 ICP 备案后选择中国大陆或全球加速区 |

> 提示：若后续希望同时保留 `huhua1990.github.io/Inkcap/` 与自定义域名，只需在 GitHub Pages 与 Cloudflare Pages 各自接入同一仓库的 `website/` 目录即可，零代码分叉。

---

## 8. 下一阶段实施清单（Implementation Checklist）

后续正式开始编码时，按以下顺序推进与验收：

- [ ] 创建 `website/` 目录与 `website/assets/`，从 `docs/assets/` 同步 8 张必要图片（`inkcap.png`、`annotate.png`、`select.png`、`assistant.png`、`recorder.png`、`clipboard.png`、`share.png`、`sponsor-wechat.jpg`）。
- [ ] 编写 `website/index.html`、`website/styles.css`、`website/i18n.js`、`website/app.js`，严格使用相对路径与本地系统字体栈。
- [ ] 新增 `.github/workflows/pages.yml`（先确认是否同步合入 `main` 分支，并在 GitHub 仓库 Settings → Pages 开启 `GitHub Actions`）。
- [ ] 本地静态预览验收（如 `python3 -m http.server` 在 `website/` 与仓库根目录两种路径下分别打开验证相对路径兼容）：
  - [ ] 明暗双主题切换与刷新无闪烁；
  - [ ] 中英双语切换、URL `?lang=en` / `?lang=zh` 与 `<title>` 同步；
  - [ ] 桌面端与移动端（375px / 768px / 1280px+）响应式布局无溢出；
  - [ ] 功能 Tab 切换、Lightbox 大图预览与 `<details>` 折叠面板交互正常；
  - [ ] 8 个下载链接、`SHA256SUMS.txt`、Releases、Issues、`LICENSE-COMMERCIAL.md` 链接均准确有效；
  - [ ] 模拟 GitHub API 断网/失败时，页面静默降级至 `v1.8.0` 兜底配置且无控制台报错；
  - [ ] Network 面板确认零境外字体/CDN 请求。
- [ ] 推送上线后，在中国大陆网络与海外网络分别实测可访问性与下载按钮跳转。
