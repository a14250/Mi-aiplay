# 更新日志（Changelog）

本文件面向用户与开发者记录主要版本变更，遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 约定。

---

## [Unreleased]

### Removed
- **更新模块整体下线**：删除 `update/` 全部实现（更新检查、APK 下载与校验、更新弹窗、changelog 渲染、HTTP/模型层、`update.json` 配置），主界面更新角标/轻提示条、设置页检查更新与通道开关、关于页版本检查一并移除；`PrefsCastSettingsStore` 里相关偏好（自动检查/通道/跳过版本/横幅关闭/ETag/清单缓存）同步清理。
- **作者与赞助信息下线**：删除 `SponsorDialogController` 与赞助入口、`ENABLE_SPONSOR_ENTRY` 构建开关、关于页发布页外链；依赖原作者反馈网关的「问题反馈」入口一并隐藏（`feedback/` 模块保留但网关地址为空，不再向外部服务器发请求）。
- 关于页改为只读信息页：仅保留版本、许可证（AGPL-3.0）与纯局域网声明。

### Changed
- **应用 ID 改为 `com.airplay.app`**（acceptance 变体 `com.airplay.app.acceptance`），启动器名称与品牌名统一为 `AirPlay`。内部 Kotlin 命名空间仍为 `com.cozyting.app`——Rust `libcozyting_core.so` 的 JNI 符号按 `Java_com_cozyting_app_NativeBridge_*` 静态导出，改包路径需同步改 Rust 符号并重编，故本次仅改对外包名，保证原生库可直接复用。
- **图标重绘为 AirPlay 投送符**：`ic_launcher_foreground` / `ic_launcher_monochrome` 改为「屏幕轮廓（底边中央留缺口）+ 向上三角」，背景改为深夜蓝渐变；几何居中于 108dp 自适应安全区，任意裁切不切主体。

### Added
- **明暗快切按钮与主题过渡**：顶栏新增太阳/月亮快切，换肤以按钮为圆心做 480ms 圆形揭示（`ThemeTransition`，`PathInterpolator(0.22,0,0,1)`，可点击中断；系统动画时长为 0 时完全跳过）。从设置页返回导致的主题变化走同一过渡。
- **投送技术指标条**（主界面 + 悬浮快捷卡）：`AAC-LC 48k` · 实时码率（kbps，由各接收端 `bytes_written` 每秒增量 EMA 平滑）· 端到端延迟（ms，优先 `latency.e2e_est_ms`）。缺失显示「—」，不伪造 0。
- **编码码率可调**：点协议胶囊弹出「音频编码」弹层，可在 128 / 192 / 256 kbps 三档切换（持久化到 `PrefsCastSettingsStore`，下一次开始投送生效）。协议本身由 MiPlay 固定 AAC-LC / 48 kHz / 立体声，弹层内有明确说明。
- **语义色扩展**：`accentGradientStart/End`、`liveSignal(+Soft)`、`metricChipBg/Border/Text`、`ambientGlow`，Android `UiPalette` 与 `design/tokens.json` 同步（tokens 1.2.0）。

### Changed
- `AacEncoder` 支持 `bitrateKbps` 参数（默认 256，范围 96–320），采样率/声道/Profile 保持不变以免破坏 MiPlay 协商。
- `CastService` 新增 `liveBitrateKbps` / `configuredBitrateKbps` 只读快照与 1s 统计采样；停止投送时归零。

---

## [0.9.14] - 2026-12-01

> 正式版（Stable Release）：边缘网关与产品官网同源收敛到 `cozyting.pages.dev`——更新清单、APK 下载与问题反馈不再依赖 `workers.dev`，改善国内可达性；客户端与文档下载链同步切换。纯局域网运行，零云端、零账号、零遥测。

### Changed
- **Cloudflare 边缘统一到 Pages 同源域名**：
  - 官网、`/v1/update.json`、`/v1/download/*`、`/v1/feedback*` 均由 `cozyting.pages.dev` Advanced Mode（`_worker.js` + R2 binding）提供；下线独立 Worker `api.cozyting.workers.dev`（不保留兼容跳转）。
  - Android / Apple 更新与反馈主源改为 `https://cozyting.pages.dev/...`，Apple 更新检查对齐为 Pages → GitHub raw → Releases API；中/英/日 README 与落地页 CDN 直链同步更新。

---

## [0.9.13] - 2026-12-01

> 正式版（Stable Release）：升级 App 内问题反馈——一次反馈对应一包附件（日志 / 截图 / 设备信息），可选最多 3 张截图经边缘网关写入对象存储并由 GitHub Issue Markdown 内嵌展示；Issue 正文仅保留附件包入口，维护者可通过包链接或按 Issue 号反查。纯局域网运行，零云端、零账号、零遥测。

### Added
- **问题反馈可选截图附件（Android & Apple 双端）**：
  - 设置页反馈弹窗支持添加最多 3 张截图（Android 系统选图 / Apple `PhotosPicker`），客户端多档缩边 JPEG 压缩后随提交上报；
  - 截图与日志写入同一反馈包，Issue 正文以 Markdown 内嵌展示图片，便于兼容 / 权限类问题复现。

### Changed
- **反馈附件改为「一反馈一包」边缘存储**：
  - Cloudflare Worker / R2 以 `feedback/<feedback_id>/` 聚合 `meta.json`、可选 `logs.txt` 与 `media/0N.*`，并提供 `GET /v1/feedback/by-issue/:number` 反查；
  - 下线旧的扁平 `feedback-logs/` 路由；Issue 正文精简为附件包链接（不再展示 Feedback ID / 反查 URL）。

---

## [0.9.12] - 2026-11-26

> 正式版（Stable Release）：打磨系统控制中心快捷磁贴与悬浮控制卡交互体验——悬浮卡收窄至单侧 `24dp` 舒展留白、打开主界面圆钮移至卡片右上角防误触并升级为新版 F2 深夜亮灯小屋单色真镂空品牌图标（同步覆盖控制中心磁贴与状态栏通知小图标），新增**长按磁贴直达 App 首页**与**首页底部可关闭「添加到控制中心」轻引导条**。纯局域网运行，零云端、零账号、零遥测。

