# Synumi

[English](README.md) · [繁體中文](README.zh-TW.md)

**在原应用中润色和翻译草稿。**

Synumi 是一款桌面工具，可以润色英文编程提示词和日常消息。从工作流列表选择「润色文本」，就能在原输入框旁看到建议。你可以继续编辑，满意后应用，再回到原应用发送。

Synumi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## 功能演示

### 润色编程提示词

建议改善了措辞，并保留 `loadConfig()` 和 `.env`。

![在 macOS 上，Synumi 为编程提示词提供更清楚的写法，保留代码和文件名。](design/demos/refine-draft.gif)

### 翻译聊天消息

在 **Dashboard → 工作流 → 润色文本 → 工作流参数** 中开启 **转换为目标语言**，将目标语言设为 **简体中文**，再点击 **固化工作流**。演示中，先复制英文聊天消息，再按快捷键翻译。选择 **复制建议** 即可使用译文。

![在 macOS 上，Synumi 将复制的英文聊天消息翻译成简体中文，并提供复制建议。](design/demos/translate-message.gif)

## 快速开始

**下载 Synumi 0.1.0 预览版 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [所有版本](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **启动便携版。** 完整解压 Windows x64 ZIP，运行 `word-refiner-tauri.exe`。Synumi 使用系统的 WebView2 Runtime。如果系统缺少它，请安装 Evergreen Runtime。 [Microsoft WebView2 下载](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **配置模型。** 右键点击任务栏通知区域的 Synumi 图标，打开 **Dashboard → 模型服务**。同一菜单里的 **如何润色** 是两页指南，先介绍如何配置模型和选择润色或翻译，再介绍如何使用快捷键。
3. **润色草稿。** 将光标放在受支持的输入框内，或选中文字。按 **Ctrl+Alt+R**，在工作流列表里选择「润色文本」。建议就绪后可继续编辑，按 **Enter** 或点击 **应用润色** 写回。

原生文本框、VS Code 中兼容的 Codex 草稿框，以及 Google 搜索框等可编辑的网页联想输入框支持直接写回。在 Windows Terminal 中，先选中文字，再从列表运行「润色文本」，然后选择 **复制建议** 并粘贴到需要的位置。 [Windows 使用指南（英文）](frontend/README.md)

### macOS (Apple Silicon)

1. **安装到 macOS 13 或更新版本。** 打开 Apple 芯片版 DMG，将 **Synumi** 拖入 **应用程序**，再从那里启动。
2. **配置模型。** 点击菜单栏里的 Synumi 图标，打开 **Dashboard → 模型服务**。同一菜单也可以打开两页的 **如何润色** 指南。
3. **授权访问当前输入框。** 在 **Dashboard → 常规 → 辅助功能** 中点击 **打开系统设置**，进入 **隐私与安全性 → 辅助功能** 并启用 Synumi。如果列表里没有 Synumi，从 **应用程序** 添加，再回到 Synumi 点击 **重新检查**。
4. **润色草稿。** 将光标放在受支持的输入框内，或选中文字。按 **⌘⌥⇧空格** 打开工作流列表，再选择「润色文本」。受支持的原生输入框可以 **应用润色**。可读取的网页输入框支持 **复制建议**，再用 **⌘V** 粘贴。

[macOS 使用指南（英文）](frontend/README.macos.md)

### 选择模型服务

- **ChatGPT 账号。** 连接账号并允许使用套餐额度，从该账号的列表中选择模型，再点击 **保存模型服务**。如果列表加载失败，可以先保存默认模型，或点击 **刷新模型列表** 重试。
- **API 服务。** 填入模型 ID 和 API 密钥，再点击 **保存并测试连接**。

## 处理草稿

- **选择润色范围。** 「润色文本」优先处理选中文字。输入框能提供光标位置时，首次使用会处理当前段落，之后可以从上次通过验证的应用位置继续处理。只能读取整框的输入框会处理整份草稿。
- **使用剪贴板。** Synumi 读不到当前输入框时，先复制文字，在 15 秒内打开工作流列表，再选择「润色文本」。建议可以继续编辑，选择 **复制建议** 后手动粘贴。macOS 可能会询问是否允许读取剪贴板。
- **确认后再应用。** 浮窗会逐步显示建议。建议就绪后，按 **Shift+Enter** 换行，按 **Enter** 根据浮窗提示应用或复制。按 **Esc** 或切换应用即可取消。修改原草稿后，可以重新运行工作流获取新建议。

## 设置和隐私

在 Windows 上按 **Ctrl+Alt+R**，或在 macOS 上按 **⌘⌥⇧空格**，可打开工作流列表。选择已匹配输入的工作流即可运行，点击灰色项可查看未匹配原因。列表快捷键可在 **Dashboard → 常规** 中修改。

「打开输入框」中的工作流在你选中后接收文字、图片或媒体文件。需要在运行时手动提供数据，可以让 Agent 生成输入框，填好后点「运行」。

在 **Dashboard → 常规** 中可以切换界面语言和主题，或开启登录时启动。工作流默认从列表启动。要添加或移除直接启动快捷键，在 Dashboard 打开对应的工作流，编辑 **直接启动快捷键（可选）**，再点击 **固化工作流**。内置的 **润色文本** 工作流还可以设置写作风格和翻译目标语言。关闭语言转换后，Synumi 只润色英文，其他语言保持原样。

打开任意已保存的工作流，即可在 **工作流参数** 中调整它公开的设置。可以让 Agent 把摘要长度、输出格式等常改的设置做成参数。用选好的参数试跑，再点击 **固化工作流**，下次运行就会使用这组设置。

在工作流编辑页，可以用同一个输入框描述需求、提出修改或排查失败。有合适的样例时，Agent 会自动试跑，并显示验证过的路径和结果。满意后点击 **固化工作流**，即可从列表运行新版。

也可以把 Synumi 工作流 Skill 交给其他 Agent，让它生成 `.synumi` 文件，再从 **Dashboard → 工作流 → 导入** 打开。 [Synumi 工作流 Skill](skills/synumi-workflow/SKILL.md)

在 **Dashboard → 工作流 → 数据入口** 选择文本、图片或音频，再选择获取方式进行试获取。工作流的 Input 脚本决定读取哪些入口。可以在 **输入配置 → 获取诊断** 查看最近一次输入检查中缺失的模态和未满足的条件。

选择 **数据入口 → 图片 → 截图**，框选屏幕上的区域。可以裁剪、用画笔涂画、添加箭头和矩形，再选择 **复制图片** 或 **保存 PNG**。如果交互式表单的图片字段提供了 **截图**，可以选择 **使用此图** 回填，预览确认后点 **运行**。

需要只读取选区时，直接告诉 Agent 使用「选中文本」。需要固定文件时，在工作流对话里点 **附加固定输入文件** 并描述何时使用它。Agent 会把文件绑定到草稿，供试获取和固化。

带有 npm 依赖的工作流导入后，先点 **准备依赖** 再试跑。Synumi 按锁文件获取兼容的 JavaScript ES 模块，保存到本地缓存，再用 QuickJS 执行。 [使用 npm 依赖的统计示例](skills/synumi-workflow/assets/statistics/workflow.json)

在 **润色风格** 中选择 **公司级别友善**，然后点击 **固化工作流**。这个风格会淡化抱怨和指责，用积极、主动的方式表达反馈，同时保留实际问题、请求和截止时间。

选择 **自定义风格**，用不超过 1,000 个字符描述你偏好的措辞和语气，然后点击 **固化工作流**。切换到预设风格后，仍可在切回自定义风格时使用原来的描述。

Synumi 会将本次处理的文字发送给你配置的模型服务。在建议浮窗中手动编辑的内容留在本地。

## 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/renderer/`、`frontend/workflow-graph/` | WebView 界面和工作流画布。 |
| `frontend/src-tauri/` | Windows 和 macOS 桌面宿主，负责菜单、快捷键和手动应用。 |
| `frontend/platforms/windows/` | 读取、校验和写回 Windows 中受支持的焦点输入框。 |
| `frontend/platforms/macos/` | 读取、校验和写回 macOS 中受支持的焦点输入框，以及接入系统剪贴板和钥匙串。 |
| `backend/src/` | 草稿润色、受保护内容校验、模型设置和请求。 |

Tauri 在主程序中处理润色请求。模型只收到本次草稿和编辑指令。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

## 从源码构建和测试

[Windows 构建与测试指南（英文）](frontend/README.md#build-and-package) · [macOS 构建与测试指南（英文）](frontend/README.macos.md#build-and-package)

## 许可证

Synumi 源代码采用 [Apache License 2.0](LICENSE)。图标和其他美术资源的版权及 fork 构建时的替换要求见[英文版权声明](NOTICE)。
