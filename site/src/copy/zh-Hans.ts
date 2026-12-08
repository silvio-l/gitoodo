import type { SiteCopy } from "./types";

export const zhHans: SiteCopy = {
  meta: {
    title: "Gitoodo – 让 AI 编码智能体逐个完成你的 issue（开源）",
    description:
      "适用于 macOS 和 Windows 的开源编排器：AI 编码智能体逐个完成你的 issue，必需的检查通过后合并。支持 Forgejo、Gitea、GitHub、GitLab。",
  },
  nav: {
    label: "主导航",
    skip: "跳到正文",
    menu: "菜单",
    how: "工作流程",
    features: "功能",
    faq: "常见问题",
    download: "安装",
    theme: {
      system: "跟随系统",
      light: "浅色",
      dark: "深色",
      switch: "外观：{current}，切换到{next}",
    },
  },
  cta: {
    mac: "下载 macOS 版",
    windows: "下载 Windows 版",
    other: "所有下载和系统",
    github: "GitHub 上的源代码",
    note: "免费 · 开源（MIT）· macOS（Apple 芯片）和 Windows 10/11",
    meta: "版本 {version} · {size}",
    unsigned: "安装程序尚未签名，Windows 可能会发出警告：请点击“更多信息”，再点击“仍要运行”。",
    windowsRemove:
      "在“设置 → 应用”中卸载会保留你设置的后台服务、设置和令牌；“入门”中的卸载命令会移除全部内容。",
    share: "把链接发给我",
    shareSubject: "桌面版 Gitoodo",
    shareText: "Gitoodo：编码智能体逐个完成你的 issue，直到合并。",
    install: {
      title: "或在终端中安装",
      tabs: "安装命令",
      mac: "macOS · 终端",
      windows: "Windows · PowerShell",
      copy: "复制",
      copied: "已复制",
      copyFailed: "无法复制。请选中命令后自行复制。",
      what: "它会做什么？",
      checks: "安装前会校验 SHA-256 校验和与签名。",
      windowsUnsigned:
        "Windows 安装程序签名后将提供 PowerShell 命令。在此之前，请下载 Windows 安装程序。",
    },
  },
  hero: {
    eyebrow: "面向 AI 编码智能体的开源编排器",
    headline: "编码智能体逐个完成你的 issue，直到合并。",
    sub: "Gitoodo 为就绪的 issue 启动你的编码智能体，并在仓库要求的检查通过后合并。你沿用已有的登录，智能体的提问以卡片形式出现在应用里，由你回答。",
    worksWithLabel: "支持",
    videoLabel: "无声视频：一个 issue 变为就绪，智能体接手、提出问题、得到回答，拉取请求随即合并。",
    videoPlay: "播放视频",
    videoPause: "暂停视频",
  },
  showcase: {
    label: "应用界面",
    tabs: [
      {
        id: "orchestrate",
        tab: "流程",
        alt: "",
        caption: "从就绪的 issue 到合并，一段无声短视频。",
      },
      {
        id: "overview",
        tab: "概览",
        alt: "概览：本周的合并、已关闭的 issue 和回答，worker 槽位的使用情况，以及最近几周的活动。",
        caption: "概览用数字呈现你的一周：合并、回答、worker 使用情况和活动。",
      },
      {
        id: "chat",
        tab: "对话",
        alt: "编排器聊天，一张提案卡片正等待“应用”。",
        caption: "聊天会提出改动建议。点击“应用”后才会写入。",
      },
      {
        id: "board",
        tab: "所有仓库",
        alt: "“所有仓库” → Issue：每个仓库的未关闭 issue，含状态、依赖和拉取请求。",
        caption: "“所有仓库”从你的 issue 和标签中读取当前状态。",
      },
      {
        id: "release",
        tab: "发布",
        alt: "发布视图：每个仓库的下一个版本及其进度、之后的版本，以及尚未归入任何版本的 issue。",
        caption: "发布就是你代码平台上的里程碑。自动驾驶会先完成下一个版本。",
      },
      {
        id: "questions",
        tab: "问我的",
        alt: "“问我的”：智能体待回答的问题，附期限和仓库。",
        caption: "智能体的每个待回答问题，附期限和仓库。",
      },
      {
        id: "steer",
        tab: "会话",
        alt: "“所有仓库”下的会话：每个运行中的智能体是一个磁贴，带实时终端，可暂停、重启或取消。",
        caption: "每个运行中的会话都是一个磁贴：旁观、在终端里输入、发送指令、暂停或重启。",
      },
    ],
  },
  stage: {
    label: "一个正在走向发布的项目",
    release: "下一个版本",
    steps: [
      { title: "项目", text: "你在聊天里描述要做什么，或者让 AI 通过访谈帮你理清。" },
      { title: "Issue", text: "由此产生带依赖和优先级的 issue，并排进下一个版本。" },
      {
        title: "分诊",
        text: "还没人定过的，由最小的模型定下类型、优先级和大小。",
      },
      { title: "就绪", text: "#41 原先被 #38 阻塞。#38 合并后，它就绪了。" },
      {
        title: "智能体",
        text: "智能体在独立的工作副本（worktree）里处理 issue，并打开拉取请求。",
      },
      { title: "合并", text: "按你仓库的方式合并，worktree 和分支随之清理。" },
    ],
  },
  features: {
    title: "工作由你的 issue 决定，有疑问时由你拍板。",
    intro:
      "Gitoodo 不另建工单系统。要做什么写在你的 issue 里，每个结果也会回到那里：拉取请求、评论或标签。",
  },
  idea: {
    title: "在聊天里商量要做什么。",
    text: "在聊天里，你选定的编程智能体会以卡片形式提议 issue、标签和评论。只有你点击“应用”后，Gitoodo 才会把改动写入代码平台。",
    commands:
      "输入 `/` 可调用 `/status` 或 `/pause` 之类的命令，`#` 引用 issue 和拉取请求，`@` 引用仓库和文件。出了问题时，`/doctor` 会在一张列表里检查账号、服务和智能体。",
    plan: "较大的项目由你和它一起拆分：每个新 issue 它都会单独用一张卡片提议，包含标题、正文和标签。想法还不够清晰时，新建任务时的访谈会分几轮向你提问，再据此写出描述。",
    shotAlt: "编排器聊天，一张提案卡片正等待“应用”。",
  },
  forge: {
    title: "下一步做什么，早就写在你的 issue 里了。",
    text: "Gitoodo 读取标签、依赖和优先级，据此算出哪个 issue 已就绪。依赖中出现循环时，它会报告。Gitoodo 重启后，会重新从代码平台读取当前状态。",
    releases:
      "如果你规划了版本，Gitoodo 会先处理下一个版本的 issue 及其依赖。你的版本仍是代码平台上的里程碑。完成时由你检查计划；你确认后，Gitoodo 会撰写发布说明、打上标签，并创建发布草稿。",
    labels:
      "状态标签 `ready`、`in-progress`、`in-review`、`blocked`、`needs-human` 和 `stalled` 由它自己维护。每个仓库有一根进度条，显示下一个版本完成了多少。",
    shotAlt: "“所有仓库”：每个仓库的未关闭 issue，含状态、依赖和拉取请求。",
  },
  flow: {
    title: "每个就绪的 issue 一个智能体，一直到合并。",
    text: "只有智能体提问，或 Resolver 也无法让卡住的 issue 继续时，才需要你介入。某个 issue 失败时，其他的继续进行。",
    steps: [
      "智能体在独立的 worktree 里启动。两个智能体绝不会领到同一个 issue。",
      "智能体卡住或检查失败时，Gitoodo 会在同一分支上重新启动它。",
      "如果 issue 重启后仍然卡住，或者出现合并冲突，Resolver 会尝试一次修复根源。",
      "拉取请求会被更新，并按你的仓库允许的方式合并：Squash、Merge、Rebase 或 Fast-Forward。",
      "之后 Gitoodo 清理 worktree 和分支。",
    ],
    shotAlt: "会话：每个 issue 上运行的智能体，带暂停、重启和终端。",
  },
  steer: {
    text: "每个 worker 你都可以暂停、重启或取消，也可以优先处理某个 issue、暂停某个仓库；⌘⇧H 停止一切。对每个 worker，你都可以接入它正在运行的终端。",
    usage:
      "对于 Claude Code、Codex 和使用 Google 登录的 Gemini CLI，Gitoodo 会显示你订阅的额度已用了多少。达到 90%（可调）后，它不再用该智能体启动新的 worker。如果这些智能体使用 API 密钥，你可以设置每月预算，并对照查看估算费用；需要停下时得你自己暂停。",
    terminal:
      "按 ⌘⇧A，可在应用内打开独立的智能体会话，既可以在工作副本中，也可以在全新的 worktree 中，或者打开一个不带智能体的终端。",
  },
  questions: {
    title: "智能体需要决定时，会来问你。",
    text: "提问会以卡片形式出现在 Gitoodo 里，同时作为评论出现在 issue 上。智能体的推荐已预先选好；你可以在卡片上点一下回答，也可以直接在 issue 里回复。",
    details:
      "托盘里的计数显示有哪些事在等你：问题、审批和卡住的 issue。点击“与 AI 讨论”，Gitoodo 会起草一个回答，经你确认后才发到 issue 上。",
    shotAlt: "一张带两个选项的问题卡片，智能体的推荐已预先选中。",
  },
  more: {
    title: "日常用得上的功能",
    intro: "配置仓库、转交问题、让更多电脑一起干活：这些原本要手动做或自己写脚本。",
    items: [
      {
        id: "agents",
        title: "任选智能体，也可本地运行",
        text: "聊天、分诊和 worker 各自选择智能体和模型。通过 OpenCode 和 Pi 还能使用本地模型，通过 ACP 接入更多智能体。",
      },
      {
        id: "forward",
        title: "问题交给对的人",
        text: "问题可以转给你信任的人，按仓库设置的规则还能根据标签直接发给对方。通过 Slack、Teams 或 Matrix，需要回答的人会被提及。",
        alt: "“转发”对话框，正在选择一个人。",
      },
      {
        id: "merge",
        title: "合并方式由你选",
        text: "Squash、Merge、Rebase 或 Fast-Forward，可统一设置，也可按仓库单独设置。合并前，Gitoodo 会让分支保持最新。",
        alt: "合并方式设置，含四个选项。",
      },
      {
        id: "setup",
        title: "不写脚本就能准备就绪",
        text: "初始设置会检查你的智能体是否已登录，连接账号，并为选定的仓库开启编排器。设置助手会创建缺少的标签，列出还缺哪些仓库设置，旧标签要先预览才会迁移。",
        alt: "设置助手，带一个仓库的检查清单。",
      },
      {
        id: "accounts",
        title: "多个账号，令牌存在钥匙串",
        text: "每个代码平台可用多个账号，自托管的也行。令牌向导会准确列出当前模式所需的权限。系统请求授权时，Gitoodo 会显示“允许访问”。",
        alt: "账号列表，含两个代码平台和令牌向导。",
      },
      {
        id: "memory",
        title: "跨所有仓库的记忆",
        text: "反复出现的事情，比如你希望某类问题怎么解决，Gitoodo 会记成一条简短条目，并交给相关的 worker。worker 提出的条目要经你确认才生效。",
      },
      {
        id: "intake",
        title: "外部贡献集中审批",
        text: "陌生人提交的 issue，Gitoodo 会集中起来等你批准，每条选“是”或“否”。受信任作者附有描述的 issue 直接视为就绪；选“否”则关闭该 issue。",
      },
      {
        id: "hosts",
        title: "第二台电脑也一起干活",
        text: "worker 也可以通过 SSH 在其他 Mac、PC 或 Linux 电脑上运行。Gitoodo 会校验主机密钥，代码平台的令牌只留在主电脑上。",
      },
      {
        id: "automations",
        title: "自己动起来的工作",
        text: "自动化会按计划或在某个事件发生时运行一段提示词。此外每个仓库还有九条内置规则，每条都可单独关闭。",
      },
      {
        id: "reviews",
        title: "评审意见交给智能体",
        text: "受信任的评审者要求修改拉取请求时，worker 会在同一分支上重新启动，逐条处理。三轮之后，Gitoodo 会来问你。",
      },
      {
        id: "phone",
        title: "用手机回答问题",
        text: "适用于 iPhone 和 Android 的 Gitoodo 应用，用二维码配对一次后，就能显示“问我的”、回答卡片、按仓库开关自动驾驶，并提醒你新的问题。端到端加密直达你自己的电脑，默认关闭。",
      },
      {
        id: "halt",
        title: "一键停止一切",
        text: "⌘⇧H 停止所有 worker，Gitoodo 也不再向代码平台写入任何内容。继续后，每个仓库恢复原状。",
      },
    ],
  },
  versus: {
    title: "Gitoodo 替你做了什么",
    intro: "对比你自己在终端里启动的智能体，以及单靠 issue 跟踪器。",
    feature: "任务",
    self: "自己启动智能体",
    tracker: "仅用 issue 跟踪器",
    yes: "是",
    no: "否",
    rows: [
      {
        label: "每个就绪的 issue 都会启动一个智能体",
        self: "逐个手动",
        tracker: "",
      },
      {
        label: "下一个 issue 由依赖、优先级和版本计划决定",
        self: "",
        tracker: "自己排序",
      },
      {
        label: "智能体的提问以带推荐的卡片送到你面前",
        self: "只在打开的终端里",
        tracker: "以评论形式",
      },
      {
        label: "每个 issue 独立的 worktree，完成后清理",
        self: "手动",
        tracker: "",
      },
      {
        label: "按你仓库允许的方式合并",
        self: "手动",
        tracker: "手动",
      },
      {
        label: "仅在必需的检查和评审通过后合并",
        self: "手动",
        tracker: "手动",
      },
      {
        label: "状态保存在你的 issue 里",
        self: "",
        tracker: "是",
      },
    ],
  },
  privacy: {
    appLink: "应用隐私说明",
  },
  contact: {
    launcher: "给 Silvio 和 Maik 写信",
    greetingTitle: "你好！",
    greetingText: "对 Gitoodo 有疑问，或发现哪里不好用？直接在这里给我们写信。",
    greetingFrom: "Silvio 和 Maik，Gitoodo 的开发者",
    greetingDismiss: "关闭问候",
    title: "给我们写信",
    intro: "你的消息会通过电子邮件发给我们，不会公开。",
    close: "关闭",
    category: "关于什么？",
    categories: { problem: "问题", idea: "想法", other: "其他" },
    message: "消息",
    messageHint: "请不要填写令牌或登录凭据。",
    email: "用于回复的邮箱（可选）",
    emailHint: "没有邮箱地址，我们就无法回复你。",
    privacy: "我们会发送你的消息、类别、你填写的邮箱，以及本页的语言和路径。",
    privacyLink: "隐私",
    send: "发送",
    again: "新消息",
    noScript: "未启用 JavaScript 时，请通过邮件联系我们：",
    mailFallback: "你也可以通过邮件联系我们：",
    status: {
      sending: "正在发送…",
      sent: "谢谢，你的消息已送达。编号：{reference}",
      sentNoReference: "谢谢，你的消息已送达。",
      invalidMessage: "请先写几句话。",
      invalidEmail: "请输入有效的邮箱地址，或留空。",
      rateLimited: "刚才收到的消息太多。请在 {time}后再试；你的文字会保留。",
      rejected: "消息未被接受。请检查内容后重新发送。",
      tooLong: "消息太长，请缩短。",
      unavailable: "目前无法发送。你的文字会保留，请在 {time}后再试。",
      unreachable: "目前无法从这里发送。你的文字会保留。",
    },
  },
  legal: {
    title: "隐私说明：网站与手机应用",
    description:
      "Gitoodo 网站和手机应用处理哪些数据：托管、下载、联系表单、使用 Matomo 的自托管无 Cookie 访问统计，以及无需账号、不做跟踪的手机应用。",
    back: "← 返回首页",
    intro:
      "本页说明访问 Gitoodo 网站和使用手机应用时会处理哪些数据。桌面应用另有说明文档，见下文。本页以德文版本为准。",
    controllerTitle: "负责方",
    controllerText: "本网站和手机应用的负责方：",
    hostingTitle: "托管",
    hostingText:
      "本网站是静态网站，由 GitHub Inc.（美国）的 GitHub Pages 服务提供。打开页面时，GitHub 会处理技术上必需的访问数据：IP 地址、时间、请求的地址和浏览器标识。法律依据为 GDPR 第 6 条第 1 款 f 项（对网站可访问性的正当利益）。向美国传输数据受欧盟—美国数据隐私框架和标准合同条款（GDPR 第 46 条第 2 款 c 项）保障。字体、图片和脚本都由本网站自身提供，不使用 CDN。",
    releasesTitle: "下载",
    releasesText:
      "下载按钮指向 GitHub（`github.com`）上的安装程序。只有在你点击其中一个时，浏览器才会从 GitHub 下载文件；此时 GitHub 会获得你的 IP 地址和浏览器标识。法律依据是 GDPR 第 6 条第 1 款 (f) 项。页面本身在加载时不会向 GitHub 查询任何内容。",
    analyticsTitle: "使用 Matomo 统计",
    analyticsWhat:
      "为了了解谁在访问本网站、什么内容对他们有帮助，我们使用开源软件 Matomo。它会记录截去两个字节的 IP 地址、浏览器、操作系统、设备类型、屏幕分辨率和浏览器语言，由此推断的国家和地区，你来自哪个页面，链接中的推广参数（例如 `utm_campaign`），以及访问的页面及其语言、时间和停留时长。此外还记录不含任何内容的事件：点击下载、源代码、支持及其他按钮，切换语言，哪些区块出现在屏幕上，打开了哪些常见问题条目，视频是否被播放，是否发送了联系消息（仅记录其类别），以及技术性加载指标（Core Web Vitals）。",
    analyticsWhere:
      "Matomo 运行在我们自己位于德国 netcup GmbH 的服务器（`matomo.silvio-und-maik.de`）上。数据不会提供给第三方。不建立用户画像，也不进行跨设备追踪；只做汇总分析。",
    analyticsCookies:
      "Matomo 在这里不设置 Cookie，也不读取你设备上的任何内容。因此根据德国 TDDDG 第 25 条无需征得同意，也没有 Cookie 横幅。法律依据为 GDPR 第 6 条第 1 款 f 项，即我们按需改进网站和应用的正当利益。Matomo 不读取浏览器的“请勿跟踪”设置；你可以通过下方的选项提出反对。",
    analyticsRetention: "原始数据在 180 天后删除。之后只保留不含个人数据的汇总报告。",
    analyticsOptOut:
      "你可以随时提出反对（GDPR 第 21 条）：取消勾选下方选项即可。为使反对生效，Matomo 会在你的浏览器中为本网站保存 Cookie `mtm_consent_removed`。删除它后，你的访问会再次被统计。",
    analyticsOptOutFallback:
      "无法加载反对选项，例如因为 JavaScript 或 Matomo 的地址被拦截。只要这种情况持续，就不会记录任何数据。你也可以通过电子邮件提出反对。",
    storageTitle: "浏览器存储",
    storageText:
      "如果你在页眉或页面底部选择一种语言，网站会把这一选择保存在浏览器的本地存储中（`gitoodo.site.language`），下次首页会以该语言打开。该条目不会离开你的设备，是这项功能所必需的（TDDDG 第 25 条第 2 款第 2 项）。联系表单不会在你的浏览器中保存任何内容，只会记下你已看过或关闭了联系按钮旁的问候（`gitoodo.site.contact.greeted`），这样它不会每次访问都出现。你的草稿只在页面打开期间存在。如果你在页眉中选择“浅色”或“深色”，网站会将其保存在 `gitoodo-theme` 中，下次访问时页面会保持该外观；选择“跟随系统”会删除该条目。它同样不会离开你的设备，只用于这项功能。",
    contactTitle: "联系表单",
    contactText:
      "通过页面底部的圆形按钮，你可以给我们写信。只有在你点击“发送”后，浏览器才会把你的消息、所选类别、你填写的邮箱地址以及页面的语言和路径发送到我们的中继服务（`relay.silvio-und-maik.de`）。法律依据是 GDPR 第 6 条第 1 款 (b) 和 (f) 项：处理你的请求。",
    contactPath:
      "中继服务运行在德国 netcup GmbH 的服务器上，位于 Cloudflare 之后（流量经过 Cloudflare 的网络），并通过其邮件服务商把消息以电子邮件转发到我们的邮箱；你的邮箱地址会成为回复地址。中继服务不保存内容。为防止滥用，它会在一小时内按哈希后的 IP 地址统计请求次数，并只记录发送方标识、时间、编号、结果、大小，以及用每日更换的盐值计算的 IP 地址哈希；该日志在 14 天后删除。邮件会保留在我们的邮箱中，直到事情处理完毕。",
    appTitle: "应用",
    appText:
      "桌面应用与本网站相互独立。它无需账号，令牌保存在系统钥匙串中，并会向我们在欧盟的自有服务器发送匿名、无 Cookie 的使用统计：默认开启，绝不包含仓库名称、内容或令牌，并可随时关闭，在初次设置时或在“设置 → 通用”中均可。详情见应用的隐私说明文档。",
    phoneTitle: "手机应用",
    phoneText: [
      "Gitoodo 的 iPhone 和 Android 手机应用（`de.gitoodo.app.mobile`）显示你自己的 Gitoodo 桌面应用中的问题，并把你的回答发回桌面应用。它不需要账号，也不含统计、广告或跟踪；Android 上的扫码组件会向 Google 报告哪些信息，见下文。",
      "你只需配对一次：扫描桌面应用显示的二维码；没有摄像头时，也可以输入二维码下方显示的地址。应用通过本地网络与这台电脑收发问题和回答：它只接受本地网络地址，从不经过代理，每个请求都经过端到端加密（X25519、HKDF-SHA256、ChaCha20-Poly1305）。网络中的窃听者只能看到密文。系统会就访问本地网络询问你一次。传输的内容包括：你的电脑在“给我的问题”中列出的问题（含账号、仓库、编号、标题和内容）、你的回答、评论和操作，你的仓库列表及其自动驾驶状态和正在运行的会话，以及一个粗略的设备名称（例如“iPhone · App”），电脑用它来列出这部手机。桌面应用会以你的账号把回答作为评论发布到你的代码托管平台上，那里适用该平台的隐私政策。",
      "应用在手机上只保存三样东西。配对信息（电脑的地址和名称、设备 ID 和密钥）保存在系统的安全存储中：iOS 上是钥匙串，不同步；Android 上用 Android Keystore 中的密钥加密。应用数据文件夹中的 `seen.json` 只记录已经显示过的条目的账号、仓库、编号和开始等待的时间，以免同一个问题提醒两次；其中没有标题或内容。此外，应用界面的存储会记下你是开启了通知还是选择以后再说（`gitoodo.mobile.notify`）。问题和回答只用于显示，应用不会长期保存。",
      "应用只在扫描配对二维码时使用摄像头，而且要在你允许之后。图像在设备上处理，既不保存也不发送。在 iOS 上由系统本身识别二维码。在 Android 上由 Google ML Kit 通过 Google Play 服务完成；据 Google 说明（developers.google.com/ml-kit/android-data-disclosure），ML Kit 会把设备和应用信息、设备或安装标识符、性能指标和错误代码加密发送给 Google，用于诊断和使用情况分析。法律依据为 GDPR 第 6 条第 1 款 f 项（我们对可靠扫码功能的正当利益）。如果你不想使用摄像头，可以直接输入地址。",
      "通知默认关闭，直到你在应用中开启并获得系统同意。只要系统允许应用在后台运行，应用就会每隔 15 秒查询已配对的电脑，并移除已处理事项的通知。如果电脑不支持推送，应用会根据查询结果在手机上显示新问题和审批请求的通知。如果电脑支持推送，手机会向推送中继服务器注册设备令牌，并将令牌交给已配对的电脑。电脑通过中继服务器发送通知：iOS 通知由 Apple 推送通知服务（APNs）投递，Android 通知由 Firebase Cloud Messaging（FCM）投递。FCM 会使用安装标识符。中继服务器使用设备令牌投递通知，随后丢弃令牌。如果你选择在通知中显示问题详情，电脑会为你的手机加密这些详情。中继服务器只能看到详情的密文，无法读取问题文本。锁屏上显示哪些内容由你的系统设置决定。作为反馈的振动和提示音都在手机本地产生。",
      "你可以从 Apple 的 App Store 或 Google Play 获取这个应用。下载时在那里产生的数据（账号、购买、安装）由 Apple 或 Google 作为独立的负责方，按其各自的隐私政策处理。如果你在系统设置中选择与开发者共享崩溃报告，应用商店可能会把这些报告提供给我们。",
      "“在这部手机上取消配对”会删除手机上的配对信息；桌面应用设置中的“取消配对”会让它在电脑上失效。卸载应用时，系统会删除应用的数据；在 iOS 上，钥匙串中的条目可能在卸载后仍然保留，因此请先取消配对。",
    ],
    rightsTitle: "你的权利",
    rightsText:
      "你有权要求访问、更正、删除、限制处理、数据可携以及提出反对。你也可以向数据保护监管机构投诉。任何请求只需发送电子邮件到上方地址。",
    imprint: "出版者信息",
    updated: "最后更新：2026 年 11 月",
  },
  faq: {
    title: "常见问题",
    items: [
      {
        q: "除了我的编程 CLI，Gitoodo 还额外做了什么？",
        a: "智能体之外的一切：Gitoodo 为就绪的 issue 启动它，顾及依赖和版本计划，给每个 issue 一个独立的 worktree，把提问汇总成卡片，重启卡住的运行，并在要求的检查和评审通过后合并。issue、拉取请求和结果都留在你的代码平台里。",
      },
      {
        q: "Gitoodo 要花多少钱？",
        a: "应用本身免费：它采用 MIT 许可证，本页介绍的所有功能都包含在内。worker 用的是你编程智能体本来就有的使用权限；支持 Gitoodo 全凭自愿。",
      },
      {
        q: "我需要什么订阅？需要 API 密钥吗？",
        a: "没有特定要求：Gitoodo 用你已有的登录启动智能体的命令行，无论是订阅、配置在智能体登录里的 API 密钥，还是通过 OpenCode 或 Pi 运行的本地模型。Gitoodo 本身从不索要 API 密钥。引导设置会事先检查智能体是否已安装并登录。",
      },
      {
        q: "worker 会用掉我多少智能体额度？",
        a: "和你自己启动的任何会话一样多，因为它们用的是同一份使用权限。默认最多同时运行两个 worker。对 Claude Code、Codex 和使用 Google 登录的 Gemini CLI，额度用到 90 % 后 Gitoodo 不再启动新的 worker，正在运行的会继续。使用 API 密钥的智能体可以设置每月预算。这些都可以在设置里调整。",
      },
      {
        q: "我可以使用哪些编程智能体？",
        a: "Claude Code、Codex、Gemini CLI、OpenCode、Pi，以及任何支持 ACP 的智能体；通过 OpenCode 和 Pi 还能使用本地模型。除 Pi 外，都能驱动编排器聊天。你在设置里为每个步骤选择智能体和模型。",
      },
      {
        q: "自动合并安全吗？谁来检查代码？",
        a: "合并条件由你的仓库决定：Gitoodo 会等待要求的检查和评审。没有 CI 时，Gitoodo 默认等待三分钟后合并，所以请先配置 CI。你可以暂缓或否决任何拉取请求，也可以暂停单个仓库或全部。你不信任的人提交的 issue，只有经你批准后才会启动 worker。如果某个 issue 卡住，比如遇到合并冲突，Resolver 会先尝试解决，不行的话再作为问题交给你；其他 issue 继续进行。",
      },
      {
        q: "worker 能在我的电脑上做什么？",
        a: "默认情况下 worker 运行时不弹权限确认，因为没人守在旁边回答；相应地，只有你信任的人写的内容才会到达它。对风险更高的仓库，例如公开仓库，可以打开“带权限检查的工作进程”：这时智能体自身的权限检查和沙盒就会生效。OpenCode 和 Pi 的 worker 只在不带权限检查的仓库中运行。",
      },
      {
        q: "我自己启动的智能体也能用吗？",
        a: "可以。把技能里的说明复制到仓库的说明文件中，例如 `AGENTS.md`。这样该智能体也会按提问格式提问，Gitoodo 会把它的问题显示为卡片。技能和提问格式的链接在页面底部。",
      },
      {
        q: "每个 issue 都得我自己写吗？",
        a: "不用。你可以自己在代码平台或仓库视图中编写 issue，也可以在聊天里描述想做的东西：它会把每个 issue 单独用一张卡片提议，你点击“应用”后即创建。无论哪种方式，issue 一旦就绪，就会有智能体接手。智能体也可以为途中发现的工作提议后续 issue，这些 issue 同样直接进入队列；如果你为该仓库开启了审批，它们会等待你的批准。",
      },
      {
        q: "Gitoodo 和我的智能体在哪里运行？",
        a: "Gitoodo 在你自己的电脑上启动智能体；背后的模型是在本地运行还是在服务商那里，取决于智能体的登录方式。状态保存在你的代码平台里，你不需要 Gitoodo 账号，令牌保存在系统钥匙串中。应用会向我们在欧盟的自有服务器发送匿名使用统计：默认开启，无 Cookie，绝不包含仓库名称、内容或令牌，并可随时关闭。",
      },
      {
        q: "如果 Gitoodo 不在了，我的工作会怎样？",
        a: "一切照旧。issue、标签、拉取请求和代码都在你的代码平台和 Git 仓库里，而不在 Gitoodo 中；应用每次启动都从那里读取状态。源代码采用 MIT 许可证，也没有可能被关闭的账号。",
      },
      {
        q: "支持哪些代码平台？",
        a: "Forgejo、Gitea、GitHub 和 GitLab，也支持自托管，可同时使用多个账号。",
      },
      {
        q: "Gitoodo 能在哪些系统上运行？",
        a: "macOS（Apple 芯片）和 Windows 10/11。不支持 Intel 芯片的 Mac。目前还没有 Linux 版应用。不过 Linux 电脑可以通过 SSH 作为 worker 加入，也可以作为无界面的服务器运行编排器，通过命令行配置；两者都需要自行构建 `gitoodo`。应用提供六种语言，阿拉伯语从右到左显示，支持浅色和深色，全程可用键盘操作。",
      },
      {
        q: "Gitoodo 在 App Store 或 Microsoft Store 上架了吗？",
        a: "还没有。商店版本已在准备，但受商店沙盒限制，它只能回答问题和显示等你处理的事项：启动智能体和合并只能通过本页面的下载版本完成。",
      },
    ],
  },
  final: {
    title: "把下一个 issue 交给 Gitoodo。",
    sub: "免费开源，适用于 macOS（Apple 芯片）和 Windows 10/11。issue、拉取请求和代码都留在你的代码平台里。",
    version: "版本 {version}",
    installLabel: "面向开发者：自行构建",
    installNote:
      "你需要 Git、Rust（stable）、Node.js（LTS）以及你系统对应的 Tauri 2 依赖。在 Windows 上，请在 Git Bash 里运行 `bash` 那一行。构建好的应用位于 `target/release/bundle/`。",
    installLink: "完整构建说明",
  },
  soon: {
    nav: "获取通知",
    badge: "即将推出",
    title: "首个版本即将发布。",
    text: "Gitoodo 尚未发布。适用于 macOS 和 Windows 的首个版本正在收尾，源代码将随之以 MIT 许可证公开。留下你的邮箱地址，发布时我们会给你发一封邮件。",
    notify: "发布时通知我",
    message: "Gitoodo 发布时请通知我。",
    note: "即将推出 · 免费 · 首个版本起开源（MIT）· macOS（Apple 芯片）和 Windows 10/11",
  },
  languageHint: {
    text: "本页面也有简体中文版。",
    dismiss: "关闭提示",
  },
  footer: {
    tagline: "编码智能体的编排器，通过你代码平台上的 issue 和拉取请求来驱动。",
    product: "产品",
    docs: "文档",
    community: "社区",
    legal: "法律信息",
    changelog: "更新日志",
    issues: "报告问题",
    discussions: "讨论",
    guide: "使用文档",
    spec: "提问格式",
    skill: "智能体技能",
    imprint: "法律声明",
    privacy: "隐私",
    contact: "联系",
    license: "MIT 许可证",
    trademarks:
      "GitHub、GitLab、Forgejo 和 Gitea 及其标志均为其各自所有者的商标，仅用于说明 Gitoodo 支持哪些代码托管平台，并不表示任何认可。Forgejo 标志：Caesar Schinas，{license}。",
    language: "语言",
    support: "支持我们",
  },
};