### Added
- **长按控制中心快捷磁贴直达 App 首页**：
  - `MainActivity` 注册 `android.service.quicksettings.action.QS_TILE_PREFERENCES`，在系统控制中心长按「窝爱听」磁贴时直接进入 App 首页（不再兜底跳转系统应用信息页）；轻点磁贴仍保持收起系统栏并弹出悬浮控制卡。
- **控制中心磁贴状态自动感知与首页轻引导条（三语同步 + `UI_SPEC` 双端对齐）**：
  - `CastTileService` 通过 `onTileAdded` / `onStartListening` / `onTileRemoved` 与 `requestAddTileService` 回调自动维护磁贴添加状态。
  - 首页输出设备卡片下方在「未添加且未关闭」时展示紧凑 Style B 轻引导条（Android 13+ 一键调起系统添加确认，Android 10–12 展示 3 步指引并支持试弹悬浮卡），添加成功或点击 `×` 后自动隐藏不再打扰；设置页「控制中心快捷磁贴」同步展示绿色 `已添加` 状态徽标与长按说明。

### Changed
- **全处单色品牌小图标升级为新版 F2 深夜亮灯小屋（`ic_stat_miplay.xml`）**：
  - 以新版品牌图标（深夜亮灯小屋 + 垂尾小猫 + 节拍音符）为母版重绘 `24dp` 纯白 `evenOdd` 真镂空单色矢量并微调小尺寸笔触，同步替换系统控制中心快捷磁贴、悬浮控制卡跳转圆钮与状态栏常驻通知小图标。
- **悬浮控制卡视觉比例与右上角防误触布局优化**：
  - 悬浮控制卡左右外边距由单侧 `12dp` 放宽至 `24dp`（最大宽 `360dp`、小屏保底 `280dp`），视觉呼吸感更舒展；
  - 将打开主界面圆钮从「输出设备」标题栏（原紧邻刷新按钮）移至悬浮卡片**右上角**，并调整紧凑模式正在播放区的歌名/播控列间距（`marginStart=8dp / marginEnd=34dp`），既贴近专辑封面又为右上角圆钮保留独立安全列，避免长歌名/副标题重叠与误触。

---

## [0.9.11] - 2026-11-25

> 正式版（Stable Release）：新增系统控制中心快捷磁贴与通透磨砂悬浮控制卡（样式 B 紧凑布局、品牌小标直达主界面、柔和进出场动效与物理音量键直控投送总音量），修复多音箱连接生命周期、离散硬件音量档位兼容与手动刷新离线设备滞留问题，并补齐纯静态自愿赞赏支持入口。纯局域网运行，零云端、零账号、零遥测。

### Added
- **系统控制中心快捷磁贴与悬浮控制卡（Android API 29–36 全兼容 + `UI_SPEC` 双端对齐）**：
  - 新增 `CastTileService` 控制中心快捷设置磁贴（复用单色矢量图标 `ic_stat_miplay`），空闲暗显、投送中亮起并实时同步设备数与音量副标题；点击通过 `QuickSettingsTileCompat`（Android 14+ 自动使用 `PendingIntent` 重载，锁屏支持解锁后拉起）收起系统栏并在当前应用上方弹出悬浮控制卡。
  - 新增独立透明悬浮控制卡 `QuickCastPanelActivity`（独立任务栈、不进最近任务、点空白遮罩或返回键即关），采用样式 B 极致紧凑布局与轻透磨砂玻璃视觉（Android 12+ 启用 `FLAG_BLUR_BEHIND` 窗口背景毛玻璃，API 29–30 自动提高不透明度回退），配备柔和协同的弹出/关闭缓动动画：
    - 抽离共享 `NowPlayingCardController`（悬浮卡启用紧凑模式：`70dp` 封面 + `20dp` 音源角标跳转、自适应 2 行歌名/歌手/播控与 `4dp` 可拖进度条）；
    - 复用总音量联动滑块（含高音量二次确认保护）及「输出设备」多选音箱高亮行与行内独立音量滑块、`恢复上次` 快捷胶囊，标题栏右侧紧邻刷新按钮提供窝爱听品牌单色小标圆钮一键进入完整主界面。
  - 投送中前台服务通知正文追加三语点击提示（如 `2 台设备同步播放 · 点击打开控制卡`），新增「设备与音量」操作按钮并将通知正文直达入口切换至悬浮控制卡；设置页「投送与系统权限」新增一键添加磁贴（Android 13+ `requestAddTileService`）与手动添加指引，同步补齐中/英/日三语文案与 `design/UI_SPEC.md` 第 7 节跨端规范。
- **物理音量键快捷控制投送总音量（Android 主界面 & 悬浮控制卡）**：
  - 在主界面与悬浮控制卡前台展示且已选音箱/投送中时，拦截物理音量 `+ / -` 按键直接调节投送总音量（单次 ±`5%`、长按即时预览 + `100ms` 合并防抖提交、不弹出系统音量条，跨安全上限联动高音量二次确认）；切回「本机播放」或离开界面后自动交还系统。
- **全链路自愿赞赏支持入口（纯静态、零支付 SDK、所有功能永久免费开源）**：
  - 在「关于窝爱听」页面、GitHub 仓库（`.github/FUNDING.yml` 与三语 README）及三语产品官网 `#sponsor` 区块新增低干扰自愿赞赏入口，支持手机端一键唤起支付宝及 Android 10+ `MediaStore` 一键保存暖燕麦主题赞赏码至相册。

### Fixed
- **修复 8899 控制连接泄漏与无限重连风暴（L1 Rust 核心，双端同步）**：
  - `ReceiverHandle::shutdown()` 强制关闭 TCP 8899 控制连接并在反向 RTSP / 音频通道握手失败时统一清理套接字；普通目标音量（`> 0`）复用单条 8899 长连接设音量，自动重连新增连续失败 3 次熔断与晚加入 1.5s 冷却间隔，避免并发重连拍打音箱固件。
- **修复分档硬件音量音箱投送被误拦截（L1 Rust 核心，双端同步）**：
  - 强制静音保护（`0`）继续严格校验防误播；普通目标音量（`> 0`）允许离散硬件分档容差（`<= +10`）并记录告警正常推流，不再误拦投送与多音箱扩组。
