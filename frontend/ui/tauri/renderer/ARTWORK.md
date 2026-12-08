# Synumi desktop artwork

Copyright 2026 YuAnReL. All rights reserved. The Synumi source code is available under Apache License 2.0. The artwork listed here is reserved separately. [Repository copyright notice](../../../../NOTICE)

Before building a fork for local use or distribution, replace the Synumi icons and replace or omit the other artwork below unless you have prior written permission from YuAnReL.

1. Replace [synumi.png](synumi.png) with a 256 × 256 PNG you have permission to use. It supplies the in-app icon and the Windows tray and macOS menu bar icons. The build also generates `icons/icon.ico` on Windows and `icons/icon.icns` on macOS from this file.
2. Replace or omit the [review effect image](review-rim.png) and the setup guides' recordings and stills for [English](guide-setup-en.gif) ([still](guide-setup-en.webp)), [Simplified Chinese](guide-setup-zh-CN.gif) ([still](guide-setup-zh-CN.webp)), and [Traditional Chinese](guide-setup-zh-TW.gif) ([still](guide-setup-zh-TW.webp)). If you remove files, also remove their renderer references and their entries in the [Tauri asset list](../src-tauri/tauri.conf.json).
