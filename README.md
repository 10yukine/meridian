<p align="center">
  <img src="docs/media/meridian/north-star.svg" alt="Meridian North Star logo" width="112">
</p>

<h1 align="center">Meridian</h1>

<p align="center">
  <strong>Minecraft: Java Edition 26.3 and 26.4.1 on Android, powered by Horizon.</strong><br>
  An unofficial port for Java Edition players who want to play on a phone, with a touch-first launcher, customizable controls, and native Vulkan rendering.
</p>

<p align="center">
  <a href="https://github.com/10yukine/meridian/releases/latest"><img src="https://img.shields.io/github/v/release/10yukine/meridian?label=Download&amp;logo=github&amp;color=7048bd" alt="Download the latest Meridian release"></a>
  <a href="#built-with"><img src="https://img.shields.io/badge/Built_with-Rust-b34724?logo=rust&amp;logoColor=white" alt="Built with Rust"></a>
  <a href="#install-and-play"><img src="https://img.shields.io/badge/Android-8.0%2B_%C2%B7_ARM64-256d42?logo=android&amp;logoColor=white" alt="Android 8.0 or later, ARM64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-LGPL--3.0--or--later-156789" alt="License: LGPL-3.0-or-later"></a>
</p>

<p align="center">
  <a href="https://github.com/10yukine/meridian/releases/latest"><strong>Download</strong></a> ·
  <a href="#what-you-can-do"><strong>Features</strong></a> ·
  <a href="packaging/android/README.md"><strong>Build guide</strong></a> ·
  <a href="CONTRIBUTING.md"><strong>Contributing</strong></a> ·
  <a href="https://github.com/10yukine/Meridian/issues"><strong>Report an issue</strong></a>
</p>

> [!NOTE]
> **On Android:** Download **meridian-release-arm64-v8a.apk** from the [latest release](https://github.com/10yukine/meridian/releases/latest). The same page lists what changed.

<p align="center">
  <img src="docs/media/meridian/gameplay.png" alt="Meridian running on a Galaxy A32, looking up at a jungle cliff with the on-screen joystick and action buttons visible" width="100%"><br>
  <sub>Survival gameplay on a Galaxy A32, captured from an Android development build.</sub>
</p>

## What you can do

- **Play on your phone.** Start a singleplayer world, join a server, or play over LAN with another device on the same Wi-Fi.
- **Pick your version.** Choose Minecraft 26.3 or 26.4.1 when you make a profile. Both come in the same app.
- **Make the controls your own.** Choose a joystick or a D-pad, move and resize buttons, add custom keys, and save separate layouts. You can import Amethyst and Pojav control layouts.
- **Set up on-device.** Download and prepare the required game files on the phone, manage separate profiles, preview skins in 3D, and install compatible Horizon WebAssembly mods.
- **Bring your worlds with you.** Import Java Edition worlds, resource packs, and shaders through Android's file picker. Find compatible packs and shaders through Modrinth, and export saves as ZIP files for backup or transfer.

<details>
<summary>See the touch layout editor</summary>
<br>
<img src="docs/media/meridian/touch-layout-editor.png" alt="Meridian's touch layout editor with a draggable joystick, action buttons, and size and opacity controls" width="100%">
</details>

### Built with

- **Rust and Cargo** for the native launcher and game integration, built on Horizon.
- **Vulkan** for rendering, and the **Android SDK and NDK** for building and packaging the APK.

## Install and play

You'll need an **ARM64 phone running Android 8.0 or later** with Vulkan support, plus your own copy of **Minecraft: Java Edition**. Meridian has been tested on the Galaxy A14 5G and Galaxy A32.

1. Download and install **meridian-release-arm64-v8a.apk** from the [latest release](https://github.com/10yukine/meridian/releases/latest).
2. Sign in with the Microsoft account that owns Minecraft: Java Edition. Meridian's app registration is allowlisted by Mojang for Minecraft API access.
3. Select **Play** in the launcher. On first run, Meridian downloads and prepares the game files from Mojang. These files are not part of the APK.

This branch holds the launcher and the 26.3 engine. The 26.4.1 engine in the same APK is built from the [`minecraft-26.4.1`](https://github.com/10yukine/meridian/tree/minecraft-26.4.1) branch.

Building from a fresh checkout? The [Android build guide](packaging/android/README.md) lists the required tools and walks through building and testing an APK.

**Current focus:** Android launcher polish, touch controls, and on-device testing. Meridian uses Horizon's mod system, so don't assume a desktop Java mod or shader will work unchanged.

## Credits and license

[Yukine](https://github.com/10yukine) maintains Meridian and works on the Android port, including the launcher, touch controls, APK packaging, and pack and shader support. The game engine comes from [Horizon](https://playhorizon.dev/), created by Ludovic Marie and the Horizon team. The [contribution guide](CONTRIBUTING.md) explains where to send changes.

The project's original work is licensed under [LGPL-3.0-or-later](LICENSE). Code retained under the [MIT license](LICENSES/MIT.txt) and other third-party terms is documented in the [third-party notices](THIRD_PARTY_NOTICES.md).

<sub>NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB. See the <a href="https://www.minecraft.net/en-us/eula">Minecraft EULA</a>.</sub>