- **修复手动刷新设备列表时已离线缓存设备滞留展示（L1 Rust 核心 + 跨端规范同步）**：
  - 冷启动与后台扫描继续合并历史缓存防瞬时丢包；用户手动刷新时以本次局域网真实扫描结果为事实来源，自动淘汰未扫到的离线缓存设备（保留活跃投送中设备与自定义命名）。

---

## [0.9.11-rc.4] - 2026-11-25

> 预发版（Pre-release）：新增系统控制中心快捷设置磁贴（Quick Settings Tile）与轻量悬浮控制卡，叠加投送中通知栏直达入口及设置页一键添加引导，实现在任意应用上方随时调整投送音箱与独立/联动音量（API 29–36 兼容）。纯局域网运行，零云端、零账号、零遥测。

### Added
- **系统控制中心快捷磁贴与悬浮控制卡（Android API 29–36 兼容 + `UI_SPEC` 双端对齐）**：
  - 新增 `CastTileService` 快捷设置磁贴（复用单色矢量图标 `ic_stat_miplay`），空闲暗显、投送中亮起并实时同步状态副标题；点击通过 `QuickSettingsTileCompat`（Android 14+ 自动使用 `PendingIntent` 重载，锁屏支持解锁后拉起）收起控制中心并在当前应用上方弹出悬浮控制卡。
  - 新增独立透明悬浮控制卡 `QuickCastPanelActivity`（独立任务栈、不进最近任务、点空白遮罩或返回键即关，Android 12+ 附带系统窗口背景模糊，API 29–30 自动平滑回退），1:1 复刻主界面体验：
    - 抽离共享 `NowPlayingCardController`，与主界面共用正在播放封面（含音源角标跳转）、居中歌名/歌手/切歌播控与 `4dp` 可拖进度条；
    - 复用总音量滑块（联动全部已选音箱 + 高音量二次确认保护）及「输出设备」列表（`本机播放` + 多选音箱高亮行与行内独立音量滑块、`恢复上次` 快捷胶囊、局域网扫描刷新）；
    - 底部保留「打开完整应用 ↗」与「完成」入口，并在设置页「投送与系统权限」新增控制中心磁贴一键添加（Android 13+ `requestAddTileService`）与手动添加引导弹窗。
  - 投送中前台服务通知新增「设备与音量」操作按钮并将通知正文直达入口切换至悬浮控制卡，补齐中/英/日三语文案与 `design/UI_SPEC.md` 第 7 节跨端规范（含 iOS 18+ `ControlWidget` 对齐边界）。

---

## [0.9.11-rc.3] - 2026-11-25

> 预发版（Pre-release）：修复多音箱投送与断线重连场景下可能导致部分小爱音箱（如小爱音箱 Pro `LX06`）控制会话冲突、离线锁死的问题，并修复手动刷新设备列表时已离线缓存设备仍滞留展示的问题（Android / iOS 共享 Rust 核心层同步生效）。纯局域网运行，零云端、零账号、零遥测。

### Fixed
- **修复 8899 控制连接泄漏与无限重连风暴（L1 Rust 核心，双端同步）**：
  - `ReceiverHandle::shutdown()` 新增强制关闭 TCP 8899 控制连接，`ControlSession::runtime_read_loop_until()` 接入退出标志，避免断开或移除音箱后旧 8899 连接残留并继续回复心跳、与新重连并发冲突。
  - 反向 RTSP / 辅助 / 音频通道握手半途超时或失败时，统一发送 `CLOSE` 并关闭全部已建立套接字，不再遗留 40 秒悬挂线程。
  - 普通目标音量（`> 0`）建连与重连不再先开独立 `premute` 8899 短连接（`SetVolume → CLOSE → 300ms → 复连`），改为直接复用单条 8899 长连接在 `PLAY` 就绪后设音量；强制静音保护（`0`）继续保留独立预静音校验红线。
  - 为自动重连引入连续失败 **3 次熔断上限** 与晚加入重试 **1.5s 冷却间隔**，熔断后停止重试并在 UI 呈现错误态，防止反复 `Open`/`CLOSE` 拍打音箱固件。
- **修复手动刷新仍展示已离线缓存设备（L1 Rust 核心 + 跨端 `UI_SPEC` 同步）**：
  - 冷启动与后台自动扫描继续合并历史缓存以防 mDNS 瞬时丢包闪隐；用户**手动点击刷新**时以本次局域网真实扫描结果为事实来源，自动淘汰未扫到的离线历史缓存设备并同步更新本地缓存（保留当前仍在活跃投送中的设备与已确认的自定义设备名/房间名）。

---

## [0.9.11-rc.2] - 2026-11-25

> 预发版（Pre-release）：修复支持离散硬件音量档位的小爱音箱在预设非整档音量时因预调校验过严导致投送失败的问题（Android / iOS 共享 Rust 核心层同步生效）。纯局域网运行，零云端、零账号、零遥测。

### Fixed
- **修复分档音量音箱投送被误拦截（L1 Rust 核心，双端同步）**：
  - 部分 MiPlay 音箱底层采用离散硬件音量档位（如 15/25 档），预设非整档音量（例如 `18`）后音箱虽返回 `SetVolume ACK`，重连查询 `GET_VOLUME` 时仍会回报硬件吸附后的相邻档位（例如 `20`），导致旧版严格相等校验直接拒绝推流并连带阻塞多音箱扩组。
  - 现改为：强制静音场景（`premute == 0`）继续严格要求 `0` 以守住防误播红线；普通目标音量（`premute > 0`）在合理硬件分档容差（`<= +10`）内记录告警并正常继续推流，同时对显著超出目标音量的异常场景仍拒绝推流防炸耳。

---

## [0.9.11-rc.1] - 2026-11-25

> 预发版（Pre-release）：新增全链路自愿赞赏支持入口（纯静态零支付 SDK、零遥测，所有功能永久免费开源），覆盖 Android「关于窝爱听」二级页、三语产品官网与 GitHub 仓库。纯局域网运行，零云端、零账号、零遥测。

### Added
- **应用内「关于窝爱听」自愿赞赏入口（Android + 双端设计规范同步）**：
  - 在「关于窝爱听」主卡片新增低干扰「赞赏支持」入口（绝不主动弹窗打扰），点击弹出 Style B 纯静态赞赏弹窗，支持手机端一键唤起支付宝及本地暖燕麦主题微信赞赏码 / 支付宝收款码展示。
  - 支持通过 Android 10+ 原生 `MediaStore` 一键保存赞赏码至相册（无需额外存储权限），同步补齐中/英/日三语文案并预埋构建开关 `ENABLE_SPONSOR_ENTRY` 与 `design/UI_SPEC.md` iOS 端边界说明。
