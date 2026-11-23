# Synomi

[English](docs/readme/README.en.md) · **简体中文** · [繁體中文](docs/readme/README.zh-TW.md)

**把发给编程助手的英文写得更清楚。**

Synomi 是一款 Windows 桌面工具，用来润色你正在写的英文提示词。写好草稿，按一下快捷键，就能在原输入框旁看到修改建议。你可以继续编辑建议，满意后应用，再在原应用里发送。

Synomi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

## 看个例子

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**润色后**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## 快速开始

1. **启动 Synomi。** 解压整个 Windows x64 便携版 ZIP，运行 `word-refiner-tauri.exe`。首次运行会显示快捷键指南，之后可在托盘菜单里选择 **如何润色** 重看。
2. **配置模型。** 右键点击 Windows 托盘里的应用图标，打开 **设置 → 模型服务**。连接 ChatGPT 账号，或选择 API 服务并填入 API Key。选好模型后，点击 **保存模型服务**。
3. **润色草稿。** 将光标留在输入框里，按默认快捷键 `Ctrl+Alt+R`。在浮窗中查看或编辑建议，点击紫色龙猫按钮 **应用润色**，或按 `Ctrl+Enter`，将修改写回原输入框。想保留原稿时，在浮窗里按 `Esc`。

切换到其他应用会取消当前润色。修改过原输入框里的草稿后，可以再次按快捷键获取新建议。你可以在 **设置 → 常规** 自定义快捷键，或设置登录 Windows 时启动。

## 界面语言

Synomi 默认跟随系统语言，系统语言不受支持时使用英语。可在 **设置 → 常规 → 界面语言** 中切换，选择会立即保存。界面语言与草稿的目标语言分别设置。

## 支持范围

Synomi 目前支持 Windows，包括 VS Code 中的 Codex 输入框，以及兼容的浏览器表单和标准文本框。应用只处理能够验证读写的文本区域，具体范围见[输入框支持说明](docs/2026-10-18-focused-inputs.md)。

润色时，当前草稿会发给你配置的模型服务。在浮窗里手动做的修改留在本地。

## 从源码构建

在满足 Tauri 开发要求的 Windows 环境中，从仓库根目录运行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

从仓库根目录启动源码构建的程序，并使用 Windows 原生 Python 3.10 或更高版本。便携版自带 Python 和润色所需的文件，使用系统的 Windows WebView2 Runtime，也可以通过 `Settings.cmd` 直接打开设置。便携版打包和本地测试步骤见 [Windows 构建指南](frontend/ui/tauri/README.md)。

## 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 托盘、快捷键、WebView2 界面和手动应用流程。 |
| `frontend/platforms/windows/` | 原生输入框的草稿读取、校验和写入，含 Codex 专用配置。 |
| `backend/api/refine_draft.py` and `backend/api/model_settings.py` | 草稿润色、本地运行条件检查和模型设置。 |
| `backend/refinement/` and `backend/providers/` | 受保护内容校验、编辑指令和隔离的模型调用。 |
| `backend/storage/`, `backend/reviews/` | 历史记录、存储的建议和旧版审批记录。 |
| `frontend/adapters/codex/`, `hooks/`, `contracts/` | 兼容旧版 Codex 钩子和 app-server 的入口，以及审阅元数据。 |
| `backend/api/review-server.js`, `frontend/shared/review_client.py` | 经身份验证的旧版审阅传输，由独立宿主提供明确的审阅决策回调。 |

Tauri 通过私有通道把草稿交给原生 Python 工作进程。润色请求与代码仓库、工具和原对话隔离。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

桌面应用内置 Codex 专用连接。旧版 VS Code 集成的历史见[扩展停用记录](docs/2026-10-25-remove-vscode-extension.md)。

## 兼容性与历史记录

以下启动入口仍可使用。

```sh
python3 hooks/word_refiner.py --help
python3 -m hooks.word_refiner --help
python3 hooks/codex_adapter.py --version
```

项目保留旧版钩子、采集和 app-server 的命令行参数与历史记录格式。需要审阅的提交在审阅服务不可用时仍会被拦住。适配器原样转发后端响应，自动定位原生 Codex 程序，也可通过 `codex_path` 指定路径。若使用旧版提交时润色，请配置 API 服务，并在钩子或适配器进程的环境中提供密钥。

如需让桌面快捷键与已注册的旧版钩子或适配器共存，请在项目模型设置中保留 `"interaction_mode": "shortcut"`。迁移旧安装见[旧版清理记录](docs/2026-10-18-legacy-plugin-cleanup.md)。

采集的消息保存在被 Git 忽略的 `data/` 中。可以用以下命令查看本地历史记录。

```sh
python3 hooks/word_refiner.py messages
python3 hooks/word_refiner.py messages --limit 100 --session YOUR_SESSION_ID
```

旧版调试采集需通过 `debug` 主动开启。提交代码时请排除采集的草稿、调试快照、凭据、数据库和生成的安装包。

## 验证

在仓库根目录运行以下命令。

```sh
python3 -m unittest discover -s tests -v
node --test tests/review-server.test.js
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

测试使用合成草稿、模拟服务商、临时数据库和回环服务。[Windows 构建指南](frontend/ui/tauri/README.md)说明了如何用本地测试服务和受支持的 Windows 输入框进行验证。

当前浮窗采用[分区审阅设计](prototypes/review-card/split-review.html)。`docs/` 下带日期的文件和[审阅卡片原型](prototypes/review-card/README.md)记录了早期实验和实现，其中的命令和路径可能涉及已停用的组件。
