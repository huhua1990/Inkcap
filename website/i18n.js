/* Inkcap Website Bilingual Dictionary (zh-CN / en) */
(function () {
  const DICT = {
    'zh-CN': {
      'meta.title': 'Inkcap — macOS 与 Windows 上的轻量截图、标注和录屏工具',
      'meta.description': 'Inkcap 是一款使用 Rust 编写的轻量跨平台截图、标注、贴图、离线 OCR、AI 文本处理与录屏快剪工具。Full 版额外提供剪贴板历史、图片 OCR 文字搜索与局域网互传。',

      'common.zoomHint': '点击查看大图',
      'common.zoomAria': '放大查看截图',
      'common.badgeOfflineAi': '离线 + 按需 AI',
      'common.badgeMedia': 'MP4 / GIF',

      'nav.skip': '跳至正文',
      'nav.aria': '主导航',
      'nav.features': '功能预览',
      'nav.compare': '版本对比',
      'nav.download': '下载',
      'nav.shortcuts': '快捷键',
      'nav.privacy': '隐私',
      'nav.support': '支持项目',
      'nav.downloadCta': '下载',
      'nav.langAria': '切换至英文',
      'nav.themeAria': '切换深浅主题',
      'nav.githubAria': '访问 GitHub 仓库',
      'nav.menuAria': '展开或收起导航菜单',

      'hero.pillText': '一键编辑剪贴板图片',
      'hero.title': 'macOS 与 Windows 上的<br><span class="text-gradient">轻量截图、标注与录屏工具</span>',
      'hero.subtitle': '截图后即可标注、置顶对照、离线 OCR 或录屏快剪；按需接入自己的 AI，翻译截图、提取表格或先编辑文字再处理。Full 版额外提供剪贴板历史、图片文字搜索与局域网互传。',
      'hero.downloadFallback': '免费下载 Inkcap',
      'hero.noteFallback': '支持 macOS（ARM64 / 通用）与 Windows 10/11 x64',
      'hero.downloadMac': '下载 macOS 版（Full · ARM64）',
      'hero.noteMac': 'Apple 芯片推荐；Intel 通用版与 Base 版见下方 · {ver}',
      'hero.downloadWin': '下载 Windows 版（Full · EXE）',
      'hero.noteWin': 'Windows 10/11 x64 安装版；便携 ZIP 与 Base 版见下方 · {ver}',
      'hero.downloadOther': '查看 macOS 与 Windows 下载',
      'hero.noteOther': '当前提供 macOS（ARM64 / 通用）与 Windows 10/11 x64 安装包 · {ver}',
      'hero.allDownloads': '全部版本',
      'hero.trust1': 'Rust 原生编写 · 轻巧迅捷',
      'hero.trust2': '核心能力完全离线可用',
      'hero.trust3': 'macOS & Windows 双平台',
      'hero.trust4': 'GPL-3.0 + 商业双协议',
      'hero.zoomAria': '点击放大查看标注编辑器截图',
      'hero.caption': '写周报时，框出增长数字，用箭头指向流量峰值，再给邮箱打上马赛克。标好重点，直接复制到文档。',

      'img.annotate': 'Inkcap 深色标注编辑器，用编号、红框和箭头标出访问量与流量峰值，用马赛克遮住敏感信息',
      'img.select': '框选访问数据后，工具栏提供贴图、OCR、保存、复制和编辑操作',
      'img.assistant': 'Inkcap 本地 AI 面板示例，提取访问次数和独立访客数，整理为周报',
      'img.recorder': '录屏框选示例，选中设置窗口，开启系统声音和麦克风，使用 MP4 格式',
      'img.clipboard': '剪贴板面板预览已钉选的访问趋势图，左侧按类型筛选历史，右侧可粘贴、复制、OCR 或问 AI',
      'img.share': '局域网互传面板：左侧展示扫码二维码、局域网地址与 PIN，右侧可选择附近 Inkcap 设备直传或会话共享并查看收发记录',
      'img.sponsor': '微信赞赏码',

      'scenarios.eyebrow': '高频场景',
      'scenarios.title': '从截取到交付，一步顺滑衔接',
      'scenarios.desc': '复用系统文字识别、音视频编码和 WebView 能力，不绑架云端账号，也不拖慢日常节奏。',
      'scenarios.c1Title': '对照资料写文档',
      'scenarios.c1Desc': '按 F3 把图片或文字置顶在所有窗口前。图片可滚轮缩放、调透明度；长文可滚动、调字号、双击编辑，随时保存 PNG 或导出 TXT。',
      'scenarios.c2Title': '复制图片里的文字',
      'scenarios.c2Desc': '系统 OCR 在本机直接识别无法选中的文本；需要翻译、提取表格、润色或解释报错时，再预览去敏后交给自己的 AI 模型。',
      'scenarios.c3Title': '演示一段操作',
      'scenarios.c3Desc': '框选录制范围或全屏，分别控制系统声音和麦克风，中途可暂停，快剪去掉首尾等待时间后直接导出。',
      'scenarios.c4Title': '找回刚复制的内容',
      'scenarios.c4Desc': '多词搜索图片、文字和链接，支持手动 OCR 后按图片内文字找回原图，还能用片段填模板、用快链直达搜索。',
      'scenarios.c5Title': '把手机照片放进文档',
      'scenarios.c5Desc': '可信局域网内电脑直传或手机扫码互传原图与文件，接收后右键即可标注、贴图、OCR 或问 AI。',

      'features.eyebrow': '功能预览',
      'features.title': '每一张截图都是实机界面',
      'features.desc': '以下预览由 Inkcap 界面和渲染器生成，图表、剪贴板内容、互传记录和 AI 回复均为示例。点击截图可放大查看。',
      'features.tabsAria': '核心功能切换',
      'features.subshotAria': '切换截图预览',
      'features.t1': '截图与标注',
      'features.t2': '离线 OCR 与 AI',
      'features.t3': '录屏与快剪',
      'features.t4': '剪贴板与快链',
      'features.t5': '局域网互传',
      'features.subSelect': '框选工具栏',
      'features.subAnnotate': '标注编辑器',

      'features.p1Tag': 'Base 与 Full 均含',
      'features.p1Title': '截下来，直接用',
      'features.p1Lead': '按快捷键拖出选区。只要图片按 Enter 复制；想加说明按 E 或空格打开编辑器；需要对照就点「贴图」。',
      'features.p1L1': '<strong>精确框选</strong>　按住 <code>Shift</code> 画正方形，空格移动选区，按 <code>C</code> 取色（支持 HEX 与 RGB）。',
      'features.p1L2': '<strong>快速标注</strong>　箭头、自动递增编号、模糊/马赛克打码；方向键微调 1px / <code>Shift</code> 10px，<code>Alt/Option</code> 拖动复制。',
      'features.p1L3': '<strong>文字贴图（v1.8）</strong>　双击编辑、滚轮读长文、<code>Shift</code> 滚轮调字号、选中即复制或问 AI，可存 PNG 或导出 TXT。',

      'features.p2Tag': 'Base 与 Full 均含 · 本地优先',
      'features.p2Title': '从图片里取文字，也能接着问',
      'features.p2Lead': '调用 macOS Vision 或 Windows OCR 在本机离线识别；需要理解上下文时，再交给你自己配置的本地或云端大模型。',
      'features.p2L1': '<strong>截图问 AI</strong>　翻译、提取表格与代码、公式转 LaTeX、解释报错，并支持多轮追问。',
      'features.p2L2': '<strong>AI 文本处理（v1.8）</strong>　打开面板只预览文字，删去敏感信息后再点击预设：润色精简、中英互译、总结要点、结构化整理、解释代码或报错。',
      'features.p2L3': '<strong>自由接入服务</strong>　兼容 OpenAI（含 Ollama <code>http://127.0.0.1:11434/v1</code>）与 Anthropic 接口，密钥存系统钥匙串 / 凭据管理器。',

      'features.p3Tag': 'Base 与 Full 均含 · 离线编码',
      'features.p3Title': '录下操作，剪出关键几秒',
      'features.p3Lead': '演示设置步骤时只框住目标窗口。复用系统音视频编码能力，录制、暂停、裁剪一气呵成。',
      'features.p3L1': '<strong>区域与全屏</strong>　按 <code>⌥⌘R</code> / <code>Ctrl+Shift+R</code> 启动录屏，选好范围按 <code>Enter</code> 开始。',
      'features.p3L2': '<strong>独立音源开关</strong>　系统声音与麦克风默认关闭，按需分别开启，避免误录杂音。',
      'features.p3L3': '<strong>快剪与导出</strong>　拖动起止点去掉等待时间；带旁白教程导出 MP4，循环短操作导出 GIF。',

      'features.p4Tag': 'Full 全量版专属',
      'features.p4Title': '把复制过的内容找回来',
      'features.p4Lead': '即使刚刚又复制了链接，也能立刻找回刚才那张截图，直接粘贴、OCR 或交给 AI。',
      'features.p4L1': '<strong>多词搜索与钉选</strong>　输入多个关键词同时匹配，按 <code>⌘/Ctrl+1~9</code> 快速粘贴，常用条目可钉选。',
      'features.p4L2': '<strong>图片文字搜索（v1.8）</strong>　按需开启后，手动 OCR 图片即可凭图内文字命中并找回原图，默认关闭保障隐私。',
      'features.p4L3': '<strong>片段与快链</strong>　支持 <code>{date}</code>、<code>{time}</code>、<code>{clipboard}</code>、<code>{cursor}</code> 模板与 URL 编码快链（<code>{raw}</code> 插入原文）。',

      'features.p5Tag': 'Full 全量版专属',
      'features.p5Title': '局域网互传，免登录免云端',
      'features.p5Lead': '在可信局域网内快速收发原图、文字和文件，支持电脑直传与手机浏览器扫码共享。',
      'features.p5L1': '<strong>电脑直传</strong>　mDNS / UDP / HTTP 自动发现附近设备，也支持手动添加地址（如 <code>192.168.1.9:7890</code>）；拖放直传，接收端弹窗逐个确认（30 秒超时自动拒绝）。',
      'features.p5L2': '<strong>扫码与 PIN 共享</strong>　手机扫码或输入 4 位 PIN 加入会话，支持拍照、相册、文件、文件夹上传（默认上限 2 GiB）、断网重试与多选打包下载。',
      'features.p5L3': '<strong>无缝衔接后续处理</strong>　右键收到的图片即可编辑、转 PNG、贴图、OCR 或问 AI；支持 iPhone 分享菜单快捷指令。',

      'compare.eyebrow': '版本对比',
      'compare.title': 'Base 精简够用，Full 一步到位',
      'compare.desc': '两个版本均完全免费开源。Full 在 Base 全部功能之上，增加剪贴板历史、片段、快链与局域网互传，首次启动默认开启剪贴板监听。',
      'compare.colFeature': '能力',
      'compare.colBaseSub': '基础版',
      'compare.colFullSub': '全量版 · 推荐',
      'compare.r1': '框选 / 全屏截图、精确取色',
      'compare.r2': '标注编辑器（箭头、编号、马赛克、模糊、文字）',
      'compare.r3': '图片贴图与文字贴图（编辑 / PNG / TXT）',
      'compare.r4': '离线 OCR（Vision / Windows OCR）',
      'compare.r5': '外接 AI 与 AI 文本处理（本地 / 云端）',
      'compare.r6': '区域 / 全屏录屏与快剪（MP4 / GIF）',
      'compare.r7': '剪贴板历史、多词搜索与钉选',
      'compare.r8': '图片 OCR 文字搜索（默认关闭，按需开启）',
      'compare.r9': '常用片段（Snippets）与快链（Quicklinks）',
      'compare.r10': '局域网电脑直传与手机扫码 / PIN 互传',

      'download.eyebrow': '下载与安装',
      'download.title': '选择适合你系统的版本',
      'download.desc': '所有安装包均由 GitHub Actions 自动构建并发布于 GitHub Releases，附带 SHA-256 校验清单。页面会自动检查最新版本。',
      'download.currentLabel': '当前正式版',
      'download.syncFallback': '内置基准版本 · 自动追新',
      'download.syncLive': '已同步最新 Release',
      'download.releaseNotes': '版本说明',
      'download.checksums': 'SHA-256 校验清单',
      'download.allReleases': '全部历史版本',
      'download.wnTitle': '近期重点更新',
      'download.wn1': '<strong>剪贴板图片编辑</strong>　复制图片后按 ⌃⌥⌘E（macOS）或 Ctrl+Alt+E（Windows）直接编辑。托盘新增 AI 和图片编辑图标，编辑器的双滑杆图标可打开裁剪与压缩面板。',
      'download.wnImage': '<strong>图片加工与标注</strong>　裁剪、缩放或按目标大小压缩 JPEG，降低分辨率前先确认。新增实心遮挡、编号起点和样式记忆。',
      'download.wn2': '<strong>OCR 与 AI</strong>　离线整理识别文字，提取网址和数字。自定义文字和图片指令，预览后再发送。',
      'download.wn3': '<strong>局域网互传（Full）</strong>　从编辑器、贴图、剪贴板历史或录屏快剪发送，确认内容与目标后传输，失败可重试。',
      'download.wnFoot': '实心遮挡作用于导出成品，分享前请核对文件。原图和历史副本仍可能包含敏感信息。',
      'download.detected': '当前系统',
      'download.macDesc': 'Apple 芯片（M1–M4）推荐 ARM64；Intel Mac 请选择通用版。',
      'download.macArm': 'Apple 芯片 · ARM64',
      'download.recommended': '推荐 · DMG 安装包',
      'download.macUni': 'Intel 与 Apple 芯片 · 通用版',
      'download.dmgUniversal': 'Universal · DMG 安装包',
      'download.winDesc': '支持 x64 系统。提供一键安装版与解压即用的便携版 ZIP。',
      'download.winExe': 'x64 安装版 · EXE',
      'download.winExeSub': '推荐 · 含 WebView2 检测',
      'download.winZip': 'x64 便携版 · ZIP',
      'download.winZipSub': '解压到固定目录即可运行',
      'download.btnBase': 'Base',
      'download.btnFull': 'Full',
      'download.macGuideTitle': 'macOS 安装与权限指引',
      'download.macG1': '打开 DMG，将 Inkcap 拖到「应用程序」并启动。点击菜单栏中的 Inkcap 图标进入设置。',
      'download.macG2': '首次截图时，在「系统设置 → 隐私与安全性 → 屏幕录制」（部分系统称为「屏幕与系统音频录制」）中允许 Inkcap，并按提示重新打开应用。',
      'download.macG3': '录制旁白时允许访问麦克风。Full 用户如需回车直接粘贴或全局关键词展开，请在「辅助功能」中允许 Inkcap。',
      'download.winGuideTitle': 'Windows 安装与运行环境',
      'download.winG1': '运行安装程序，或将便携版 ZIP 完整解压到固定目录。启动 <code>inkcap.exe</code>，将录屏程序 <code>inkcap-rec.exe</code> 保留在同一目录。',
      'download.winG2': '从任务栏通知区域打开 Inkcap。设置、AI 和剪贴板面板使用 Microsoft Edge WebView2，缺少运行时时按安装器提示安装。',
      'download.winG3': '录制旁白前，在系统隐私设置中允许桌面应用访问麦克风。',

      'shortcuts.eyebrow': '默认快捷键',
      'shortcuts.title': '手指不离键盘，效率即刻到位',
      'shortcuts.desc': '可在「设置 → 快捷键」中改键。AI 文本处理默认使用 macOS ⌃⌥⌘T 或 Windows Ctrl+Alt+T。升级后若未绑定，可在「设置 → 外接 AI」中点击「默认」。',
      'shortcuts.colAction': '操作',
      'shortcuts.r1': '框选截图',
      'shortcuts.r2': '全屏截图',
      'shortcuts.r3': '将剪贴板图片或文字置顶',
      'shortcuts.editClipboard': '编辑剪贴板图片',
      'shortcuts.r4': '识别屏幕文字',
      'shortcuts.r5': '开始或停止录屏',
      'shortcuts.r6': '打开剪贴板历史',
      'shortcuts.r7': '局域网互传',
      'shortcuts.footnote': 'Mac 键盘上的 ⌘、⌥、⌃、⇧ 分别代表 Command、Option、Control 和 Shift。',

      'privacy.eyebrow': '数据与隐私',
      'privacy.title': '数据留在本机，去留由你掌控',
      'privacy.desc': '截图、标注、贴图、OCR 和录屏均可完全离线使用；只有主动发起 AI 请求时，所选内容才会发送到你自行配置的服务。',
      'privacy.c1Title': '截图文件',
      'privacy.c1Desc': '默认保存至 <code>~/Pictures/Inkcap</code>，文件名模板默认为 <code>SCR-%Y%m%d-%H%M%S</code>，支持插入宽度、高度与序号。',
      'privacy.c2Title': '截图历史',
      'privacy.c2Desc': '仅保存在内存中，退出应用即清空。默认保留 10 条（上限 20 条），超过 128 MiB 预算时优先压缩与淘汰旧图。',
      'privacy.c3Title': '剪贴板历史（Full）',
      'privacy.c3Desc': '本机明文 JSON 与图片保存，可从菜单暂停监听。未钉选默认保留 200 条（图片最多 30 张、单张上限 10 MB）。',
      'privacy.c4Title': '图片 OCR 搜索（Full）',
      'privacy.c4Desc': '默认关闭。开启后仅在手动识别时写入本机索引，随原图删除或淘汰；可在设置中单独清除识别文字并保留图片。',
      'privacy.c5Title': '局域网互传（Full）',
      'privacy.c5Desc': '默认保存至 <code>~/Downloads/Inkcap-Share</code>，会话结束保留。HTTP 为明文传输，请仅在可信局域网内使用。',
      'privacy.c6Title': 'AI 请求与密钥',
      'privacy.c6Desc': '发起请求时才发送所选图片或文字及提示词；API 密钥保存在 macOS 钥匙串或 Windows 凭据管理器。',
      'privacy.pathsTitle': '查看配置文件与剪贴板数据目录',
      'privacy.colPlatform': '平台',
      'privacy.colConfig': '配置文件',
      'privacy.colClipboard': '剪贴板目录（Full）',

      'faq.eyebrow': '常见问题',
      'faq.title': '快速排疑',
      'faq.q1': '快捷键没有反应怎么办？',
      'faq.a1': '先从菜单栏或任务栏通知区域触发同一操作。若菜单可用，在「设置 → 快捷键」查看冲突提示，改用空闲组合键。Mac 的 <code>F3</code> 若触发系统功能，可试用 <code>Fn+F3</code>。',
      'faq.q2': '为什么找不到剪贴板面板？',
      'faq.a2': '检查下载文件名是否带 <code>-full-</code>。使用 Full 版时，还可以从菜单检查剪贴板监听是否已暂停。',
      'faq.q3': '为什么录屏没有声音？',
      'faq.a3': '录制前请选择音源。应用声音需要打开系统声音，旁白需要打开麦克风并授予系统权限。需要保留音频时请导出 MP4。',
      'faq.q4': '下载较慢或想确认文件完整性怎么办？',
      'faq.a4': '安装包托管在 GitHub Releases。如遇网络波动，可稍后重试或配合代理下载；下载完成后可对照当版 <code>SHA256SUMS.txt</code> 使用 <code>shasum -a 256</code>（macOS）或 <code>Get-FileHash</code>（Windows）核验完整性。',

      'support.eyebrow': '支持项目',
      'support.title': '如果它帮你省下了时间',
      'support.desc': '欢迎点一个免费的 GitHub Star，这是开源项目持续维护和被更多人看到的最大动力。',
      'support.starBtn': '去 GitHub 点个 Star',
      'support.issueBtn': '提交建议或问题',
      'support.sponsorNote': '独立维护跨 macOS 与 Windows 的原生开源工具并不容易。如果你愿意请作者喝杯咖啡（完全自愿），欢迎微信扫码赞赏。',
      'support.sponsorToggle': '可选：微信赞赏码（适合国内用户）',
      'support.sponsorNoteEn': '完全自愿，感谢支持 Inkcap 持续迭代！',

      'license.eyebrow': '开源与许可',
      'license.title': 'GPL-3.0 + 商业双协议',
      'license.l1': '<strong>开源许可</strong>　默认采用 <a href="https://github.com/huhua1990/Inkcap/blob/main/LICENSE" target="_blank" rel="noopener noreferrer">GPL-3.0-only</a>。个人与企业均可在日常工作中免费使用；修改并分发衍生版本时须开放对应源码。',
      'license.l2': '<strong>商业授权</strong>　闭源分发、集成到专有产品、OEM / 白标或定制合规授权，请联系版权方获取<a href="https://github.com/huhua1990/Inkcap/blob/main/LICENSE-COMMERCIAL.md" target="_blank" rel="noopener noreferrer">商业许可</a>。',
      'license.l3': '<strong>商标保留</strong>　<code>Inkcap</code> 名称、图标与吉祥物归版权方保留，未经书面许可不得用于第三方重新打包上架。',
      'license.contactBtn': '联系商业授权（Issues）',
      'license.detailBtn': '查看商业许可说明',

      'footer.aria': '页脚导航',
      'footer.releases': '版本发布',
      'footer.shortcut': 'iPhone 快捷指令',
      'footer.commercial': '商业许可',

      'lightbox.aria': '图片放大预览',
      'lightbox.close': '关闭预览',
      'lightbox.prev': '上一张',
      'lightbox.next': '下一张',
    },

    en: {
      'meta.title': 'Inkcap — Lightweight Screenshot, Annotation & Recording for macOS & Windows',
      'meta.description': 'Inkcap is a fast Rust-built desktop utility for screenshots, annotations, pinned images & text, offline OCR, bring-your-own AI, and screen recording. Full adds clipboard history, image OCR search, and LAN share.',

      'common.zoomHint': 'Click to enlarge',
      'common.zoomAria': 'Enlarge screenshot',
      'common.badgeOfflineAi': 'Offline + BYO AI',
      'common.badgeMedia': 'MP4 / GIF',

      'nav.skip': 'Skip to content',
      'nav.aria': 'Primary navigation',
      'nav.features': 'Features',
      'nav.compare': 'Compare',
      'nav.download': 'Download',
      'nav.shortcuts': 'Shortcuts',
      'nav.privacy': 'Privacy',
      'nav.support': 'Support',
      'nav.downloadCta': 'Download',
      'nav.langAria': 'Switch to Simplified Chinese',
      'nav.themeAria': 'Toggle light and dark theme',
      'nav.githubAria': 'Open GitHub repository',
      'nav.menuAria': 'Toggle navigation menu',

      'hero.pillText': 'Edit clipboard images with a shortcut',
      'hero.title': 'Lightweight screenshot, annotation &amp;<br><span class="text-gradient">recording for macOS &amp; Windows</span>',
      'hero.subtitle': 'Capture, annotate, pin references, run offline OCR, or trim screen recordings in seconds. Plug in your own AI when you need translation, table extraction, or text refinement. Full adds clipboard history, image OCR search, and LAN transfer.',
      'hero.downloadFallback': 'Download Inkcap',
      'hero.noteFallback': 'Available for macOS (ARM64 / Universal) & Windows 10/11 x64',
      'hero.downloadMac': 'Download for macOS (Full · ARM64)',
      'hero.noteMac': 'Apple Silicon recommended; Intel Universal & Base below · {ver}',
      'hero.downloadWin': 'Download for Windows (Full · EXE)',
      'hero.noteWin': 'Windows 10/11 x64 installer; portable ZIP & Base below · {ver}',
      'hero.downloadOther': 'View macOS & Windows downloads',
      'hero.noteOther': 'Builds available for macOS (ARM64 / Universal) & Windows 10/11 x64 · {ver}',
      'hero.allDownloads': 'All downloads',
      'hero.trust1': 'Built in Rust · Fast & lean',
      'hero.trust2': 'Core workflows work offline',
      'hero.trust3': 'macOS & Windows native',
      'hero.trust4': 'GPL-3.0 + Commercial',
      'hero.zoomAria': 'Click to enlarge annotation editor screenshot',
      'hero.caption': 'Highlight metrics, point arrows at traffic spikes, and blur sensitive emails—then copy straight into your doc.',

      'img.annotate': 'Inkcap dark annotation editor showing numbered callouts, a red box, an arrow pointing to the peak, and mosaic redaction.',
      'img.select': 'Region selection toolbar offering pin, OCR, save, copy, and edit actions.',
      'img.assistant': 'Inkcap AI panel extracting visitor metrics and summarizing them into a weekly update.',
      'img.recorder': 'Screen recording overlay capturing a settings window with system audio, mic, and MP4 output.',
      'img.clipboard': 'Clipboard panel previewing a pinned traffic chart with type filters and quick actions for paste, copy, OCR, or AI.',
      'img.share': 'LAN Share panel showing a QR code, local address, and PIN on the left, with nearby devices and transfer history on the right.',
      'img.sponsor': 'WeChat Tip QR Code',

      'scenarios.eyebrow': 'Workflows',
      'scenarios.title': 'From capture to delivery without friction',
      'scenarios.desc': 'Reuses native system OCR, media encoding, and WebView engines—no mandatory cloud account, no bloat.',
      'scenarios.c1Title': 'Pin references on top',
      'scenarios.c1Desc': 'Press F3 to pin an image or text note above every window. Zoom images, tweak opacity, or scroll, resize text, edit inline, and export PNG/TXT.',
      'scenarios.c2Title': 'Grab text from any image',
      'scenarios.c2Desc': 'Offline system OCR extracts unselectable text locally. Need translation, tables, or error explanations? Review and send to your own AI model.',
      'scenarios.c3Title': 'Record quick demos',
      'scenarios.c3Desc': 'Select a region or full screen, toggle system audio and mic independently, pause anytime, trim head/tail, and export MP4 or GIF.',
      'scenarios.c4Title': 'Find what you copied',
      'scenarios.c4Desc': 'Search images, text, and links across multiple keywords—including OCR text inside images—plus dynamic snippets and quicklinks.',
      'scenarios.c5Title': 'Send phone photos over LAN',
      'scenarios.c5Desc': 'Direct computer-to-computer transfer or phone QR sharing on your trusted LAN, ready to annotate, OCR, or send to AI right away.',

      'features.eyebrow': 'Features',
      'features.title': 'Real screenshots, real workflows',
      'features.desc': 'Generated directly from Inkcap UI and renderer. Charts, clipboard entries, transfers, and AI replies are sample data. Click any image to enlarge.',
      'features.tabsAria': 'Feature showcase tabs',
      'features.subshotAria': 'Switch capture preview',
      'features.t1': 'Capture & Annotate',
      'features.t2': 'OCR & AI',
      'features.t3': 'Record & Trim',
      'features.t4': 'Clipboard & Quicklinks',
      'features.t5': 'LAN Share',
      'features.subSelect': 'Selection bar',
      'features.subAnnotate': 'Annotation editor',

      'features.p1Tag': 'Included in Base & Full',
      'features.p1Title': 'Capture it, use it immediately',
      'features.p1Lead': 'Drag a region with one shortcut. Press Enter to copy, E or Space to annotate, or Pin to keep it floating beside your work.',
      'features.p1L1': '<strong>Precision selection</strong> — Hold <code>Shift</code> for squares, Space to reposition, press <code>C</code> to sample HEX/RGB colors.',
      'features.p1L2': '<strong>Fast annotations</strong> — Arrows, auto-incrementing numbered markers, blur/mosaic redaction; nudge with arrow keys (1px / <code>Shift</code> 10px) and duplicate with <code>Alt/Option</code> drag.',
      'features.p1L3': '<strong>Text pins (v1.8)</strong> — Double-click to edit, scroll long notes, <code>Shift</code>+scroll to resize font, select text to copy or ask AI, save PNG or export TXT.',

      'features.p2Tag': 'Included in Base & Full · Local-first',
      'features.p2Title': 'Extract text locally, ask AI on demand',
      'features.p2Lead': 'On-device OCR runs via macOS Vision or Windows OCR. Connect your own local or cloud LLM only when deeper reasoning is needed.',
      'features.p2L1': '<strong>Screenshot Q&amp;A</strong> — Translate, extract tables or code, convert formulas to LaTeX, explain errors, and ask follow-up questions.',
      'features.p2L2': '<strong>AI text actions (v1.8)</strong> — Preview and scrub sensitive text before running presets: polish, translate, summarize, structure, or explain code/errors.',
      'features.p2L3': '<strong>Bring your own model</strong> — Works with OpenAI-compatible (including Ollama <code>http://127.0.0.1:11434/v1</code>) and Anthropic APIs. Keys live in Keychain / Credential Manager.',

      'features.p3Tag': 'Included in Base & Full · Native encoding',
      'features.p3Title': 'Record your screen, trim the dead air',
      'features.p3Lead': 'Frame just the window you want to demo. Native system encoders handle capture, pause, trim, and export smoothly.',
      'features.p3L1': '<strong>Region or full screen</strong> — Trigger with <code>⌥⌘R</code> / <code>Ctrl+Shift+R</code> and press <code>Enter</code> to start.',
      'features.p3L2': '<strong>Independent audio toggles</strong> — System audio and microphone default to off so you only record what you intend.',
      'features.p3L3': '<strong>Quick trim &amp; export</strong> — Drag start/end handles to trim pauses; export MP4 for tutorials or GIF for looping clips.',

      'features.p4Tag': 'Full edition exclusive',
      'features.p4Title': 'Never lose what you just copied',
      'features.p4Lead': 'Even after copying another URL, pull back the screenshot you took earlier and paste, OCR, or send it straight to AI.',
      'features.p4L1': '<strong>Multi-word search &amp; pins</strong> — Match multiple keywords at once, paste top results with <code>⌘/Ctrl+1–9</code>, and pin favorites.',
      'features.p4L2': '<strong>Image OCR search (v1.8)</strong> — Off by default. Enable it to index manually OCR-scanned images so you can find screenshots by the text inside them.',
      'features.p4L3': '<strong>Snippets &amp; Quicklinks</strong> — Use <code>{date}</code>, <code>{time}</code>, <code>{clipboard}</code>, and <code>{cursor}</code> templates, plus URL-encoded quicklinks (<code>{raw}</code> for unencoded text).',

      'features.p5Tag': 'Full edition exclusive',
      'features.p5Title': 'Local file sharing, zero cloud',
      'features.p5Lead': 'Exchange original photos, text, and files across your trusted LAN via direct desktop transfer or phone browser QR sessions.',
      'features.p5L1': '<strong>Direct desktop transfer</strong> — Auto-discover nearby Inkcap devices via mDNS / UDP / HTTP or add an IP manually (e.g. <code>192.168.1.9:7890</code>). Receivers confirm every transfer (30s timeout).',
      'features.p5L2': '<strong>QR &amp; PIN sessions</strong> — Scan on your phone or enter a 4-digit PIN to upload photos, files, or folders (2 GiB default limit), retry drops, and batch-download.',
      'features.p5L3': '<strong>Instant follow-up</strong> — Right-click received images to edit, convert to PNG, pin, OCR, or ask AI. Includes an iPhone Share Sheet shortcut.',

      'compare.eyebrow': 'Compare',
      'compare.title': 'Lean Base or all-in-one Full',
      'compare.desc': 'Both editions are free and open source. Full adds clipboard history, image OCR search, snippets, quicklinks, and LAN transfer (clipboard monitoring starts enabled on first launch).',
      'compare.colFeature': 'Capability',
      'compare.colBaseSub': 'Essential',
      'compare.colFullSub': 'Complete · Recommended',
      'compare.r1': 'Region / full-screen capture & color picker',
      'compare.r2': 'Annotation editor (arrows, numbers, mosaic, blur, text)',
      'compare.r3': 'Image pins & editable text pins (PNG / TXT export)',
      'compare.r4': 'Offline OCR (Vision / Windows OCR)',
      'compare.r5': 'BYO AI & AI text actions (local / cloud)',
      'compare.r6': 'Region / full-screen recording & quick trim (MP4 / GIF)',
      'compare.r7': 'Clipboard history, multi-word search & pins',
      'compare.r8': 'Image OCR text search (off by default, opt-in)',
      'compare.r9': 'Snippets & Quicklinks',
      'compare.r10': 'Direct LAN transfer & phone QR / PIN share',

      'download.eyebrow': 'Download',
      'download.title': 'Pick the build for your OS',
      'download.desc': 'Built automatically with GitHub Actions and published to GitHub Releases alongside SHA-256 checksums. This page checks for the latest release automatically.',
      'download.currentLabel': 'Latest release',
      'download.syncFallback': 'Built-in baseline · Auto-checking',
      'download.syncLive': 'Synced with latest Release',
      'download.releaseNotes': 'Release notes',
      'download.checksums': 'SHA-256 checksums',
      'download.allReleases': 'All releases',
      'download.wnTitle': 'Highlights',
      'download.wn1': '<strong>Edit clipboard images</strong> — Copy an image and press ⌃⌥⌘E on macOS or Ctrl+Alt+E on Windows. Look for the new AI and edit icons in the tray and the sliders icon for crop and compression in the editor.',
      'download.wnImage': '<strong>Image editing and annotation</strong> — Crop, resize or compress a JPEG to a target size. Confirm before reducing resolution. Add solid masks, choose a starting number and reuse styles.',
      'download.wn2': '<strong>OCR and AI</strong> — Clean up recognized text offline and extract links and numbers. Create custom text and image actions and review content before sending.',
      'download.wn3': '<strong>LAN transfers (Full)</strong> — Send from the editor, pins, clipboard history or recording trimmer. Review the content and destination, then send or retry.',
      'download.wnFoot': 'Solid masks apply to the exported image. Check the file before sharing. Originals and history copies may still contain sensitive information.',
      'download.detected': 'Your OS',
      'download.macDesc': 'ARM64 is recommended for Apple Silicon (M1–M4); Intel Macs should use Universal.',
      'download.macArm': 'Apple Silicon · ARM64',
      'download.recommended': 'Recommended · DMG installer',
      'download.macUni': 'Intel & Apple Silicon · Universal',
      'download.dmgUniversal': 'Universal · DMG installer',
      'download.winDesc': 'For Windows 10/11 x64. Choose the installer or extract-and-run portable ZIP.',
      'download.winExe': 'x64 Installer · EXE',
      'download.winExeSub': 'Recommended · Checks WebView2',
      'download.winZip': 'x64 Portable · ZIP',
      'download.winZipSub': 'Extract to a fixed folder and run',
      'download.btnBase': 'Base',
      'download.btnFull': 'Full',
      'download.macGuideTitle': 'macOS setup & permissions',
      'download.macG1': 'Open the DMG, drag Inkcap into Applications, and launch it. Open Settings from the menu bar icon.',
      'download.macG2': 'On first capture, allow Inkcap in System Settings → Privacy & Security → Screen Recording (or Screen & System Audio Recording), then relaunch when prompted.',
      'download.macG3': 'Allow Microphone access for voiceovers. For Full direct-paste on Enter or global snippet expansion, grant Accessibility permission.',
      'download.winGuideTitle': 'Windows setup & runtime',
      'download.winG1': 'Run the installer or extract the entire portable ZIP to a fixed folder. Launch <code>inkcap.exe</code> and keep <code>inkcap-rec.exe</code> in the same directory.',
      'download.winG2': 'Open Inkcap from the system tray. Settings, AI, and clipboard panels use Microsoft Edge WebView2 (prompted by the installer if missing).',
      'download.winG3': 'Before recording narration, allow desktop apps to access your microphone in Windows privacy settings.',

      'shortcuts.eyebrow': 'Shortcuts',
      'shortcuts.title': 'Built for muscle memory',
      'shortcuts.desc': 'Remap keys in Settings → Shortcuts. AI text actions default to ⌃⌥⌘T on macOS and Ctrl+Alt+T on Windows. If unbound after upgrading, restore the default in AI settings.',
      'shortcuts.colAction': 'Action',
      'shortcuts.r1': 'Capture region',
      'shortcuts.r2': 'Capture full screen',
      'shortcuts.r3': 'Pin clipboard image or text',
      'shortcuts.editClipboard': 'Edit clipboard image',
      'shortcuts.r4': 'OCR screen text',
      'shortcuts.r5': 'Start or stop recording',
      'shortcuts.r6': 'Open clipboard history',
      'shortcuts.r7': 'Open LAN Share',
      'shortcuts.footnote': 'On Mac keyboards, ⌘, ⌥, ⌃, and ⇧ stand for Command, Option, Control, and Shift.',

      'privacy.eyebrow': 'Privacy',
      'privacy.title': 'Your data stays on your device',
      'privacy.desc': 'Capture, annotation, pins, OCR, and recording run completely offline. Selected content leaves your machine only when you explicitly invoke an AI service you configured.',
      'privacy.c1Title': 'Screenshot files',
      'privacy.c1Desc': 'Saved to <code>~/Pictures/Inkcap</code> by default using template <code>SCR-%Y%m%d-%H%M%S</code> (supports width, height, and sequence tokens).',
      'privacy.c2Title': 'Capture history',
      'privacy.c2Desc': 'Kept strictly in memory and cleared on quit. Defaults to 10 items (max 20) with a 128 MiB budget and automatic compression.',
      'privacy.c3Title': 'Clipboard history (Full)',
      'privacy.c3Desc': 'Stored locally as plain JSON and image files; pause monitoring anytime from the tray. Unpinned default: 200 items (up to 30 images, 10 MB each).',
      'privacy.c4Title': 'Image OCR search (Full)',
      'privacy.c4Desc': 'Off by default. Only manually scanned images are indexed locally and pruned with the image. Clear OCR text without deleting images in Settings.',
      'privacy.c5Title': 'LAN Share (Full)',
      'privacy.c5Desc': 'Received files save to <code>~/Downloads/Inkcap-Share</code> and persist after sessions end. Plain HTTP—use only on trusted local networks.',
      'privacy.c6Title': 'AI requests & keys',
      'privacy.c6Desc': 'Sends only the content and prompt you choose when you run an action. API keys are stored in macOS Keychain or Windows Credential Manager.',
      'privacy.pathsTitle': 'Config & clipboard data directories',
      'privacy.colPlatform': 'Platform',
      'privacy.colConfig': 'Config file',
      'privacy.colClipboard': 'Clipboard directory (Full)',

      'faq.eyebrow': 'FAQ',
      'faq.title': 'Quick answers',
      'faq.q1': 'Why isn’t a shortcut working?',
      'faq.a1': 'Try triggering the same action from the menu bar or system tray. If that works, check for conflicts in Settings → Shortcuts. On macOS, try <code>Fn+F3</code> if <code>F3</code> triggers Mission Control.',
      'faq.q2': 'Where is the clipboard panel?',
      'faq.a2': 'Confirm the downloaded filename includes <code>-full-</code>. If you are on Full, also verify clipboard monitoring is not paused in the tray menu.',
      'faq.q3': 'Why is there no audio in my recording?',
      'faq.a3': 'Enable system audio and/or microphone before recording and grant OS microphone permission. Export as MP4 to keep audio tracks.',
      'faq.q4': 'Slow download or want to verify file integrity?',
      'faq.a4': 'Binaries are hosted on GitHub Releases. Verify downloaded installers against <code>SHA256SUMS.txt</code> using <code>shasum -a 256</code> (macOS) or <code>Get-FileHash</code> (Windows).',

      'support.eyebrow': 'Support',
      'support.title': 'Saved you some time today?',
      'support.desc': 'A free GitHub Star is the best way to support ongoing maintenance and help more people discover Inkcap.',
      'support.starBtn': 'Star on GitHub',
      'support.issueBtn': 'Share feedback',
      'support.sponsorNote': 'Independently maintaining a native macOS and Windows open-source tool takes real effort. If you’d like to buy the author a coffee (totally optional), feel free to scan with WeChat Pay.',
      'support.sponsorToggle': 'Optional: WeChat Tip Jar (for Chinese users)',
      'support.sponsorNoteEn': 'Totally optional—if Inkcap saves you time and you’d like to buy the author a coffee via WeChat Pay, thank you!',

      'license.eyebrow': 'License',
      'license.title': 'GPL-3.0 + Commercial dual license',
      'license.l1': '<strong>Open Source</strong> — Licensed under <a href="https://github.com/huhua1990/Inkcap/blob/main/LICENSE" target="_blank" rel="noopener noreferrer">GPL-3.0-only</a> by default. Free for personal and internal business use; redistributed modifications must disclose source.',
      'license.l2': '<strong>Commercial License</strong> — Closed-source redistribution, proprietary embedding, OEM/white-labeling, or custom enterprise terms require a separate <a href="https://github.com/huhua1990/Inkcap/blob/main/LICENSE-COMMERCIAL.md" target="_blank" rel="noopener noreferrer">Commercial License</a>.',
      'license.l3': '<strong>Trademarks</strong> — The <code>Inkcap</code> name, icon, and mascot are reserved and may not be used to republish modified forks or store listings without written consent.',
      'license.contactBtn': 'Commercial inquiries (Issues)',
      'license.detailBtn': 'Read commercial license',

      'footer.aria': 'Footer navigation',
      'footer.releases': 'Releases',
      'footer.shortcut': 'iPhone Shortcut',
      'footer.commercial': 'Commercial License',

      'lightbox.aria': 'Image preview modal',
      'lightbox.close': 'Close preview',
      'lightbox.prev': 'Previous image',
      'lightbox.next': 'Next image',
    },
  };

  let currentLang = document.documentElement.getAttribute('data-lang') === 'en' ? 'en' : 'zh-CN';

  function t(key, params) {
    const pack = DICT[currentLang] || DICT['zh-CN'];
    let value = pack[key];
    if (value === undefined) {
      value = DICT['zh-CN'][key] || key;
    }
    if (params) {
      Object.keys(params).forEach(function (name) {
        value = value.replace(new RegExp('\\{' + name + '\\}', 'g'), params[name]);
      });
    }
    return value;
  }

  function applyLanguage(lang, persist) {
    currentLang = lang === 'en' ? 'en' : 'zh-CN';
    document.documentElement.lang = currentLang;
    document.documentElement.setAttribute('data-lang', currentLang);

    if (persist) {
      try {
        localStorage.setItem('inkcap-lang', currentLang);
      } catch (e) {
        // Ignore storage errors
      }
    }

    document.title = t('meta.title');
    const descMeta = document.querySelector('meta[name="description"]');
    if (descMeta) {
      descMeta.setAttribute('content', t('meta.description'));
    }

    document.querySelectorAll('[data-i18n]').forEach(function (el) {
      const key = el.getAttribute('data-i18n');
      el.textContent = t(key);
    });

    document.querySelectorAll('[data-i18n-html]').forEach(function (el) {
      const key = el.getAttribute('data-i18n-html');
      el.innerHTML = t(key);
    });

    document.querySelectorAll('[data-i18n-alt]').forEach(function (el) {
      const key = el.getAttribute('data-i18n-alt');
      el.setAttribute('alt', t(key));
    });

    document.querySelectorAll('[data-i18n-aria]').forEach(function (el) {
      const key = el.getAttribute('data-i18n-aria');
      el.setAttribute('aria-label', t(key));
    });

    const toggleLabel = document.getElementById('lang-toggle-label');
    if (toggleLabel) {
      toggleLabel.textContent = currentLang === 'zh-CN' ? 'EN' : '中';
    }

    const sponsorZh = document.getElementById('sponsor-zh');
    const sponsorEn = document.getElementById('sponsor-en');
    if (sponsorZh && sponsorEn) {
      const isZh = currentLang === 'zh-CN';
      sponsorZh.hidden = !isZh;
      sponsorEn.hidden = isZh;
    }

    window.dispatchEvent(new CustomEvent('inkcap:langchange', { detail: { lang: currentLang } }));
  }

  window.INKCAP_I18N = {
    DICT: DICT,
    getLang: function () { return currentLang; },
    t: t,
    applyLanguage: applyLanguage,
  };
})();