- **GitHub 仓库与三语产品官网赞赏入口**：
  - 新增 `.github/FUNDING.yml`、三语 `README` 赞赏区块及三语产品官网 `#sponsor` 暖灯卡片区（自动适配浅/深色主题），同步更新 `docs/llms.txt`。

---

## [0.9.10] - 2026-11-25

> 正式版（Stable Release）：补齐重启后的常用状态记忆（总音量/单音箱独立音量与上次音箱组合一键恢复），升级更新弹窗结构化 Markdown 日志渲染、共享 UID 三档分流授权，并显著增强无线调试无感采集切后台时的心跳抗抖动与自动静默恢复能力。纯局域网运行，零云端、零账号、零遥测。

### Added
- **总音量与单音箱独立音量持久化（联动高音量安全保护）**：
  - 记住用户设置的总音量与按设备 ID 维护的单音箱独立音量（保留最近 32 台）；开始投送或扩组加入音箱时保留各自上次独立音量，不再被总音量覆盖。
  - 开启高音量保护时，冷启动恢复音量若高于安全上限将自动钳制回安全上限，避免重启首次开投爆音；关闭保护时原样恢复。
- **上次使用的音箱组合置顶与一键恢复**：
  - 有序持久化上次勾选的可投音箱/多房间组合，冷启动与发现刷新时自动置顶到「本机播放」紧下方；冷启动绝不自动抢投，待机时在「输出设备」标题栏提供「恢复上次 / 恢复上次 · N台」快捷胶囊一键恢复。
- **主界面更新轻提示条 `×` 关闭状态持久化**：
  - 点击横幅右侧 `×` 后按版本号 `tag` 持久化，重启 App 后同版本不再反复弹出（设置按钮角标仍保留），有更新版本发布时自动重新提示。
- **共享 UID 三档分流策略与显式同意弹窗**：
  - 针对与少量非系统组件共享 UID 的音源 App（如部分系统自带音乐/多账号组件），新增显式风险确认弹窗，经用户知情同意后允许按单 UID 投送；高危系统共享 UID 仍严格坚持 Fail-Closed 拒绝，绝不退化为全系统采集。

### Changed
- **更新弹窗日志结构化渲染（L1 Rust + Android + iOS 规范同步）**：
  - L1 Rust `clean_release_notes` 与清单生成脚本保留列表行首缩进，Android 端新增零依赖 `ChangelogMarkdownRenderer` 渲染导语块、三语分组徽标、嵌套缩进与行内富文本，保持 `onMeasure` 硬限高不顶出底部下载按钮。
- **三语公开文档、官网与宣传片品牌叙事同步对齐**：
  - 同步更新中/英/日三语 README、GitHub Pages 与 60 秒宣传片文案，强化「纯局域网、无损单 App 投送小米音箱」的产品定位与 SEO/GEO 结构化摘要。

### Fixed
- **无感采集 Helper 心跳抗抖动、断连自动静默重建与三语报错提示**：
  - 放宽 Helper 心跳看门狗（`6.0s`）与 PCM 写阻塞超时（`4.5s`），并增加控制口瞬时超时重试（最多 3 次），大幅降低切往小红书等重度 App 时因系统短暂限频触发的误断连。
  - 检测到 Helper 意外退出时，保持音箱端连接不断并在 30 秒限频窗口内自动尝试静默重新拉起 Helper 恢复推流；同时为 `ShellAudioFocusPolicyBridge` 回调补充空安全与异常兜底。
  - 修复英文/日文界面下 Helper 心跳断开报错仍显示硬编码中文的问题，并在中/英/日三语报错中直接附带「将系统省电策略设为无限制」排查引导。
- **主界面告警横幅展示交互与捕获错误三语本地化**：
  - 修复告警横幅持久化与手动关闭体验，补齐 `CaptureTargetResolver` 中/英/日三语错误提示。

---

## [0.9.10-rc.2] - 2026-11-25

> 预发版（Pre-release）：重构应用内更新弹窗的更新日志排版与渲染体验，消除原始 Markdown 符号直出并恢复父子层级缩进。纯局域网运行，零云端、零账号、零遥测。

### Changed
- **更新弹窗日志结构化渲染（L1 Rust + Android + iOS 规范同步）**：
  - L1 Rust `clean_release_notes` 与清单生成脚本改为保留列表行首缩进，不再将嵌套子条目压平。
  - Android 端新增零依赖 `ChangelogMarkdownRenderer`：将 `>` 摘要渲染为带语义色条的导语块，`### Added / Changed / Fixed / Removed / Security` 映射为三语语义分组徽标，父级功能点加粗提亮并以左侧细竖线缩进承接子级说明，行内 `**加粗**`、`` `code` `` 与 `[文案](url)` 转为原生富文本（同步兼容历史已压平缩进的清单条目）。
  - 跨多版本日志顶部改用版本胶囊 + 预览徽标 + 右对齐日期排版，滚动区开启垂直边缘渐隐并将限高微调至 `≤ 260dp / 40%` 屏高（保持 `onMeasure` 硬限高不顶出底部按钮），同步更新中/英/日三语文案与 `design/UI_SPEC.md` iOS SwiftUI 对应规范。

---

## [0.9.10-rc.1] - 2026-11-25

> 预发版（Pre-release）：补齐重启 App 后的常用操作记忆，包括总音量与单音箱独立音量（联动高音量安全保护）、上次使用的音箱组合置顶与一键恢复，以及更新提示横幅关闭状态持久化。纯局域网运行，零云端、零账号、零遥测。

### Added
- **总音量与单音箱独立音量持久化（联动高音量安全保护）**：
  - 记住用户设置的总音量与按设备 ID 维护的单音箱独立音量（保留最近 32 台）；开始投送或扩组加入音箱时保留各自上次独立音量，不再被总音量覆盖。
  - 开启高音量保护时，冷启动恢复音量若高于安全上限将自动钳制回安全上限，避免重启首次开投爆音；关闭保护时原样恢复。
