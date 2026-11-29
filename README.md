# Synumi

[简体中文](#简体中文) · [English](#english) · [繁體中文](#繁體中文)

## 简体中文

**把发给编程助手的英文写得更清楚。**

Synumi 是一款 桌面工具，用来润色你正在写的英文提示词。写好草稿，按一下快捷键，就能在原输入框旁看到修改建议。你可以继续编辑建议，满意后应用，再在原应用里发送。

Synumi 会调整语法和措辞，保留你的原意、语气和要求。草稿里的代码、路径、链接和 Markdown 格式也会保留。

### 看个例子

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**润色后**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### 快速开始

以下步骤以 Windows x64 为例。Apple 芯片 Mac 可从菜单栏打开 Synomi 设置，默认快捷键为 **⌘⌥R**。 [macOS 使用与构建指南](frontend/ui/tauri/README.macos.md)

1. **启动 Synumi。** 解压整个 Windows x64 便携版 ZIP，运行 `word-refiner-tauri.exe`。首次运行会显示快捷键指南，介绍光标、选区和剪贴板三种用法。之后可在托盘菜单里选择 **如何润色** 重看。
2. **配置模型。** 右键点击 Windows 托盘里的应用图标，打开 **设置 → 模型服务**。连接 ChatGPT 账号并允许使用套餐额度后，从当前账号的可用列表选择模型。列表暂时无法加载时，可以先保存默认模型，之后再选择其他模型。使用 API 服务时，配置密钥和模型，再点击 **保存并测试连接**。
3. **润色草稿。** 将光标留在输入框里，按默认快捷键 `Ctrl+Alt+R`。浮窗会随模型返回逐步显示建议。完整建议通过校验后，可编辑建议、用 `Shift+Enter` 换行，然后按 `Enter` 或点击 **应用润色** 写回原输入框。按 `Esc` 保留原稿。

切换到其他应用会取消当前润色。修改过原输入框里的草稿后，可以再次按快捷键获取新建议。你可以在 **设置 → 常规** 自定义快捷键，或设置登录 Windows 时启动。

按住浮窗顶部中央的短横条可以移动浮窗。浮窗会随建议的长度自动调整高度，只有文字超出屏幕可用高度时才需要滚动。

输入框能提供光标位置时，快捷键优先润色选中文字。没有选区时，从同一输入框上次成功应用的位置润色到光标。光标还在该位置时，再按快捷键会重新润色上次应用的范围。首次使用或旧位置失效时，润色当前段落。位置保存在本次 Synumi 会话中。只能读取选区的编辑器可以复制建议后手动粘贴。

### 界面语言和主题

Synumi 默认跟随系统语言，系统语言不受支持时使用英语。可在 **设置 → 常规 → 界面语言** 中切换，选择会立即保存。界面语言与草稿的目标语言分别设置。

在 **设置 → 常规 → 界面主题** 中选择跟随系统、亮色或暗色。切换会立即保存，并应用到设置、润色浮窗、快捷键指南和托盘菜单。默认跟随 Windows 的应用外观。

### 支持范围

Synumi 支持 Windows 上能够验证读写的纯文本输入框，包括 Google 搜索框等可编辑的网页联想输入框、原生文本框和 VS Code 中的 Codex 草稿框。

在 Windows Terminal 中，拖选要润色的文字，再按同一个快捷键。跨行选区会清理行尾空格并保留换行和缩进。建议就绪后按 `Enter` 或点击 **复制建议**，复制成功后浮窗会关闭，你可以手动粘贴。

快捷键先读取当前输入框。只有读不到时，才尝试读取按键前 15 秒内复制的剪贴板文字。有可用文字就直接开始润色，否则提示先复制文字再按快捷键。

剪贴板润色的建议可以继续编辑。按 `Enter` 或点击 **复制建议** 后，可以回到原应用粘贴。

润色时，本次处理的文字会发给你配置的模型服务。只支持读取整框的纯文本输入框仍按整框润色。在浮窗里手动做的修改留在本地。

### 从源码构建

在满足 Tauri 开发要求的 Windows 环境中，从仓库根目录运行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

便携版将润色和 Windows 输入框连接器编入主程序，使用系统的 Windows WebView2 Runtime。右键点击 Synumi 托盘图标可打开设置。便携版打包和本地测试步骤见 [Windows 构建指南](frontend/ui/tauri/README.md)。

### 项目架构

| 目录或文件 | 职责 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 和 macOS 的菜单、快捷键、界面和手动应用流程。 |
| `frontend/platforms/windows/` | 读取、校验和写回 Windows 中受支持的焦点输入框。 |
| `frontend/platforms/macos/` | 读取、校验和写回 macOS 中受支持的焦点输入框，以及接入系统剪贴板和钥匙串。 |
| `backend/src/` | 草稿润色、受保护内容校验、模型设置和请求。 |

Tauri 在主程序中处理润色请求。模型只收到本次草稿和编辑指令。建议通过代码、行内字面量、URL、路径和 Markdown 结构校验后才会被接受。模型必须保留原意、约束和确定程度。

### 从旧版迁移

旧版 Codex 提交钩子、app-server 适配器和独立审阅服务已退役。曾手动注册这些入口的用户，需要移除旧钩子注册或将 Codex 可执行路径恢复为原生程序，然后使用桌面快捷键。既有历史数据库保留在本地。

### 验证

在仓库根目录运行以下命令。

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

测试使用合成草稿、模拟服务商、临时设置和回环服务。[Windows 构建指南](frontend/ui/tauri/README.md)说明了如何用本地测试服务和受支持的 Windows 输入框进行验证。

当前浮窗沿用了[分区审阅设计](prototypes/review-card/split-review.html)的布局。

## English

**Write clearer English prompts for coding assistants.**

Synumi is a desktop companion that polishes English prompts as you write. Press a shortcut to see a suggestion beside the original input, edit it if needed, and apply it. Send the draft from the original app when you're ready.

Synumi improves grammar and wording while preserving your meaning, tone and requirements. It keeps the code, paths, links and Markdown in your draft.

### Example

**Original**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**Refined**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### Quick start

The steps below cover Windows x64. On Apple Silicon Macs, use the Synomi menu bar icon and the default **⌘⌥R** shortcut. [macOS build and user guide](frontend/ui/tauri/README.macos.md)

1. **Launch Synumi.** Extract the whole Windows x64 portable ZIP and run `word-refiner-tauri.exe`. The shortcut guide opens on first launch and covers the cursor, selection and clipboard. Select **How to refine** in the tray to reopen it.
2. **Configure a model.** Right-click the Synumi icon in the Windows tray and open **Settings → Model provider**. For ChatGPT, connect your account and allow plan usage, then choose and save a model. If the list fails to load, save the default and choose another model later. For an API provider, configure the key and model, then click **Save and test connection**.
3. **Refine a draft.** Leave the cursor in the input and press the default `Ctrl+Alt+R` shortcut. The suggestion appears in the popup as the model generates it. After the complete suggestion passes validation, edit it if needed, use `Shift+Enter` for a line break, and press `Enter` or click **Apply refinement** to write it back. Press `Esc` to keep the original.

Switching apps cancels the current refinement. After editing the original draft, use the shortcut again for a fresh suggestion. Customize the shortcut or enable Windows sign-in startup in **Settings → General**.

Drag the grip at the top center to move the popup. The popup grows or shrinks to fit the suggested text as you edit. It scrolls when the text exceeds the display's available height.

When the input exposes the caret and selection, the shortcut refines selected text first. With no selection, it refines from the last successful Apply in that input to the caret. Press the shortcut again at that same position to refine the previously applied range. It uses the current paragraph on first use or when it can no longer verify that position. Positions last for the current Synumi session. In editors that only expose a readable selection, copy the suggestion and paste it manually.

### Interface language and theme

Synumi follows the system language by default, with English as the fallback. Choose a language in **Settings → General → Interface language** to save and apply it immediately. The draft language is a separate setting.

Choose **Follow system**, **Light**, or **Dark** in **Settings → General → Interface theme**. The choice saves immediately and applies to Settings, Review, the shortcut guide, and the tray menu. Synumi follows the Windows app appearance by default.

### Supported inputs and privacy

Synumi works with Windows inputs that expose verifiable plain-text reads and writes. This includes editable web autocomplete fields such as Google Search, native text fields, and compatible Codex drafts in VS Code.

In Windows Terminal, drag to select the text and use the same shortcut. Multiline selections have their trailing spaces trimmed while preserving line breaks and indentation. When the suggestion is ready, press `Enter` or select **Copy suggestion**. The popup closes after copying so you can paste the result manually.

The shortcut reads the focused input first. If the input cannot be read, the shortcut checks for clipboard text copied in the 15 seconds before the keypress. It starts refining that text immediately when available, or prompts you to copy text and try again.

You can edit the clipboard suggestion, press `Enter` or choose **Copy suggestion**, and paste it into the original app.

The text selected for refinement is sent to your configured model provider. Compatible plain-text fields that only expose their full value still use whole-field refinement. Edits you make in the suggestion popup stay on your computer.

### Build from source

On Windows with the Tauri prerequisites installed, run this command from the repository root.

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

The portable executable includes the refinement engine and the Windows input connector. It uses the system WebView2 Runtime. Right-click the Synumi tray icon and choose **Settings**. [Windows build and test guide](frontend/ui/tauri/README.md)

### Architecture

| Location | Responsibility |
| --- | --- |
| `frontend/ui/tauri/` | Windows and macOS menus, shortcuts, interface, and explicit Apply flow. |
| `frontend/platforms/windows/` | Capture, verification and writeback for supported focused Windows inputs. |
| `frontend/platforms/macos/` | Capture, verification and writeback for supported macOS inputs, plus pasteboard and Keychain integration. |
| `backend/src/` | Draft refinement, protected-content validation, model settings and requests. |

Tauri handles refinement in the main executable. Each model request contains the current draft and editing instructions. The app verifies code, inline literals, URLs, paths and Markdown structure before accepting a suggestion. The model preserves the draft's meaning, constraints and certainty.

### Migrating from older versions

The Codex submission hook, app-server adapter and standalone review service have been retired. If you registered a hook manually or pointed Codex to the adapter, remove the old hook registration or restore the native Codex executable path, then use the desktop shortcut. Existing history databases stay on disk.

### Validation

Run from the repository root.

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

Tests use synthetic drafts, fake providers, temporary settings and loopback services. The Windows guide describes validation with a local test provider and a supported input.

The current popup follows the layout of the [split Review design](prototypes/review-card/split-review.html).

## 繁體中文

**讓寫給程式設計助理的英文提示詞更清楚。**

Synumi 是一款 桌面工具，用來潤飾正在撰寫的英文提示詞。按下快速鍵，原輸入框旁便會出現建議。你可以編輯並套用建議，再回到原應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

### 範例

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**潤飾後**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

### 快速開始

以下步驟以 Windows x64 為例。搭載 Apple 晶片的 Mac 可從選單列開啟 Synomi 設定，預設快速鍵為 **⌘⌥R**。 [macOS 使用與建置指南](frontend/ui/tauri/README.macos.md)

1. **啟動 Synumi。** 解壓縮整個 Windows x64 可攜版 ZIP，執行 `word-refiner-tauri.exe`。首次執行會顯示快速鍵指南，介紹游標、選取範圍和剪貼簿三種用法。之後可在系統匣內選擇 **如何潤飾** 再次查看。
2. **設定模型。** 以滑鼠右鍵點擊 Windows 系統匣中的 Synumi 圖示，開啟 **設定 → 模型服務**。連結 ChatGPT 帳號並允許使用方案額度後，從目前帳號的可用清單選擇模型。清單暫時無法載入時，可以先儲存預設模型，之後再選擇其他模型。使用 API 供應商時，設定金鑰及模型，再點擊 **儲存並測試連線**。
3. **潤飾草稿。** 將游標留在輸入框中，按預設快速鍵 `Ctrl+Alt+R`。浮動視窗會隨模型回傳逐步顯示建議。完整建議通過驗證後，可編輯建議、用 `Shift+Enter` 換行，再按 `Enter` 或點擊 **套用潤飾** 寫回原輸入框。按 `Esc` 保留原稿。

切換到其他應用程式會取消目前的潤飾。修改原草稿後，可再次按快速鍵取得新建議。若要自訂快速鍵，或設定登入 Windows 時啟動，請開啟 **設定 → 一般**。

按住浮動視窗頂端中央的短橫條就能移動視窗。視窗會依建議的長度自動調整高度，只有文字超出螢幕可用高度時才需要捲動。

輸入框能提供游標位置時，快速鍵優先潤飾選取的文字。沒有選取範圍時，從同一輸入框上次成功套用的位置潤飾到游標。游標仍在該位置時，再按快速鍵會重新潤飾上次套用的範圍。首次使用或舊位置失效時，潤飾目前段落。位置保存在這次 Synumi 工作階段中。只能讀取選取範圍的編輯器可以複製建議後手動貼上。

### 介面語言和主題

Synumi 預設跟隨系統語言，系統語言不受支援時改用英文。可在 **設定 → 一般 → 介面語言** 中切換，選擇會立即儲存。介面語言與草稿的目標語言分開設定。

在 **設定 → 一般 → 介面主題** 中選擇跟隨系統、亮色或暗色。切換會立即儲存並套用到設定、潤飾浮動視窗、快速鍵指南和系統匣選單。預設跟隨 Windows 的應用程式外觀。

### 支援範圍與隱私

Synumi 支援 Windows 上可驗證讀寫的純文字輸入欄位，包括 Google 搜尋框等可編輯的網頁自動完成欄位、原生文字欄位，以及相容的 VS Code Codex 草稿欄位。

在 Windows Terminal 中，拖選要潤飾的文字，再按同一個快速鍵。跨行選取會清除行尾空格，並保留換行與縮排。建議就緒後按 `Enter` 或點擊 **複製建議**，複製成功後浮動視窗會關閉，你可以手動貼上。

快速鍵先讀取目前的輸入欄位。只有讀不到時，才嘗試讀取按鍵前 15 秒內複製的剪貼簿文字。有可用文字就直接開始潤飾，否則提示先複製文字再按快速鍵。

剪貼簿潤飾的建議可以繼續編輯。按 `Enter` 或點選 **複製建議** 後，可以回到原應用程式貼上。

本次處理的文字會送往你設定的模型服務。只能讀取整個欄位的純文字輸入框仍會潤飾整個欄位。在浮動視窗手動編輯的內容留在本機。

### 從原始碼建置

在已滿足 Tauri 開發需求的 Windows 環境中，從存放庫根目錄執行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

可攜版將潤飾邏輯和 Windows 輸入欄位連接器編入主程式，並使用系統 WebView2 Runtime。以滑鼠右鍵點擊 Synumi 系統匣圖示可開啟設定。 [Windows 建置與測試指南](frontend/ui/tauri/README.md)

### 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 與 macOS 的選單、快速鍵、介面和手動套用流程。 |
| `frontend/platforms/windows/` | 讀取、驗證和寫回 Windows 中受支援的焦點輸入欄位。 |
| `frontend/platforms/macos/` | 讀取、驗證和寫回 macOS 中受支援的焦點輸入欄位，並整合剪貼簿和鑰匙圈。 |
| `backend/src/` | 草稿潤飾、受保護內容驗證、模型設定和請求。 |

Tauri 在主程式中處理潤飾請求。模型只會收到本次草稿和編輯指示。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

### 從舊版移轉

舊版 Codex 提交掛鉤、app-server 配接器和獨立審閱服務已停用。若曾手動註冊掛鉤或將 Codex 執行檔路徑指向舊配接器，請移除舊註冊或將路徑還原成原生 Codex 程式，再使用桌面快速鍵。既有歷史資料庫會留在本機。

### 驗證

從存放庫根目錄執行。

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

測試使用合成草稿、模擬服務、暫存設定和回送服務。Windows 指南說明如何使用本機測試服務和支援的輸入框驗證。

目前的浮動視窗沿用了[分區審閱設計](prototypes/review-card/split-review.html)的版面配置。
