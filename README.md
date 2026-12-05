<p align="center">
  <img src="docs/media/meridian/north-star.svg" alt="Meridian North Star logo" width="112">
</p>

<h1 align="center">Meridian</h1>

<p align="center">
  <strong>Minecraft: Java Edition 26.3 on Android, powered by Horizon.</strong><br>
  An unofficial mobile port with native Vulkan rendering, a touch-first launcher, and customizable on-screen controls.
</p>

<p align="center">
  <a href="https://github.com/10yukine/meridian/releases/latest"><strong>Download</strong></a> ·
  <a href="#what-you-can-do"><strong>Features</strong></a> ·
  <a href="packaging/android/README.md"><strong>Build guide</strong></a> ·
  <a href="CONTRIBUTING.md"><strong>Contributing</strong></a> ·
  <a href="https://github.com/10yukine/Meridian/issues"><strong>Report an issue</strong></a>
</p>

> [!NOTE]
> **Meridian 0.1.4 is out:** lower Android texture memory with high-res packs, a 25% minimum world resolution scale, in-game Modrinth resource and shader pack browsers, and mobile shader fixes plus `.hshader` imports. Download `meridian-release-arm64-v8a.apk` from the [latest release](https://github.com/10yukine/meridian/releases/latest). Android is the current focus.

<p align="center">
  <img src="docs/media/meridian/gameplay.png" alt="Meridian running on a Galaxy A32, looking up at a jungle cliff with the on-screen joystick and action buttons visible" width="100%"><br>
  <sub>Survival gameplay on a Galaxy A32, captured from an Android development build.</sub>
</p>

## What you can do

- **Play on your phone.** Start a singleplayer world or play over LAN with another device on the same Wi-Fi.
- **Make the controls your own.** Choose a joystick or classic D-pad, move and resize buttons, add custom keys, and save separate layouts. You can import Amethyst and Pojav control layouts.
- **Set up on-device.** Download and prepare the required game files on the phone, manage separate profiles, preview skins in 3D, and install compatible Horizon WebAssembly mods.
- **Bring your worlds with you.** Import Java Edition worlds, resource packs, and shader packs through Android's file picker. Export saves as ZIP files to back them up or move them to another device.

<details>
<summary>See the touch layout editor</summary>
<br>
<img src="docs/media/meridian/touch-layout-editor.png" alt="Meridian's touch layout editor with a draggable joystick, action buttons, and size and opacity controls" width="100%">
</details>

## Install and play

You'll need an **ARM64 phone running Android 8.0 or later** with Vulkan support, plus your own copy of **Minecraft: Java Edition**. Meridian has been tested on the Galaxy A14 5G and Galaxy A32.

1. Install the APK from the [latest release](https://github.com/10yukine/meridian/releases/latest).
2. Sign in with the Microsoft account that owns Minecraft: Java Edition. Meridian's app registration is allowlisted by Mojang for Minecraft API access.
3. On first start, the phone downloads and prepares the game files from Mojang. These files are not part of the APK.

To build it yourself, follow the [Android build guide](packaging/android/README.md).

## Credits and license

Meridian is maintained by [Yukine](https://github.com/10yukine) and built on [Horizon](https://playhorizon.dev/), created by Ludovic Marie and the Horizon team. See the [contribution guide](CONTRIBUTING.md) for where to send changes.

The project's original work is licensed under [LGPL-3.0-or-later](LICENSE). Code retained under the [MIT license](LICENSES/MIT.txt) and other third-party terms is documented in the [third-party notices](THIRD_PARTY_NOTICES.md).

<sub>NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB. See the <a href="https://www.minecraft.net/en-us/eula">Minecraft EULA</a>.</sub>