- **上次使用的音箱组合置顶与一键恢复**：
  - 有序持久化上次勾选的可投音箱/多房间组合，冷启动与发现刷新时自动置顶到「本机播放」紧下方；冷启动绝不自动抢投，待机时在「输出设备」标题栏提供「恢复上次 / 恢复上次 · N台」快捷胶囊一键恢复（同步补齐中/英/日三语文案与 `design/UI_SPEC.md` 双端规范）。
- **主界面更新轻提示条 `×` 关闭状态持久化**：
  - 点击横幅右侧 `×` 后按版本号 `tag` 持久化，重启 App 后同版本不再反复弹出（设置按钮角标仍保留），有更新版本发布时自动重新提示。

---

## [0.9.9] - 2026-11-25

> 正式版（Stable Release）：新增应用内本地运行日志浏览与一键导出分享，重构设置页「关于与更新」为更符合主流移动端习惯的单入口 + 独立关于二级页，并将更新通道升级为「接收测试版更新」开关。纯局域网运行，零云端、零账号、零遥测。

### Added
- **应用内本地运行日志落盘与结构化浏览/导出（L1 Rust + Android + iOS 规范同步）**：
  - L1 Rust 核心新增异步轮转日志转发模块（`core/src/diag_log.rs`），异步落盘至应用私有目录 `core.log`（256 KB × 2 轮转，封顶 512 KB），同步暴露 Android JNI 与 iOS C ABI。
  - Android 侧新增统一日志入口 `AppLog` / `AppLogStore` 与独立结构化日志浏览页（支持分类筛选、关键词搜索、JSON 折叠高亮、复制、清空及附带诊断头的一键系统分享导出），纯本地沙箱存储、不含音频数据、零自动上传。
- **独立「关于窝爱听 / About CozyTing」二级页与三语同步**：
  - 顶部居中展示小屋小猫品牌头与版本号，下方以统一无框分割线列表平铺「检查更新」「接收测试版更新（Switch 开关）」「版本发布与更新日志」，同步补齐中/英/日三语文案与 `design/UI_SPEC.md` iOS 对齐规范。

### Changed
- **重构设置页「关于与更新」布局与更新提醒策略**：
  - 设置页底部收口为单一清爽入口「关于窝爱听」（有新版本时右侧高亮版本胶囊与蓝点），彻底移除原卡片内嵌套小框、全宽大按钮与高饱和分段条。
  - 冷启动自动检查更新默认常开（保留 24 小时节流、ETag 304 与零遥测，绝不强弹阻塞窗口），移除冗余开关；主界面非阻塞更新轻提示条在投送中同样可见，仅在跳过该版本后永久隐藏。
- **单一公开仓分发与更新清单收拢**：公开源码、Releases、GitHub Pages 与应用内更新清单统一收拢至 `JasirVoriya/cozyting`。

### Fixed
- **无线调试默认配对名称同步品牌名**：将 `AdbCrypto.encodeAndroidPublicKeyLine` 默认 `userHost` 更正为 `cozyting@android`。

---

## [0.9.9-rc.1] - 2026-11-24

> 预发版（Pre-release）：新增应用内本地运行日志落盘、浏览与一键导出分享，并修复无线调试已配对设备默认名称。

### Added
- **应用内本地运行日志落盘与浏览/导出（L1 Rust + Android + iOS 规范同步）**：
  - L1 Rust 核心新增异步轮转日志转发模块（`core/src/diag_log.rs`），在保留原有 `CozyTingCore` Logcat 输出的同时异步落盘至应用私有目录 `core.log`（256 KB × 2 轮转，封顶 512 KB），并同步暴露 Android JNI 与 iOS C ABI（`cozyting_init_log_file` / `cozyting_recent_logs` / `cozyting_clear_logs`）。
  - Android 侧新增统一日志入口 `AppLog` / `AppLogStore`（异步轮转写入 `runtime.log`，封顶 512 KB，并兼容合并 `cast_ops.log`），纯本地沙箱存储、不含音频数据、零自动上传。
  - 设置页「连接与调试」卡片新增直达「**运行日志**」入口及独立浏览页（支持按「全部 / 告警与错误 / 核心协议 / 操作流水」筛选、刷新、复制、清空及附带诊断头的一键系统分享导出），同步补齐中/英/日三语资源与 `design/UI_SPEC.md`。

### Fixed
- **无线调试默认配对名称同步品牌名**：将 `AdbCrypto.encodeAndroidPublicKeyLine` 默认 `userHost` 从 `miplay@android` 更正为 `cozyting@android`（新配对后在系统「无线调试 → 已配对设备」中正确显示）。

---

## [0.9.8] - 2026-11-24

> 正式版（Stable Release）：**窝爱听（CozyTing）**全新品牌名与全新「深夜亮灯小屋 · 垂尾听歌小猫」桌面图标正式发布，全链路同步三语官网、设计规范与 60 秒宣传片。纯局域网运行，零云端、零账号、零遥测。

### Added
- **全新「深夜亮灯小屋与垂尾听歌小猫」App 图标（浅/深双版 + Android 13+ 单色版）**：采用纯扁平绘本几何色块，提供暖燕麦奶油浅色底（`#FDF4E6`）、深夜暖炭深色底（`#1B1F2B`）与 Android 13+ `evenOdd` 真镂空单色主题图标，严格落入 `66dp` 圆形安全区并同步沉淀 iOS `1024px` 浅/深/Tinted 跨端规范至 `design/UI_SPEC.md` 与 `design/tokens.json`。
- **三语 60 秒产品宣传片重构升级**：同步更新中/英/日三语宣传片（极简痛点开场 + 品牌实机定格 + 全新小屋 Logo 动态构建），并发布压缩版 Web 视频与三语封面图至官网。

### Changed
- **全链路品牌正式更名为「窝爱听 / CozyTing」**：规避既有重名风险，中文名统一为「窝爱听」，英文与日文统一为「CozyTing」；Android 包名升级为 `com.cozyting.app`，Rust 核心与命令行工具统一为 `cozyting-core` / `cozyting-cli`，公开分发仓与更新清单迁至 `JasirVoriya/cozyting-releases`（仅底层局域网协议保留 `MiPlay` 标识；从 `0.9.7` 旧包名 `com.miaocast.app` 升级的用户需单独安装新包）。
- **全品牌主色统一为暖珊瑚 `#E56D48`**：同步统一 Android 图标、README 徽章、三语官网、社交预览图（`social-preview.png`）与宣传片视觉主色。

