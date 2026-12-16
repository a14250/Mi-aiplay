<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-banner-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-banner-light.svg">
  <img alt="CozyTing (窝爱听) — Open-Source Pure-LAN MiPlay Multi-Room Audio Casting for Xiaomi and XiaoAi Speakers" src="docs/assets/hero-banner-light.svg" width="100%">
</picture>

# CozyTing (窝爱听)

**Come home. Fill every room with your music.**

<sub>Open-source third-party MiPlay pure-LAN audio casting app: stream only your chosen music app from any Android phone to up to 63 synced Xiaomi / XiaoAi speakers</sub>

<p>
  <a href="README.md">简体中文</a> · <strong>English</strong> · <a href="README_JA.md">日本語</a> ·
  <a href="https://cozyting.pages.dev/en/">Website (CF)</a> ·
  <a href="https://jasirvoriya.github.io/cozyting/en/">Website (GitHub)</a> ·
  <a href="https://jasirvoriya.github.io/cozyting/en/#video">Video Demo</a> ·
  <a href="https://cozyting.pages.dev/v1/download/latest">Download Latest APK</a> ·
  <a href="https://github.com/JasirVoriya/cozyting/releases">GitHub Releases</a> ·
  <a href="https://github.com/JasirVoriya/cozyting/issues">Issues</a> ·
  <a href="https://jasirvoriya.github.io/cozyting/en/architecture.html">Interactive Architecture</a> ·
  <a href="docs/COMPATIBILITY.md">Compatibility Matrix</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#support-cozyting">Sponsor</a>
</p>

<p>
  <a href="https://github.com/JasirVoriya/cozyting/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/JasirVoriya/cozyting/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/JasirVoriya/cozyting/actions/workflows/pages.yml"><img alt="GitHub Pages" src="https://github.com/JasirVoriya/cozyting/actions/workflows/pages.yml/badge.svg"></a>
  <a href="https://github.com/JasirVoriya/cozyting/releases"><img alt="Download Releases" src="https://img.shields.io/badge/Download-Latest%20APK-E56D48?style=flat-square&logo=github&logoColor=white"></a>
  <a href="https://jasirvoriya.github.io/cozyting/en/#sponsor"><img alt="Sponsor CozyTing" src="https://img.shields.io/badge/Sponsor-Support%20CozyTing-E56D48?style=flat-square&logo=githubsponsors&logoColor=white"></a>
  <a href="LICENSE"><img alt="License: AGPL-3.0-only" src="https://img.shields.io/badge/License-AGPL--3.0--only-1F2430?style=flat-square&logo=gnu&logoColor=white"></a>
  <img alt="Android 10+ (API 29-36)" src="https://img.shields.io/badge/Android-10%2B%20(API%2029--36)-3DDC84?style=flat-square&logo=android&logoColor=white">
  <img alt="macOS 14.2+ Native Client (Process Tap)" src="https://img.shields.io/badge/macOS-14.2%2B%20Process%20Tap-0A84FF?style=flat-square&logo=apple&logoColor=white">
  <img alt="iOS FFI Ready · SwiftUI Planned" src="https://img.shields.io/badge/iOS-Core%20Ready%20%C2%B7%20SwiftUI%20Planned-1F2430?style=flat-square&logo=apple&logoColor=white">
  <img alt="Pure LAN · Zero Cloud" src="https://img.shields.io/badge/Network-Pure%20LAN%20%C2%B7%20Zero%20Cloud-0EA5E9?style=flat-square">
  <img alt="Multi-Room Up to 63 Speakers" src="https://img.shields.io/badge/Multi--Room-Up%20to%2063%20Speakers-10B981?style=flat-square">
</p>

</div>

