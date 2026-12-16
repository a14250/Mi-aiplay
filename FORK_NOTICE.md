# Fork 说明（基于 JasirVoriya/cozyting 的二次开发）

> 本文件配合根目录 `README.md` 顶部的 Fork 声明与 `LICENSE` 使用。

## 上游

- **原作者**：JasirVoriya
- **上游仓库**：https://github.com/JasirVoriya/cozyting
- **上游许可证**：AGPL-3.0-only（GNU Affero General Public License v3.0）
- **分叉基线提交**：`2536a48`（feat(scripts): support optional desktop App Sidecar bridge with CLI fallback (#77)）

## 本 Fork 做了什么

在原项目基础上新增了一个 **Windows 桌面投送端**（`desktop/`），并对协议核心做了少量延迟与稳定性优化。整体继续以 **AGPL-3.0-only** 发布，未更改许可证。

### 新增模块（`desktop/`）

- `desktop/src/main.rs` — 桌面端入口（egui 窗口、Windows 子系统）
- `desktop/src/app.rs` — Apple Design 风格主界面、设备列表、播放控制、歌词与 HUD
- `desktop/src/cast.rs` — 投送会话宿主线程（建连、喂 AU、轮询统计、音量命令、背压缓冲）
- `desktop/src/audio/mod.rs` — 采集 → 重采样 → 编码 → 送 AU 总入口
- `desktop/src/audio/wasapi.rs` — WASAPI 回环采集（系统声音源）+ 静音补帧保活
- `desktop/src/audio/mf.rs` — Media Foundation AAC-LC 编码
- `desktop/src/audio/player.rs` — 本地音乐文件播放器（symphonia 解码）
- `desktop/src/audio/monitor.rs` — 本机同步出声闭环对齐监听
- `desktop/src/audio/probe.rs` — 麦克风互相关声学延迟探针
- `desktop/src/settings.rs` — 本机配置持久化（`%APPDATA%\AirPlay\settings.ini`）
- `desktop/src/logs.rs` — 日志落盘（`%APPDATA%\AirPlay\airplay.log`）
- `desktop/build-windows.sh` — Linux 交叉编译 Windows exe 脚本

### 对 `core/` 的局部修改

- `core/src/session.rs` — 单连接预静音合并（避免 bootstrap 跑两遍）、立体声组声道下发、延迟统计分解
- `core/src/control.rs` / `core/src/engine.rs` / `core/src/ffi.rs` / `core/src/rtsp.rs` — 配套接口与下发路径调整

## 许可证与合规要点

1. 根目录 `LICENSE`（AGPL-3.0-only）原样保留，未删除、未替换。
2. 整个派生作品作为整体以 AGPL-3.0-only 授权给任何获得副本的人，不能闭源或改宽松协议。
3. 本 Fork 的全部新增与修改代码同样以 AGPL-3.0-only 授权。
4. 公开发布时已在本文件、根 README 顶部、`desktop/README.md` 及源文件头部标注修改事实与日期。
5. 二进制（`.exe`）发布时，完整对应源码在本公开仓库可获取，满足 AGPL 的源码提供义务。

## 已知限制

- **左右立体声声道分离未调通**：`core` 侧 `SET_CHANNEL` 声道下发已接好，但双箱左右分离效果不正确，当前软回退全轨播放。
- **Windows 桌面端为 Beta**：交叉编译产出、真机覆盖有限，偶发无声 / 界面状态不同步 / 切源需先停会话等问题仍存在，不建议作为主力工具。
- 投送进行中切换音频源会重建会话，不是无缝热切换。

## 与上游的关系

本 Fork 与上游作者 JasirVoriya 无隶属、授权或认可关系。有价值的修复可向上游提交 PR；不接受不影响本 Fork 独立发布。

维护者：a14250 · 修改日期：2026-12