---

## [0.9.7] - 2026-11-24

> 正式版（Stable Release）：**妙投（MiaoCast）**首个完整品牌正式版。支持任意 Android 10+ 手机在纯家庭局域网内将指定单个音乐 App 的声音毫秒级同频投送至最多 63 台小米 / 小爱 Wi-Fi 音箱（AGPL-3.0-only，零云端、零小米账号、零遥测）。

### Added
- **全链路三语原生支持（简体中文 / English / 日本語）**：Android App 全量文案三语对齐并在设置页提供零 AppCompat 依赖的四段式应用内语言切换（跟随系统 / 简体中文 / English / 日本語，Android 13+ 同步系统 `LocaleManager`）；L1 Rust 核心发射结构化更新错误码供各端本地化展示；官网同步上线 `/`、`/en/`、`/ja/` 静态多语言页面、架构浏览器与三语宣传视频。
- **无 Root 无线调试无感采集与双区音频焦点隔离（Android 11+/13+）**：内置 5 步无线调试配对向导，采用无障碍悬浮数字键盘自动识别 6 位配对码（无需悬浮窗权限、无需电脑或 Shizuku，同步保留通知栏长按输入兜底）；Android 13+ 无感模式下自动启用双区音频焦点隔离，手机刷视频不打断音箱播歌（单 App 静音实际表现以真机 ROM 为准）。
- **顶栏 4 档延迟模式快切与运行时热生效**：新增标准 / 均衡（400ms）/ 低延迟（250ms）/ 极速（150ms）与自定义 ms 快捷切换，投送中直接热重锚 `TIME_OFFSET` 即时生效，免断连重连。
- **常用音源长按拖动排序与投送中不断流热切换**：常用音源卡片与快捷胶囊支持长按拖动排序；投送中打开音源管理页不再中断播放，选中新音源后走单 UID + 签名 fail-closed 不断线热切换。
- **高音量保护与跨线二次确认（L1 Rust + Android + iOS 规范同步）**：总音量条与单音箱独立音量条接入 L1 跨线保护策略（默认开启、安全上限默认 `60%`，支持 `30%–90%` 步进 `5%` 调节），仅在从安全区向上跨过上限时弹出 Style B 确认框防误触过吵。
- **应用内只读更新检查与安全安装**：默认每 24 小时向公开仓直链 `raw.githubusercontent.com/JasirVoriya/miaocast-releases/main/update.json` 发起一次只读 HTTPS 检查（可一键关闭实现 100% 零外网请求），支持稳定版 / 预览版通道、跨版本区间更新日志以及强制 SHA-256 + 签名证书双重校验安装。
- **设备房间名同行展示与前台智能刷新**：设备列表支持单行轻量展示「设备名 · 房间名」；切回前台自动触发 30 秒防抖后台扫描（列表无变化时不重建闪烁），并全量升级为明暗双主题 Style B 圆角卡片弹窗。

### Changed
- **品牌与包名正式统一为「妙投 / MiaoCast」**：Android 包名统一为 `com.miaocast.app`（`arm64-v8a` 16KB 页对齐），发布产物与命令行工具统一命名为 `miaocast` / `miaocast-cli`，仅底层局域网协议保留 `MiPlay` 标识（从 `0.9.6` 及更早旧包名升级的用户请单独安装新包）。
- **精简采集引擎、静音说明与常驻通知文案**：收口低频证书重置入口至向导页底部，去除主卡片底部冗余提示，常驻通知正文按单台/多台定长呈现。

### Fixed
- **更新弹窗长日志不再顶掉下载按钮**：`UpdateDialogController` 改用自定义 `MaxHeightScrollView` 在 `onMeasure()` 首轮硬性钳制日志区最大高度（`≤ 230dp` 且 `≤ 屏高 36%`），确保长更新日志下底部下载与操作按钮始终完整可见。
- **设置页交互与状态同步稳定性**：修复设置页/向导页操作后滚动回顶、自定义开关圆点错位以及 `CastService` 与 `MainActivity` 投送路由状态偶发不同步问题；修复无感采集辅助进程非 PTY 启动与回环连接稳定性。

---

## [0.9.7-rc.10] - 2026-11-24

> 预发布版本（Pre-release）：修复长更新日志导致更新弹窗底部下载按钮被顶出屏幕的布局问题，并将应用内更新清单主通道与 GitHub Pages 彻底解耦，纯局域网运行，不含云端账号或遥测上报。

### Fixed
- **更新弹窗长日志不再顶掉下载按钮**：将 `UpdateDialogController` 的日志滚动区由 `onLayoutChange` 延迟改高改为自定义 `MaxHeightScrollView` 在 `onMeasure()` 首轮直接钳制高度（`≤ 230dp` 且 `≤ 屏高 36%`，常显垂直滚动条），确保更新日志较长时「立即下载并安装」「前往浏览器下载」与底部操作行始终完整可见，并补充 Robolectric 布局回归单测。
- **应用内更新清单主通道与 GitHub Pages 彻底解耦**：`UpdateConfig.MANIFEST_PRIMARY_URL` 切换为公开分发仓 `main` 根目录直链 `raw.githubusercontent.com/JasirVoriya/miaocast-releases/main/update.json`（Fastly CDN、`ETag/304`、零 API 限流），发版流水线在镜像 Release 产物完成后串行直推更新清单，彻底消除 GitHub Pages 同 SHA 静默去重与 `on: release` 触发风暴。

---

## [0.9.7-rc.9] - 2026-11-24

> 预发布版本（Pre-release）：面向预览通道用户验证简体中文（`zh-CN`）、英文（`en`）、日文（`ja`）全链路三语支持（Android App 应用内语言切换、L1 结构化更新错误码、三语宣传视频与 `/` / `/en/` / `/ja/` 静态多语言官网），纯局域网运行，不含云端账号或遥测上报。

