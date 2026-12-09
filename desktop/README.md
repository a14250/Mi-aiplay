# AirPlay for Windows

把 Windows 的系统声音（WASAPI 回环）投送到同一局域网的米家 / 小爱音箱。
协议实现直接复用 `../core`（与 Android 端同一套 Rust core），桌面端只负责采集、编码和界面。

## 链路

```
WASAPI 回环采集（默认播放设备，f32/16bit，44.1k/48k）
  → 线性重采样到 48kHz / 16bit / 立体声
  → Media Foundation AAC-LC 编码（系统自带 AAC MFT，裸 AU，无 ADTS）
  → cozyting-core：mDNS 发现 → 8899 控制通道 → WFD RTSP → RTP/MPEG-TS → 多箱共享时间线
```

- 采集线程：`src/audio/wasapi.rs`（含 120ms 无数据后按 21.3ms/帧补静音保活）
- 编码：`src/audio/mf.rs`（`CLSID_CMSAACEncMFT`，码率 192k → 128k → 96k 逐档回退）
- 会话宿主：`src/cast.rs`（建连、喂 AU、轮询统计、音量命令）
- 界面：`src/app.rs`（egui，中文字体从 `C:\Windows\Fonts` 加载）
- 日志：`%APPDATA%\AirPlay\airplay.log`

## 与 Android 端的差异（诚实说明）

| 能力 | Android | Windows |
| --- | --- | --- |
| 采集源 | MediaProjection / 无线调试 Shell | WASAPI 回环（默认播放设备） |
| 编码 | MediaCodec AAC | Media Foundation AAC MFT |
| 手机同出（边投边放本机） | 有（LocalMonitorOutput 闭环对齐） | 不需要：回环采集不接管本机播放 |
| 立体声双箱 | SET_CHANNEL | SET_CHANNEL（同一路径） |
| 音量 | 写系统媒体音量 | 写音箱自身音量（SET_VOLUME） |
| 延迟 | 实测封装延迟 | 同 core 计算（`latency_e2e_est_ms`） |

## 交叉编译（在 Linux 上出 Windows exe）

```bash
rustup target add x86_64-pc-windows-gnu
# llvm-mingw 提供 x86_64-w64-mingw32-clang / -dlltool，自带 UCRT
export PATH="$HOME/tools/llvm-mingw-20240619-ucrt-ubuntu-20.04-x86_64/bin:$PATH"
./build-windows.sh
```

`desktop/.cargo/config.toml` 里指定了 linker 与 `tools/mingw-libs`（compiler-rt builtins 顶替 `libgcc`，
`libunwind` 顶替 `libgcc_eh`）。产物只依赖系统 DLL（kernel32 / ole32 / mfplat / opengl32 / ws2_32 等），
不需要额外装 VC 运行库。

## 已知边界

- 只在 Linux 上交叉编译、**未在真机 Windows 上跑过**；首次运行请先看日志里的 `WASAPI 回环就绪` 与
  `连接就绪 Nms` 两行。
- 独占模式（exclusive mode）的声卡不走回环；把播放设备切回共享模式即可。
- 立体声组下发失败会软回退为全轨，不影响投送。