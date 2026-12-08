# Synumi

[English](README.md) · [繁體中文](README.zh-TW.md)

**在原应用中润色和翻译草稿。**

Synumi 是一款桌面工具，可以润色英文编程提示词和日常消息。按一下快捷键，就能在原输入框旁看到建议。你可以继续编辑，满意后应用，再回到原应用发送。

Synumi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## 功能演示

### 润色编程提示词

建议改善了措辞，并保留 `loadConfig()` 和 `.env`。

![在 macOS 上，Synumi 为编程提示词提供更清楚的写法，保留代码和文件名。](design/demos/refine-draft.gif)

### 翻译聊天消息

在 **设置 → 常规 → 润色** 中开启 **转换为目标语言**，将目标语言设为 **简体中文**，再点击 **保存常规设置**。演示中，先复制英文聊天消息，再按快捷键翻译。选择 **复制建议** 即可使用译文。

![在 macOS 上，Synumi 将复制的英文聊天消息翻译成简体中文，并提供复制建议。](design/demos/translate-message.gif)

## 快速开始

**下载 Synumi 0.1.0 预览版 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [所有版本](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **启动便携版。** 完整解压 Windows x64 ZIP，运行 `word-refiner-tauri.exe`。Synumi 使用系统的 WebView2 Runtime。如果系统缺少它，请安装 Evergreen Runtime。 [Microsoft WebView2 下载](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **配置模型。** 右键点击任务栏通知区域的 Synumi 图标，打开 **设置 → 模型服务**。同一菜单里的 **如何润色** 是两页指南，先介绍如何配置模型和选择润色或翻译，再介绍如何使用快捷键。
3. **润色草稿。** 将光标放在受支持的输入框内，或选中文字，再按 **Ctrl+Alt+R**。建议就绪后可继续编辑，按 **Enter** 或点击 **应用润色** 写回。

原生文本框、VS Code 中兼容的 Codex 草稿框，以及 Google 搜索框等可编辑的网页联想输入框支持直接写回。在 Windows Terminal 中，先选中文字再按快捷键，然后选择 **复制建议** 并粘贴到需要的位置。 [Windows 使用指南（英文）](frontend/ui/tauri/README.md)

### macOS (Apple Silicon)

1. **安装到 macOS 13 或更新版本。** 打开 Apple 芯片版 DMG，将 **Synumi** 拖入 **应用程序**，再从那里启动。
2. **配置模型。** 点击菜单栏里的 Synumi 图标，打开 **设置 → 模型服务**。同一菜单也可以打开两页的 **如何润色** 指南。
3. **授权访问当前输入框。** 在 **设置 → 常规 → 辅助功能** 中点击 **打开系统设置**，进入 **隐私与安全性 → 辅助功能** 并启用 Synumi。如果列表里没有 Synumi，从 **应用程序** 添加，再回到 Synumi 点击 **重新检查**。
4. **润色草稿。** 将光标放在受支持的输入框内，或选中文字，再按 **⌘⌥R**。受支持的原生输入框可以 **应用润色**。可读取的网页输入框支持 **复制建议**，再用 **⌘V** 粘贴。

[macOS 使用指南（英文）](frontend/ui/tauri/README.macos.md)

### 选择模型服务

- **ChatGPT 账号。** 连接账号并允许使用套餐额度，从该账号的列表中选择模型，再点击 **保存模型服务**。如果列表加载失败，可以先保存默认模型，或点击 **刷新模型列表** 重试。
- **API 服务。** 填入模型 ID 和 API 密钥，再点击 **保存并测试连接**。

## 处理草稿

- **选择润色范围。** 快捷键优先处理选中文字。输入框能提供光标位置时，首次使用会处理当前段落，之后可以从上次通过验证的应用位置继续处理。只能读取整框的输入框会处理整份草稿。
- **使用剪贴板。** Synumi 读不到当前输入框时，先复制文字，在 15 秒内按快捷键。建议可以继续编辑，选择 **复制建议** 后手动粘贴。macOS 可能会询问是否允许读取剪贴板。
- **确认后再应用。** 浮窗会逐步显示建议。建议就绪后，按 **Shift+Enter** 换行，按 **Enter** 根据浮窗提示应用或复制。按 **Esc** 或切换应用即可取消。修改原草稿后，可以再按快捷键获取新建议。

## 设置和隐私

在 **设置 → 常规** 中可以切换界面语言和主题、自定义快捷键，或开启登录时启动。在 **润色** 中可以选择写作风格或翻译目标语言。关闭语言转换后，Synumi 只润色英文，其他语言保持原样。

在 **润色风格** 中选择 **公司级别友善**，然后点击 **保存常规设置**。这个风格会淡化抱怨和指责，用积极、主动的方式表达反馈，同时保留实际问题、请求和截止时间。

在 **润色风格** 中选择 **自定义风格**，填写想要的措辞和语气，然后点击 **保存常规设置**。例如，可以写「用短句，语气平和直接」。开启语言转换时，翻译也会参考这段说明。切换风格后，Synumi 会保留已保存的说明。

Synumi 会将本次处理的文字发送给你配置的模型服务。选用 **自定义风格** 时，风格说明会随草稿一起发送。在建议浮窗中手动编辑的内容留在本地。

## 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 和 macOS 的菜单、快捷键、界面和手动应用流程。 |
| `frontend/platforms/windows/` | 读取、校验和写回 Windows 中受支持的焦点输入框。 |
| `frontend/platforms/macos/` | 读取、校验和写回 macOS 中受支持的焦点输入框，以及接入系统剪贴板和钥匙串。 |
| `backend/src/` | 草稿润色、受保护内容校验、模型设置和请求。 |

Tauri 在主程序中处理润色请求。模型只收到本次草稿和编辑指令。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

## 从源码构建和测试

[Windows 构建与测试指南（英文）](frontend/ui/tauri/README.md#build-and-package) · [macOS 构建与测试指南（英文）](frontend/ui/tauri/README.macos.md#build-and-package)

## 许可证

Synumi 源代码采用 [Apache License 2.0](LICENSE)。图标和其他美术资源的版权及 fork 构建时的替换要求见[英文版权声明](NOTICE)。
