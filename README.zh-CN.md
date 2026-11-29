# Synumi

[English](README.md) · [繁體中文](README.zh-TW.md)

**把发给编程助手的英文写得更清楚。**

Synumi 是一款 桌面工具，用来润色你正在写的英文提示词。写好草稿，按一下快捷键，就能在原输入框旁看到修改建议。你可以继续编辑建议，满意后应用，再在原应用里发送。

Synumi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

## 看个例子

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**润色后**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## 快速开始

以下步骤以 Windows x64 为例。Apple 芯片 Mac 可从菜单栏打开 Synomi 设置，默认快捷键为 **⌘⌥R**。 [macOS 使用与构建指南](frontend/ui/tauri/README.macos.md)

1. **启动 Synumi。** 解压整个 Windows x64 便携版 ZIP，运行 `word-refiner-tauri.exe`。首次运行会显示快捷键指南，介绍光标、选区和剪贴板三种用法。之后可在托盘菜单里选择 **如何润色** 重看。
2. **配置模型。** 右键点击 Windows 托盘里的应用图标，打开 **设置 → 模型服务**。连接 ChatGPT 账号并允许使用套餐额度后，从当前账号的可用列表选择模型。列表暂时无法加载时，可以先保存默认模型，之后再选择其他模型。使用 API 服务时，配置密钥和模型，再点击 **保存并测试连接**。
3. **润色草稿。** 将光标留在输入框里，按默认快捷键 `Ctrl+Alt+R`。浮窗会随模型返回逐步显示建议。完整建议通过校验后，可编辑建议、用 `Shift+Enter` 换行，然后按 `Enter` 或点击 **应用润色** 写回原输入框。按 `Esc` 保留原稿。

切换到其他应用会取消当前润色。修改过原输入框里的草稿后，可以再次按快捷键获取新建议。你可以在 **设置 → 常规** 自定义快捷键，或设置登录 Windows 时启动。

按住浮窗顶部中央的短横条可以移动浮窗。浮窗会随建议的长度自动调整高度，只有文字超出屏幕可用高度时才需要滚动。

输入框能提供光标位置时，快捷键优先润色选中文字。没有选区时，从同一输入框上次成功应用的位置润色到光标。光标还在该位置时，再按快捷键会重新润色上次应用的范围。首次使用或旧位置失效时，润色当前段落。位置保存在本次 Synumi 会话中。只能读取选区的编辑器可以复制建议后手动粘贴。

## 界面语言和主题

Synumi 默认跟随系统语言，系统语言不受支持时使用英语。可在 **设置 → 常规 → 界面语言** 中切换，选择会立即保存。界面语言与草稿的目标语言分别设置。

在 **设置 → 常规 → 界面主题** 中选择跟随系统、亮色或暗色。切换会立即保存，并应用到设置、润色浮窗、快捷键指南和托盘菜单。默认跟随 Windows 的应用外观。

## 支持范围

Synumi 支持 Windows 上能够验证读写的纯文本输入框，包括 Google 搜索框等可编辑的网页联想输入框、原生文本框和 VS Code 中的 Codex 草稿框。

在 Windows Terminal 中，拖选要润色的文字，再按同一个快捷键。跨行选区会清理行尾空格并保留换行和缩进。建议就绪后按 `Enter` 或点击 **复制建议**，复制成功后浮窗会关闭，你可以手动粘贴。

快捷键先读取当前输入框。只有读不到时，才尝试读取按键前 15 秒内复制的剪贴板文字。有可用文字就直接开始润色，否则提示先复制文字再按快捷键。

剪贴板润色的建议可以继续编辑。按 `Enter` 或点击 **复制建议** 后，可以回到原应用粘贴。

润色时，本次处理的文字会发给你配置的模型服务。只支持读取整框的纯文本输入框仍按整框润色。在浮窗里手动做的修改留在本地。

## 从源码构建

在满足 Tauri 开发要求的 Windows 环境中，从仓库根目录运行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

便携版将润色和 Windows 输入框连接器编入主程序，使用系统的 Windows WebView2 Runtime。右键点击 Synumi 托盘图标可打开设置。便携版打包和本地测试步骤见 [Windows 构建指南](frontend/ui/tauri/README.md)。

## 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 和 macOS 的菜单、快捷键、界面和手动应用流程。 |
| `frontend/platforms/windows/` | 读取、校验和写回 Windows 中受支持的焦点输入框。 |
| `frontend/platforms/macos/` | 读取、校验和写回 macOS 中受支持的焦点输入框，以及接入系统剪贴板和钥匙串。 |
| `backend/src/` | 草稿润色、受保护内容校验、模型设置和请求。 |

Tauri 在主程序中处理润色请求。模型只收到本次草稿和编辑指令。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

## 从旧版迁移

旧版 Codex 提交钩子、app-server 适配器和独立审阅服务已退役。曾手动注册这些入口的用户，需要移除旧钩子注册或将 Codex 可执行路径恢复为原生程序，然后使用桌面快捷键。既有历史数据库保留在本地。

## 验证

在仓库根目录运行以下命令。

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

测试使用合成草稿、模拟服务商、临时设置和回环服务。[Windows 构建指南](frontend/ui/tauri/README.md)说明了如何用本地测试服务和受支持的 Windows 输入框进行验证。

当前浮窗沿用了[分区审阅设计](prototypes/review-card/split-review.html)的布局。