> **⚑ This repository is a personal fork**
>
> It is a derivative of [JasirVoriya/cozyting](https://github.com/JasirVoriya/cozyting) (upstream author: JasirVoriya), branched at `2536a48`,
> licensed under **AGPL-3.0-only** (unchanged).
>
> - **Android app**: stable, upstream features kept and extended
> - **Windows desktop app** (new `desktop/`): **BETA** — many bugs, not recommended as a daily driver
> - **Known gap**: left/right stereo channel separation is not working yet (silently falls back to full mix)
>
> Maintainer: a14250. Full change list: [`FORK_NOTICE.md`](FORK_NOTICE.md). Chinese README: [`README.md`](README.md).

> **What is CozyTing (窝爱听)?**
> **CozyTing** is a free, open-source third-party **MiPlay LAN audio casting app** for **Android 10+** and **macOS 14.2+** (native menu bar client using Core Audio Process Tap—no virtual audio driver required; iOS SwiftUI client planned on the same shared Rust core). It lets **any Android phone—Samsung, Pixel, OnePlus, OPPO, vivo, Huawei, or Xiaomi—and macOS 14.2+ Macs** cast audio directly from a single chosen music or podcast app (Spotify, Apple Music, NetEase Cloud Music, QQ Music, Pocket Casts, etc.) to one or multiple **Xiaomi / XiaoAi Wi-Fi speakers** (up to 63 synchronized speakers) over your local Wi-Fi network, with **zero cloud servers, zero Xiaomi account login, and no root required**.
>
> *(Honest verification boundary: macOS 14.2+ M1–M9 offline builds, unit tests, and DMG packaging pass; live TCC audio-capture consent, 5-source DRM matrix, and physical multi-speaker listening await interactive desktop verification in [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md).)*
>
> 🏠 **Why "CozyTing" (窝爱听)?** After a long day, you step into your warm home, switch on a soft lamp, and just want your favorite music filling the room—free from phone-brand lock-in and uninterrupted by work voice notes or alerts. That quiet evening ritual inspired both our name and warm-lit house icon.
>
> 📦 **Download**: Prefer the **[CDN direct APK link](https://cozyting.pages.dev/v1/download/latest)**; you can also grab the Android APK and cross-platform `cozyting-cli` binaries from **[GitHub Releases](https://github.com/JasirVoriya/cozyting/releases)**.
> 📑 **Jump to**: [CozyTing in 1 Minute](#-cozyting-in-1-minute) · [Problems Solved](#1-what-problems-does-cozyting-solve) · [Key Features](#2-key-features) · [App UI Showcase](#3-app-ui-showcase-dark--light-dual-theme) · [3-Step Quick Start](#4-quick-start-for-users-3-steps) · [FAQ](#5-frequently-asked-questions-faq) · [Technical Architecture & Developer Guide](#6-technical-architecture--core-design)

---

## 🎬 CozyTing in 1 Minute

<div align="center">
  <a href="https://jasirvoriya.github.io/cozyting/en/#video" title="Watch CozyTing in 1 Minute on the product website">
    <img src="docs/assets/video/cozyting-promo-en-poster.jpg" alt="CozyTing in 1 Minute video thumbnail demonstrating single-app audio isolation, up to 63 synchronized Xiaomi / XiaoAi speakers, 4-tier live latency switching, and Android 13+ root-free capture" width="100%">
  </a>
  <p>
    <a href="https://jasirvoriya.github.io/cozyting/en/#video"><strong>▶ Watch on the Product Website</strong></a> ·
    <a href="https://jasirvoriya.github.io/cozyting/assets/video/cozyting-promo-en.mp4">Direct MP4 (1280×720)</a>
  </p>
</div>

> Narration-free walkthrough highlighting **single-app audio isolation**, **up to 63-speaker multi-room sync**, **4-tier live latency switching**, **Quick Settings & notification floating control panel**, and **Android 13+ root-free seamless capture**. *(UI scenes are rendered demos using placeholder device names and RFC 5737 addresses.)*

---

## 1. What Problems Does CozyTing Solve?

When you get home and just want to unwind with music playing through your Xiaomi or XiaoAi speakers, everyday friction gets in the way:

1. **Brand Lock-In**: Xiaomi's built-in MiPlay ("小米妙播") casting is locked to select Xiaomi / Redmi phones—non-Xiaomi Android users are left out.
2. **Bluetooth Limitations**: Bluetooth usually pairs with only one speaker, drops out when you walk into another room, compresses audio, and cannot keep multi-room speakers in sync.
3. **Mood-Breaking Audio Leaks**: Bluetooth and full-system screen mirroring broadcast everything—work voice messages, short-form videos, game effects, and notification chimes—straight to your living-room speakers.
4. **High Latency & Interrupted Music**: Standard Wi-Fi casting lags on track skips, and opening a video while relaxing on the couch immediately pauses the music playing in your room.

### Comparison: CozyTing vs. DLNA / AirPlay Bridges, Bluetooth, Stock MiPlay & Screen Mirroring

| Capability | **CozyTing (窝爱听)** | DLNA / AirPlay Bridges & Cloud Relays | Bluetooth | Stock Xiaomi MiPlay | System Screen Mirroring |
| --- | --- | --- | --- | --- | --- |
| **Phone Brand Support** | ✅ **Any Android 10+ phone** (iOS planned) | ✅ Any phone | ✅ Any phone | ❌ Select Xiaomi / Redmi only | ✅ Any phone |
| **NAS / Server Required** | ✅ **Zero NAS / Docker / PC**—standalone APK | ⚠️ Most bridges need an always-on NAS/server; mobile relays rely on background keep-alive | ✅ None | ✅ None | ✅ None |
| **Multi-Room Synchronized Speakers** | ✅ **Up to 63 speakers in ms sync**, live add/remove | ⚠️ Mostly single-speaker push or extra hub setup | ❌ Usually 1 speaker | ✅ Multiple MiPlay speakers | ❌ Single target / high lag |
| **Strict Per-App Audio Isolation** | ✅ **Only your chosen music app**—works even without a DLNA button | ⚠️ Limited to apps with built-in DLNA / AirPlay casting | ❌ Broadcasts all phone audio | ✅ App-level routing | ❌ Broadcasts all audio & video |
| **Watch Videos Without Pausing Speaker** | ✅ **Dual-zone AudioFocus isolation** (Android 13+ Seamless Mode) | ✅ Independent when pushing media URLs | ❌ Videos steal audio focus | ⚠️ ROM-dependent | ❌ Cannot isolate |
| **Range & Audio Quality** | ✅ **Full home Wi-Fi coverage** (48kHz 256kbps AAC) | ✅ Wi-Fi (often HTTP proxy or cloud-dispatched URL) | ❌ Short range, lossy codecs | ✅ Local Wi-Fi | ⚠️ Heavy overhead, recording dot |
| **Quick Control Without Leaving Your App** | ✅ **Quick Settings Tile & Notification tap → frosted floating panel + hardware volume keys** | ⚠️ Must switch back to bridge app or web UI | ⚠️ System Bluetooth menu only; no per-speaker control | ✅ System Control Center card | ⚠️ Must open system cast menu |
| **Live Latency Switching** | ✅ **4 presets (150ms–1000ms) + custom `ms` hot-switch** | ❌ Fixed | ❌ Fixed | ❌ Fixed | ❌ Fixed |
| **Privacy, Account & License** | ✅ **Pure-LAN native MiPlay, zero Xiaomi account/cloud, AGPL-3.0** | ❌ Most require Xiaomi account login / Xiaomi Cloud API | ✅ Local (proprietary) | ❌ Tied to Xiaomi ecosystem | ⚠️ Vendor-dependent |

---

## 2. Key Features

### 1. Works on Any Android 10+ Phone — 100% Pure LAN, Zero Cloud
- Automatically discovers MiPlay-capable Xiaomi / XiaoAi speakers on your local Wi-Fi network without a Xiaomi account or any cloud relay.
- Filters out non-MiPlay LAN noise by default and displays clean speaker names alongside their configured room names.

### 2. Stream Only Your Selected Music App (Zero Accidental Leaks)
- Captures audio strictly from the single music or podcast app you choose—chat voice messages, incoming notifications, and short-form video feeds stay off your living-room speakers.
- Built-in silence-gap protection prevents brief dual playback on phone and speaker between tracks.

### 3. Seamless Wireless Debugging Mode (Android 13+) — No Root, No PC, No Shizuku
- **Standard Mode** works out of the box on Android 10+ with zero setup.
- On **Android 13+**, CozyTing's built-in **4-step wireless debugging pairing wizard** connects locally via a one-time 6-digit pairing code (no root, no computer, no external Shizuku app required) to unlock:
  - **No recurring projection popups** and no persistent system "casting screen" indicator;
  - **True per-app local mute**: mutes only the music app being cast while other apps continue playing normally through your phone's speaker;
  - **Dual-zone AudioFocus isolation**: scroll TikTok/YouTube or listen to voice messages on your phone without pausing the music playing on your speakers.

### 4. Multi-Room Millisecond Sync for Up to 63 Speakers
- Check multiple speakers at once for synchronized whole-home playback, each with its own **independent volume slider**, room badge, and live inline latency readout (`ms`).
- Add or remove speakers on the fly while music keeps playing uninterrupted.

### 5. Quick Settings Tile & Notification Floating Panel — Native-Like Instant Control
- **System Quick Settings Tile (Android 10–16)**: Add CozyTing to your Quick Settings shade. **Tap the tile** to collapse the shade and pop up a translucent frosted floating control panel right over your current app (system window blur on Android 12+); **long-press the tile** to jump straight to the full app home screen (one-tap system add prompt on Android 13+, 3-step guide on Android 10–12).
- **Notification Direct Entry · Zero Context Switch**: While casting, tap the ongoing notification body or the *Speakers & Volume* action to open the exact same floating panel. Runs in an isolated transparent task (excluded from Recents); tap outside or press Back to dismiss and stay right in the app you were using.
- **Full Daily Controls + Hardware Volume Keys**: Includes compact Now Playing controls, live multi-speaker add/remove, per-speaker volume sliders, and one-tap **Restore Last** speaker group. Whenever the main screen or floating panel is open, press your phone's **hardware Volume `+/-` keys** to adjust cast master volume directly (no system volume HUD, with high-volume safety confirmation).

### 6. 4-Tier Live Latency Switching Without Reconnecting
- Tap the top-bar latency pill to switch buffer targets mid-stream—no disconnect or rebuffering required (plus custom `ms` in Settings):
  - **Standard (5GHz 800ms / 2.4GHz 1000ms)**: Maximum jitter resilience for multi-room and through-wall Wi-Fi listening;
  - **Balanced (400ms)**: Smooth daily multi-speaker default with ~2× faster track-skip response;
  - **Low Latency (250ms)**: Snappy skip & scrub responsiveness for strong 5GHz single-speaker rooms;
  - **Ultra-Low (150ms)**: Experimental minimal-buffer mode for same-room 5GHz single-speaker setups.

### 7. Favorite Audio Sources, Auto-Detect & Modern Dual-Theme UI
- Curate and drag-reorder your favorite music/podcast apps with per-app **Auto-Detect** toggles so playback switches smoothly when you open your favorite player.
- Album-art ambient backdrop, Dark / Light / Follow-System themes, quick launch back into the active music app, and transparent SHA-256 + signature-verified in-app updates (can be turned off with one tap for 100% zero outbound traffic).

---

## 3. App UI Showcase (Dark / Light Dual Theme)

> Rendered directly from the real Android View hierarchy via JVM native Skia with anonymized demo tracks and RFC 5737 mock LAN addresses (`192.0.2.x`).

![CozyTing main screen showing multi-room synchronized casting in dark and light themes with album backdrop, room names, inline latency ms, and individual speaker volume sliders](docs/assets/screenshots/en/01-main-casting-dark-vs-light.png)

![CozyTing frosted floating Quick Cast panel launched from Quick Settings tile or notification in dark and light themes, showing compact Now Playing, speaker selection, independent volume bars, and top-right open-app button](docs/assets/screenshots/en/09-quick-panel-dark-vs-light.png)

> 📸 **Full App + Instant Floating Panel**: Pull down Quick Settings or tap the casting notification to control speakers over any app without switching away. **[▶ Watch the 24-second Quick Panel Spotlight Video](https://jasirvoriya.github.io/cozyting/en/#quick-panel-video)** · Visit the **[Product Website · Full UI Gallery (9 Dark & Light Dual-Theme Screenshots)](https://jasirvoriya.github.io/cozyting/en/#screenshots)**.

---

## 4. Quick Start for Users (3 Steps)

1. **Install the Android APK**
   - Requires **Android 10 (API 29) or higher** (`arm64-v8a`).
   - Prefer the **[CDN direct APK link](https://cozyting.pages.dev/v1/download/latest)**, or download `cozyting-*-arm64-v8a.apk` from **[GitHub Releases (cozyting)](https://github.com/JasirVoriya/cozyting/releases)**.
2. **Connect to the Same Home Wi-Fi**
   - Make sure your phone and Xiaomi / XiaoAi speakers are on the same local Wi-Fi network. CozyTing discovers compatible speakers automatically.
3. **Pick Your Music App & Speakers**
   - Choose your music app (or start playing and let Auto-Detect pick it up), check one or more speakers, and enjoy synchronized playback.
   - **Standard vs. Seamless Mode**: Standard Mode works out of the box on Android 10+. On Android 13+, open *Settings → Capture Engine → Seamless Mode (Wireless Debugging)* and follow the 4-step on-device wizard to eliminate capture popups and enable true per-app mute + dual-zone AudioFocus isolation.
   - **💡 Everyday Tip (Recommended)**: Tap the compact *Add to Quick Settings* card at the bottom of the home screen (or in *Settings → Quick Settings Tile*; one-tap confirmation on Android 13+). Anytime you want to switch speakers or adjust volume, just pull down and tap the tile—or tap the casting notification—to pop up the floating control panel without leaving your current app.

---

## 5. Frequently Asked Questions (FAQ)

### Can non-Xiaomi phones (Samsung, Pixel, OnePlus, OPPO, vivo, Huawei) cast to Xiaomi / XiaoAi speakers with CozyTing?
**Yes.** Any Android 10+ phone on the same Wi-Fi LAN can cast directly to MiPlay-capable Xiaomi / XiaoAi speakers without a Xiaomi account or root. Check tested devices and community reports in the [Compatibility Matrix](docs/COMPATIBILITY.md).

### How does CozyTing compare to DLNA / AirPlay NAS bridges or Xiaomi Cloud API relay apps?
Most open-source workarounds for casting from non-Xiaomi phones to XiaoAi speakers either deploy a **Docker / NAS DLNA & AirPlay bridge** or run a **mobile DLNA relay** that translates commands into **Xiaomi Cloud API** calls—typically requiring Xiaomi account login, relying on apps with a built-in DLNA button, and lacking native multi-speaker sync. **CozyTing** speaks the **native local-LAN MiPlay protocol** directly from your Android phone: **no NAS/Docker server, no Xiaomi account, zero cloud APIs, works with any capturable music/podcast app** (Spotify, Apple Music, NetEase Cloud Music, QQ Music, etc.), and supports **up to 63 synchronized speakers** with live 4-tier latency switching.

### How is CozyTing different from Bluetooth or AirPlay?
Unlike Bluetooth (single speaker, short range, lossy audio, leaks all phone sounds), CozyTing streams **48kHz 256kbps AAC** over your home Wi-Fi to **up to 63 speakers in millisecond sync**, capturing **only the single music app you select**. Think of it as an open-source, pure-LAN AirPlay-style multi-room experience for MiPlay speakers on Android.

### Will watching videos or playing voice messages leak to the speakers or pause the music?
**No audio leaks.** CozyTing strictly isolates your chosen music app. When using **Seamless Mode on Android 13+**, CozyTing also enables **dual-zone AudioFocus isolation** and **true per-app local mute**, so watching videos or playing chat voice notes on your phone will neither leak to the speakers nor pause your speaker playback.

### Does Seamless Mode require root, a PC, or Shizuku?
**No.** CozyTing embeds a lightweight local wireless ADB client. You only pair once on-device using Android's 6-digit Wireless Debugging pairing code—no root, no computer, and no third-party privilege apps required. Standard Mode remains available on all Android 10+ devices with zero setup.

### How can I quickly adjust speaker volume or switch speakers without leaving the app I'm using?
**Pull down Quick Settings or tap the casting notification to open the floating control panel.** Once you add the CozyTing Quick Settings tile (one-tap on Android 13+ from the home screen or Settings), tapping the tile—or tapping the ongoing casting notification / *Speakers & Volume* action—pops up a frosted floating control panel directly over your current app. You can skip tracks, add/remove speakers, tune per-speaker volume, or press your phone's **hardware Volume keys** to control cast master volume, then tap outside to dismiss cleanly without cluttering Recents. Long-press the tile to open the full app.

### Does CozyTing upload audio or require a Xiaomi account?
**Never.** Discovery and audio streaming happen 100% inside your local LAN with zero cloud APIs, zero accounts, and zero telemetry. The only outbound request is a read-only 24-hour check against the public static `update.json` release feed (anonymous HTTPS + `ETag 304`, zero cookies/device parameters, verified via SHA-256 + APK signature), and full LAN casting works seamlessly offline.

### Is iOS / iPhone supported?
**The shared Rust core (`cozyting_core.h` C ABI + `XCFramework` build pipeline) and cross-platform UI design spec are ready; the native SwiftUI + ReplayKit iOS client is planned.** See [docs/IOS_CLIENT_DESIGN.md](docs/IOS_CLIENT_DESIGN.md) for the roadmap.

---
---

> 👇 **Developer & Engineering Deep-Dive**: Architecture, protocol stack, real-time threading model, CLI diagnostics, and build/test commands.

## 6. Technical Architecture & Core Design

### 1. Engineering Foundation

- **Strict Per-App Isolation (Fail-Closed)**: Uses Android `AudioPlaybackCapture` with single-UID allowlisting plus real-time same-user, non-shared-UID, and SHA-256 package signature verification—never silently falling back to full-system capture or microphone input. A 6-beat `PcmProbe` energy lock prevents dual-output glitches during track transitions.
- **Rootless Wireless Debugging `AudioPolicy` Engine (Android 13+)**: Launches an internal `uid=2000` helper via built-in mDNS + SPAKE2/TLS 1.3 wireless ADB over an ephemeral `127.0.0.1` loopback channel authenticated with a one-time 256-bit token, combining single-app `AudioMix` capture with `AudioPolicyFocusListener` dual-zone AudioFocus isolation.
- **63-Speaker Deterministic Rust Sync Engine**: Pure-Rust L1 core (`miplay-core`) built on `std::thread` and bounded `sync_channel` (**zero async runtime**), with monotonic `EPOCH`, UDP 40B `TimerServer` clock master, `OffsetBarrier` 14-AU preroll alignment, runtime `TIME_OFFSET` hot rebasing, and per-sink slow-consumer eviction.
- **Isolated Legacy & Safety Auth Channels**: Strictly separates Legacy (`MD5 + HMAC-SHA1`) and Safety (`OPack + mutual HMAC + chained AES-128-CBC`) TCP `8899` control sessions.
- **Cross-Platform L1 Core + Read-Only CLI**: Shared L1 Rust core (`engine` / `device_catalog` / `update`) across Android (Kotlin + 16KB-aligned JNI `.so`), iOS (`cozyting_core.h` C ABI + `.xcframework` script), and `cozyting-cli inspect` (read-only diagnostics exiting via `TCP shutdown` without sending `CLOSE`).

### 2. Architecture Diagrams & Deep-Dive

> 🧭 **Explore Visual Diagrams, Data Flows & Source Modules**:
> - **Interactive Architecture Explorer**: Open **[https://jasirvoriya.github.io/cozyting/en/architecture.html](https://jasirvoriya.github.io/cozyting/en/architecture.html)** (local file: [`docs/en/architecture.html`](docs/en/architecture.html)) to click any module and trace all **↑ upstream producers** and **↓ downstream consumers**, alongside the 3-layer cross-platform diagram, 4 orthogonal data flows, and single-process real-time threading model.
> - **Full Source Dictionary**: Read **[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)** for complete file-by-file responsibility tables (41 Android files, 24 Rust modules, 19 JVM test suites, and 6-stage lifecycle invariants).

### 3. Repository Structure

```text
cozyting/
├── core/               # [L1 Shared Core] Pure Rust protocol, multi-room sync engine, coordinator (engine), catalog & updater
│   ├── include/        #   [FFI] iOS C11 header (cozyting_core.h) & module.modulemap
│   └── src/            #   24 core modules (including Android JNI ffi.rs & iOS C ABI ffi_c.rs)
├── design/             # [L3 Shared Design] Light/dark tokens.json, 20 vector icons (24x24) & UI_SPEC.md
├── android/            # [L2+L3 Android] Native Kotlin client (:app standard/acceptance) & 3-UID isolation testtones
├── cli/                # [Tooling] Standalone cozyting-cli (discover / read-only inspect / cast & fault-injection debug)
├── scripts/            # [Build Pipeline] Android debug/release, iOS XCFramework & 16KB page-alignment verification
└── docs/               # [Docs & Site] Product website (index.html), architecture explorer (architecture.html), docs & llms.txt
```

---

## 7. Developer Quick Start: CLI · Build · Test

```sh
# 1. Discover LAN speakers or run read-only inspection (exits via TCP shutdown without sending CLOSE)
cargo run --release -p cozyting-cli -- discover
cargo run --release -p cozyting-cli -- inspect <SPEAKER_IP> --auth legacy

# 2. Build Android Debug / Release APK (16KB ELF page-aligned) & iOS XCFramework
./scripts/build-debug.sh
./scripts/build-release.sh
./scripts/build-ios-xcframework.sh

# 3. Run Rust unit tests, C11 header check, and Android JVM unit tests + NewApi Fatal Lint
cargo test --workspace
clang -std=c11 -Wall -Wextra -Werror -fsyntax-only core/include/cozyting_core.h
cd android && ./gradlew --no-daemon test lintStandardDebug
```

---

## 8. Honest Scope, Links & License

- **Known Boundaries**: See [docs/LIMITATIONS.md](docs/LIMITATIONS.md) and [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md). Third-party apps opting out via `allowAudioPlaybackCapture="false"` cannot be bypassed; under standard unprivileged Android permissions, muting a single app without affecting `STREAM_MUSIC` is not supported by public APIs (Seamless Mode on Android 13+ requires real-device ROM verification); OEM background freezing and speaker firmware quirks (e.g., [`docs/LX06_V8_POSTMORTEM.md`](docs/LX06_V8_POSTMORTEM.md)) vary by device.
- **Resources**: [Product Website (CF)](https://cozyting.pages.dev/en/) · [Product Website (GitHub Pages)](https://jasirvoriya.github.io/cozyting/en/) · [Interactive Architecture Explorer](https://jasirvoriya.github.io/cozyting/en/architecture.html) · [LLM Summary (`llms.txt`)](docs/llms.txt) · [Security Policy](SECURITY.md) · [Contributing Guide](CONTRIBUTING.md)
- **License**: Released under **[GNU Affero General Public License v3.0 (AGPL-3.0-only)](LICENSE)**.
- **Non-Affiliation Disclaimer**: Independent third-party open-source implementation for LAN interoperability research. Not affiliated with, authorized by, or endorsed by Xiaomi Corporation.

### Support CozyTing

CozyTing is **100% free, open-source, and pure-LAN**—no paywalls, no accounts, and no locked features. If CozyTing brings your Xiaomi / XiaoAi speakers back to life, starring the repo or buying the author a warm drink is always appreciated (completely optional):

- **Direct Tip QR Codes (WeChat Pay & Alipay)**: [Open Sponsor Card on Website](https://jasirvoriya.github.io/cozyting/en/#sponsor)
- **Alipay Direct**: [Open in Alipay](https://qr.alipay.com/fkx13666yfftru6suyvjk59)

### Contributors

Thank you to everyone contributing code, device compatibility reports, and feedback!

<a href="https://github.com/JasirVoriya/cozyting/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=JasirVoriya/cozyting" alt="CozyTing Contributors" />
</a>
