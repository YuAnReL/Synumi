# Synomi

[简体中文](#简体中文) · [English](#english) · [繁體中文](#繁體中文)

## 简体中文

**把发给编程助手的英文写得更清楚。**

Synomi 是一款 Windows 桌面工具，用来润色你正在写的英文提示词。写好草稿，按一下快捷键，就能在原输入框旁看到修改建议。你可以继续编辑建议，满意后应用，再在原应用里发送。

Synomi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

### 看个例子

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**润色后**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### 快速开始

1. **启动 Synomi。** 解压整个 Windows x64 便携版 ZIP，运行 `word-refiner-tauri.exe`。首次运行会显示快捷键指南，之后可在托盘菜单里选择 **如何润色** 重看。
2. **配置模型。** 右键点击 Windows 托盘里的应用图标，打开 **设置 → 模型服务**。连接 ChatGPT 账号，或选择 API 服务并填入 API Key。选好模型后，点击 **保存模型服务**。
3. **润色草稿。** 将光标留在输入框里，按默认快捷键 `Ctrl+Alt+R`。在浮窗中查看或编辑建议，点击紫色龙猫按钮 **应用润色**，或按 `Ctrl+Enter`，将修改写回原输入框。想保留原稿时，在浮窗里按 `Esc`。

切换到其他应用会取消当前润色。修改过原输入框里的草稿后，可以再次按快捷键获取新建议。你可以在 **设置 → 常规** 自定义快捷键，或设置登录 Windows 时启动。

输入框能提供光标位置时，快捷键优先润色选中文字。没有选区时，从同一输入框上次成功应用的位置润色到光标。首次使用或旧位置失效时，润色当前段落。位置保存在本次 Synomi 会话中。只能读取选区的编辑器可以复制建议后手动粘贴。

### 界面语言

Synomi 默认跟随系统语言，系统语言不受支持时使用英语。可在 **设置 → 常规 → 界面语言** 中切换，选择会立即保存。界面语言与草稿的目标语言分别设置。

### 支持范围

Synomi 支持 Windows 上能够验证读写的纯文本输入框，包括符合条件的浏览器表单、原生文本框和 VS Code 中的 Codex 草稿框。

润色时，本次处理的文字会发给你配置的模型服务。只支持读取整框的纯文本输入框仍按整框润色。在浮窗里手动做的修改留在本地。

### 从源码构建

在满足 Tauri 开发要求的 Windows 环境中，从仓库根目录运行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

从仓库根目录启动源码构建的程序，并使用 Windows 原生 Python 3.10 或更高版本。便携版自带 Python 和润色所需的文件，使用系统的 Windows WebView2 Runtime，也可以通过 `Settings.cmd` 直接打开设置。便携版打包和本地测试步骤见 [Windows 构建指南](frontend/ui/tauri/README.md)。

### 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 托盘、快捷键、WebView2 界面和手动应用流程。 |
| `frontend/platforms/windows/` | 读取、校验和写回 Windows 中受支持的焦点输入框。 |
| `backend/api/refine_draft.py` and `backend/api/model_settings.py` | 草稿润色、本地运行条件检查和模型设置。 |
| `backend/refinement/` and `backend/providers/` | 受保护内容校验、编辑指令和隔离的模型调用。 |

Tauri 通过私有通道把草稿交给原生 Python 工作进程。润色请求与代码仓库、工具和原对话隔离。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

### 从旧版迁移

旧版 Codex 提交钩子、app-server 适配器和独立审阅服务已退役。曾手动注册这些入口的用户，需要移除旧钩子注册或将 Codex 可执行路径恢复为原生程序，然后使用桌面快捷键。既有历史数据库保留在本地。

### 验证

在仓库根目录运行以下命令。

```sh
python3 -m unittest discover -s tests -v
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

测试使用合成草稿、模拟服务商、临时设置和回环服务。[Windows 构建指南](frontend/ui/tauri/README.md)说明了如何用本地测试服务和受支持的 Windows 输入框进行验证。

当前浮窗采用[分区审阅设计](prototypes/review-card/split-review.html)。[审阅卡片原型](prototypes/review-card/README.md)记录了早期设计。

## English

**Write clearer English prompts for coding assistants.**

Synumi is a Windows desktop companion that polishes English prompts as you write. Press a shortcut to see a suggestion beside the original input, edit it if needed, and apply it. Send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

### Example

**Original**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**Refined**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### Quick start

1. **Launch Synumi.** Extract the whole Windows x64 portable ZIP and run `word-refiner-tauri.exe`. The shortcut guide opens on first launch. Select **How to refine** in the tray to reopen it.
2. **Configure a model.** Right-click the Synumi icon in the Windows tray and open **Settings → Model provider**. Connect a ChatGPT account or choose an API provider and enter its key. Select a model and click **Save provider**.
3. **Refine a draft.** Leave the cursor in the input and press the default `Ctrl+Alt+R` shortcut. Review or edit the suggestion. Click the purple chinchilla button **Apply refinement** or press `Ctrl+Enter` to write it back. Press `Esc` in the popup to keep the original.

Switching apps cancels the current refinement. After editing the original draft, use the shortcut again for a fresh suggestion. Customize the shortcut or enable Windows sign-in startup in **Settings → General**.

When the input exposes the caret and selection, the shortcut refines selected text first. With no selection, it refines from the last successful Apply in that input to the caret. It uses the current paragraph on first use or when it can no longer verify that position. Positions last for the current Synomi session. In editors that only expose a readable selection, copy the suggestion and paste it manually.

### Interface language

Synumi follows the system language by default, with English as the fallback. Choose a language in **Settings → General → Interface language** to save and apply it immediately. The draft language is a separate setting.

### Supported inputs and privacy

Synumi works with Windows inputs that expose verifiable plain-text reads and writes. This includes compatible browser forms, native text fields and Codex drafts in VS Code that meet the same requirements.

The text selected for refinement is sent to your configured model provider. Compatible plain-text fields that only expose their full value still use whole-field refinement. Edits you make in the suggestion popup stay on your computer.

### Build from source

On Windows with the Tauri prerequisites installed, run this command from the repository root.

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

Launch the source build from the repository root with native Windows Python 3.10 or later. The portable version includes Python and the refinement files and uses the system WebView2 Runtime. Open Settings directly with `Settings.cmd`. [Windows build and test guide](frontend/ui/tauri/README.md)

### Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/tauri/` | Windows tray, shortcut, WebView2 interface and explicit Apply flow. |
| `frontend/platforms/windows/` | Capture, verification and writeback for supported focused Windows inputs. |
| `backend/api/refine_draft.py`, `backend/api/model_settings.py` | Draft refinement, prerequisite checks and provider settings. |
| `backend/refinement/`, `backend/providers/` | Protected-content validation, editing instructions and isolated model calls. |

Tauri sends the draft privately to a native Python worker. Model requests run in isolation from the repository, tools and parent conversation. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

### Migrating from older versions

The Codex submission hook, app-server adapter and standalone review service have been retired. If you registered a hook manually or pointed Codex to the adapter, remove the old hook registration or restore the native Codex executable path, then use the desktop shortcut. Existing history databases stay on disk.

### Validation

Run from the repository root.

```sh
python3 -m unittest discover -s tests -v
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

Tests use synthetic drafts, fake providers, temporary settings and loopback services. The Windows guide describes validation with a local test provider and a supported input.

The current popup follows the [split Review design](prototypes/review-card/split-review.html). The [review card prototype](prototypes/review-card/README.md) documents earlier designs.

## 繁體中文

**讓寫給程式設計助理的英文提示詞更清楚。**

Synumi 是一款 Windows 桌面工具，用來潤飾正在撰寫的英文提示詞。按下快速鍵，原輸入框旁便會出現建議。你可以編輯並套用建議，再回到原應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

### 範例

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**潤飾後**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### 快速開始

1. **啟動 Synumi。** 解壓縮整個 Windows x64 可攜版 ZIP，執行 `word-refiner-tauri.exe`。首次執行會顯示快速鍵指南，之後可在系統匣內選擇 **如何潤飾** 再次查看。
2. **設定模型。** 以滑鼠右鍵點擊 Windows 系統匣中的 Synumi 圖示，開啟 **設定 → 模型服務**。 連結 ChatGPT 帳號，或選擇 API 供應商並輸入金鑰。選擇模型後，點擊 **儲存模型服務**。
3. **潤飾草稿。** 將游標留在輸入框中，按預設快速鍵 `Ctrl+Alt+R`。在浮動視窗檢查或編輯建議，點擊紫色龍貓按鈕 **套用潤飾**，或按 `Ctrl+Enter` 寫回原輸入框。若要保留原稿，在浮動視窗按 `Esc`。

切換到其他應用程式會取消目前的潤飾。修改原草稿後，可再次按快速鍵取得新建議。若要自訂快速鍵，或設定登入 Windows 時啟動，請開啟 **設定 → 一般**。

輸入框能提供游標位置時，快速鍵優先潤飾選取的文字。沒有選取範圍時，從同一輸入框上次成功套用的位置潤飾到游標。首次使用或舊位置失效時，潤飾目前段落。位置保存在這次 Synomi 工作階段中。只能讀取選取範圍的編輯器可以複製建議後手動貼上。

### 介面語言

Synumi 預設跟隨系統語言，系統語言不受支援時改用英文。可在 **設定 → 一般 → 介面語言** 中切換，選擇會立即儲存。介面語言與草稿的目標語言分開設定。

### 支援範圍與隱私

Synumi 支援 Windows 上可驗證讀寫的純文字輸入欄位，包括相容的瀏覽器表單、原生文字欄位，以及符合相同條件的 VS Code Codex 草稿欄位。

本次處理的文字會送往你設定的模型服務。只能讀取整個欄位的純文字輸入框仍會潤飾整個欄位。在浮動視窗手動編輯的內容留在本機。

### 從原始碼建置

在已滿足 Tauri 開發需求的 Windows 環境中，從存放庫根目錄執行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

在存放庫根目錄使用 Windows 原生 Python 3.10 以上版本啟動從原始碼建置的程式。可攜版隨附 Python 和潤飾檔案，並使用系統 WebView2 Runtime。也可執行 `Settings.cmd` 直接開啟設定。 [Windows 建置與測試指南](frontend/ui/tauri/README.md)

### 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 系統匣、快速鍵、WebView2 介面和手動套用流程。 |
| `frontend/platforms/windows/` | 讀取、驗證和寫回 Windows 中受支援的焦點輸入欄位。 |
| `backend/api/refine_draft.py`, `backend/api/model_settings.py` | 草稿潤飾、執行條件檢查和模型設定。 |
| `backend/refinement/`, `backend/providers/` | 受保護內容驗證、編輯指示和隔離的模型呼叫。 |

Tauri 透過私人通道將草稿交給原生 Python 背景程序。模型請求與存放庫、工具和原始對話隔離。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

### 從舊版移轉

舊版 Codex 提交掛鉤、app-server 配接器和獨立審閱服務已停用。若曾手動註冊掛鉤或將 Codex 執行檔路徑指向舊配接器，請移除舊註冊或將路徑還原成原生 Codex 程式，再使用桌面快速鍵。既有歷史資料庫會留在本機。

### 驗證

從存放庫根目錄執行。

```sh
python3 -m unittest discover -s tests -v
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

測試使用合成草稿、模擬服務、暫存設定和回送服務。Windows 指南說明如何使用本機測試服務和支援的輸入框驗證。

目前的浮動視窗採用[分區審閱設計](prototypes/review-card/split-review.html)。[審閱卡片原型](prototypes/review-card/README.md)記錄了早期設計。