### Added
- **Android App 三语本地化与应用内语言切换（零 AppCompat 依赖）**：全量用户可见文案抽离至 `values` / `values-en` / `values-ja`（457 键对齐，覆盖主界面、常用音源管理、设置页、5 步无线调试引导、悬浮配对键盘、前台通知与更新弹窗）；设置页新增「显示语言」4 段切换（跟随系统 / 简体中文 / English / 日本語），Android 13+ 同步系统 `LocaleManager`（`locales_config.xml`），API 29–32 通过 `createConfigurationContext` + `LocaleList` 零依赖生效。
- **L1 Rust 结构化多语言更新错误码与跨端规范同步**：`core/src/update.rs` 与 `core/include/miaocast_core.h` 新增向后兼容的结构化 `error_code` / `error_detail` / `notes_is_fallback` 字段供各端按当前语言本地化展示；同步更新 `design/UI_SPEC.md` 三语规范与 iOS `Localizable.xcstrings` 边界；`scripts/ui-preview.sh` 扩展 `--locale zh|en|ja|all --export-docs` 支持三语暗/亮实机视图截图导出。
- **三语宣传视频与静态多路径官网（`/` · `/en/` · `/ja/`）**：`promo/` Remotion 工程实现文案字典化与中/英/日独立字体回退并产出三语 720p MP4 与封面；GitHub Pages 新增 `/en/` 与 `/ja/` 独立静态官网及交互式架构浏览器，补齐双向 `hreflang`、本地化 JSON-LD、`sitemap.xml`、`llms.txt` 与 `README_JA.md`。

---

## [0.9.7-rc.8] - 2026-11-23

> 预发布版本（Pre-release）：面向预览通道用户验证「常用音源管理页不断投热切」与设置页采集引擎文案精简，纯局域网运行，不含云端账号或遥测上报。

### Fixed
- **进入「常用音源与选择」页不再中断当前投送**：移除打开 `AppPickerActivity` 前强制停止投送并切回本机播放的旧逻辑。投送中进入该页增删/排序常用音源、开关「自动识别」或点击当前正在投送的同一 App 均全程不断流；点选新音源返回后改走单 UID + 签名 fail-closed 不断线热切换（热切成功后再更新持久化选中项，若系统限制热切失败回滚原音源则保持界面展示与实际捕获一致并弹出轻提示）。

### Changed
- **设置页采集引擎与静音说明精简**：去除设置页中重复的无线调试「测试连接 / 清除证书」大按钮，保留单行配对状态直达 5 步无线调试配置向导，并将低频「清除本机配对证书」统一收口至向导页底部（附 Style B 二次确认防误触）；同步精简「投送时手机静音」副标题与实时状态文案（无感单 App 静音实际效果仍以真机 ROM 为准）。

---

## [0.9.7-rc.7] - 2026-11-23

> 预发布版本（Pre-release）：面向预览通道用户验证新能力与界面修复，不含云端账号或遥测上报。

### Added
- **高音量保护与跨线二次确认（L1 Rust + Android + iOS 规范同步）**：总音量条与单音箱独立音量条接入 L1 跨线保护策略（默认开启、安全上限默认 `60%`，设置页支持开关与 `30%–90%` 步进 `5%` 调节）；仅在从安全区向上跨过上限时弹出 Style B 确认框防止误触过吵，进入高音量区时轨道与滑块切换为琥珀警告色，安全区内保持纯净细胶囊轨道。
- **应用内只读更新检查与跨版本更新日志**：新增「关于与更新」设置卡与非阻塞首页更新轻提示条，默认每 24 小时向公开静态清单 `update.json` 发起一次只读 HTTPS 检查（可一键关闭实现 100% 零外网请求），支持「稳定版 / 预览版 (RC)」通道切换、跨版本区间更新日志展示及 SHA-256 + 签名证书双重校验安装。
- **无障碍自动无线调试配对与通知栏长按兜底（Android 11+）**：移除悬浮窗权限需求，在 5 步无感采集配置向导中新增无障碍浮动数字键盘与 6 位配对码自动识别，并同步保留通知栏长按输入兜底；全应用弹窗统一升级为明暗双主题 Style B 圆角卡片弹窗。
- **设备房间名同行展示与前台智能刷新**：设备列表标题支持同单行轻量展示「设备名 · 房间名」；切回前台时自动触发 30 秒防抖后台扫描（列表无变化时不重建闪烁），并精简主卡片底部冗余提示。

### Changed
- **品牌与包名统一为「妙投 / MiaoCast」**：Android 包名统一为 `com.miaocast.app`（`arm64-v8a` 16KB 页对齐），发布包与 CLI 工具统一命名为 `miaocast` / `miaocast-cli`，仅底层局域网音频协议保留 `MiPlay` 标识（从旧包名升级的用户需单独安装新包）。

### Fixed
- **设置页与配对向导滚动回顶问题**：复用 `ScrollView` 并在首帧绘制前钳制恢复 `scrollY`，修复下滑后点击高音量保护、采集引擎、捕获范围、更新通道、测试连接或切回前台时自动滚回顶部的问题。
- **设置页自定义开关圆点错位问题**：修复 `switchRow` 与 `compactSwitch` 仅修改 `marginStart` 未触发布局方向重解析导致底色切换而白色圆点卡在原位的问题。
- **投送路由状态同步**：修复 `CastService` 与 `MainActivity` 之间活跃投送路由状态偶发不同步的问题。

---

## [0.9.6] - 2026-11-21

### Added
- **局域网只读 `miName` 解析与三级缓存兜底（L1 Rust + Android + iOS C ABI 同步）**：新增极简只读 TCP 8899 `GET_DEVICE_INFO`（`0x001e` → `0x001f`）`miName` 查询（先明文 legacy、失败回退 SafetyAuth，全程不发 `OPEN`/`CLOSE`/`SET_*`，结束仅 `tcp_shutdown_only`）；`core/src/engine.rs` 新增 `discover_json_with_options` 并同步暴露 JNI `discoverJsonEx` 与 C ABI `miplay_discover_json_ex`，按需并发查名（单台超时 `800ms`），音箱与电视/显示器一视同仁、投送中设备自动跳过。
- **Android 免投屏感音频采集设计方案**：新增 `docs/ANDROID_SHIZUKU_CAPTURE_DESIGN.md`（Shizuku 方案设计，待实现）并更新 README 文档索引。

### Changed
- **输出设备纯名展示与防回退缓存合并**：设备列表标题改为单行纯设备名（移除 ` · {model}` 冗余拼接与房间名后缀，修复电视/显示器等设备名称重复拼接截断问题）；本地设备缓存新增 `name_from_device_info` 来源标记，冷启动直接沿用已缓存 `miName`（仅首次发现/旧缓存或手动刷新时触发查名），单次查询超时自动保留缓存 `miName` 或兜底 mDNS 老名字，升级后首次扫描自动洗净老格式缓存。

---

## [0.9.5] - 2026-11-21

### Added
- **常用音源自由增删与单 App 自动识别策略**：重构「常用音源与选择」页，支持用户自由增删「常用音源」名单（首次默认预填本机已安装的内置音乐/播客 App），并为每个常用 App 提供独立的「自动识别」开关；待机时仅从常用名单中开启自动识别的 App 内匹配正在播放的 `MediaSession`，命中后仍经 `CaptureTargetResolver` 执行严格单 UID + 签名 fail-closed 校验；设置页新增全局总开关（投送中绝不打断，手动切源防旧会话拉回）。
- **Android JVM 本地 UI 截图预览工作流**：新增基于 Robolectric Native Graphics（Skia）的 `UiPreviewRenderTest` 与一键脚本 `scripts/ui-preview.sh`，无需编译 APK 或连接真机即可在十余秒内渲染主界面、常用音源管理页与设置页深/浅双版 PNG。
- **L1 Rust 核心下沉与跨端 FFI 解耦（#7）**：新增 `core/src/engine.rs`（句柄表与多箱并发协调器）与 `core/src/device_catalog.rs`（设备发现分类、默认过滤、历史缓存合并、路由互斥状态机与认证模式解析）；新增面向 iOS Swift 的 C ABI (`core/src/ffi_c.rs`、`core/include/miplay_core.h`、`core/include/module.modulemap`) 与 `scripts/build-ios-xcframework.sh`。
- **原创品牌视觉资产与跨端设计文档**：新增扁平同心音箱原创 Logo（浅/深双色）、Android Adaptive Icon / Android 13+ 单色主题图标 / 通知栏小图标、README 横幅、零依赖 [交互式架构浏览器](docs/architecture.html) 与 iOS 客户端/局域网 AirPlay 2 桥接设计方案。
- **GitHub 开源工程化与双端治理规范**：新增结构化 YAML Issue 表单、PR 模板、CI 自动测试与 16KB 对齐校验、Tag 自动发布 APK + 多平台 `miaocast-cli` 流水线、GitHub Pages 自动部署、Dependabot、`AGENTS.md`（个人 `.local/` 隔离与 Android/iOS 双端同步红线）、`CONTRIBUTING.md`、`SECURITY.md`、`docs/COMPATIBILITY.md` 与 `README_EN.md`。

### Changed
- **正在播放区与顶栏视觉全面打磨**：左侧 `96dp` 稳定圆角封面（`Canvas.clipPath` + `clipToOutline` 双重裁剪）+ 右下角 `26dp` 音源 App 圆形角标（点击直达对应音乐 App）；右侧歌名/歌手/宽间距播控三钮统一沿中轴线与 `96dp` 高度双居中，卡片左/中/右等距 `16dp`；顶栏移除主题快切钮并将设备刷新钮下沉至「输出设备」标题栏右侧，设置图标重绘为标准 6 齿齿轮；锁定 `SeekBar` 细轨道为 `4dp` 垂直居中防止系统拉伸。
- Android `CastService` 移除约 218 行手写 `routeLock` / reconcile 状态机并委托给 L1 Rust `Engine`；`LatencyDisplay` 优先消费核心归一化的 `ui_state` 与 `display_latency_ms`。

---

## [0.9.4] - 2026-11-20

### Added
- **正式开源发布基线**：全仓以 `AGPL-3.0-only` 许可证发布，提供正式签名构建脚本 `scripts/build-release.sh` 与 16KB 对齐验收脚本 `scripts/verify-acceptance-apk.sh`。
- **设备行内延迟展示（#4）**：移除顶部汇总与 IP 尾号，在每台活跃音箱行内原位显示整数 `ms`（连接/采样缺值显示转圈，停止/失败/取消选择时隐藏）。
- **无名非 MiPlay 节点智能过滤（#1）**：mDNS 同 IP 合并优先保留 `_mi-connect` (`apps=[5]`) 节点，默认隐藏未声明 MiPlay 能力的非电视节点，并提供设置内「显示全部发现设备」兜底开关。
- **显式本机静音策略（#2）**：新增 `GLOBAL_STREAM_MUTE`（默认）与 `KEEP_LOCAL_OUTPUT`（保留本机出声）双策略开关，诚实说明 Android 普通权限边界。
- **独立操作日志**：`CastService` 新增 64KB 轮转 `files/cast_ops.log`，避免关键操作事件被 1Hz 统计日志冲刷。

### Fixed
- **切歌间隙短暂双出声（#3）**：`LocalOutputMute` 引入 6 拍有声初始验证锁定（`probeLocked`），锁定后切歌静音不再误判并解除本机静音；外部按键取消静音后不强行循环重静音。
- **多音箱并发投送与停止死锁**：修复 `NativeBridge_stop` 与 `media-clock` 的通道死锁（先释放 `feed` 再停会话并向音箱下发 `CLOSE`）、消除首台建连窗口期丢点击、新增中途加入 `connecting` 占位与断线 `pending` 退避统计连续性。
- **冷启动权限与构建安全（#5）**：修复 API 29–32 冷启动误弹权限框问题；移除构建脚本中的硬编码签名口令并加入防回归契约单测。

---

## [0.9.3] - 2026-11-17

### Added
- **Android 10（API 29）完整兼容层**：新增 `BlurCompat`（API 31+ `RenderEffect` / API 29–30 压暗降级）、`WindowInsetsApplyCompat`、`NotificationPermissionCompat`、`PackageSigningCompat`，并将 `NewApi` Lint 设为 `fatal` 门禁。
- **严格单 App 捕获隔离与验收变体**：`AudioPlaybackCapture` 强制单 UID + 白名单 + 签名校验（fail-closed）；新增独立包名 `acceptance` 变体与 `:testtones` 三 UID 声道隔离验收套件。

---

## [0.9.2] - 2026-11-16

### Fixed
- 修复 `CastService` 构造期过早初始化 `localMute` 导致的 `getApplicationContext()` NPE 崩溃。
