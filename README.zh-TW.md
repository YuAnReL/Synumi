# Synumi

[English](README.md) · [简体中文](README.zh-CN.md)

**讓寫給程式設計助理的英文提示詞更清楚。**

Synumi 是一款 桌面工具，用來潤飾正在撰寫的英文提示詞。按下快速鍵，原輸入框旁便會出現建議。你可以編輯並套用建議，再回到原應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

## 範例

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**潤飾後**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## 快速開始

以下步驟以 Windows x64 為例。搭載 Apple 晶片的 Mac 可從選單列開啟 Synomi 設定，預設快速鍵為 **⌘⌥R**。 [macOS 使用與建置指南](frontend/ui/tauri/README.macos.md)

1. **啟動 Synumi。** 解壓縮整個 Windows x64 可攜版 ZIP，執行 `word-refiner-tauri.exe`。首次執行會顯示快速鍵指南，介紹游標、選取範圍和剪貼簿三種用法。之後可在系統匣內選擇 **如何潤飾** 再次查看。
2. **設定模型。** 以滑鼠右鍵點擊 Windows 系統匣中的 Synumi 圖示，開啟 **設定 → 模型服務**。連結 ChatGPT 帳號並允許使用方案額度後，從目前帳號的可用清單選擇模型。清單暫時無法載入時，可以先儲存預設模型，之後再選擇其他模型。使用 API 供應商時，設定金鑰及模型，再點擊 **儲存並測試連線**。
3. **潤飾草稿。** 將游標留在輸入框中，按預設快速鍵 `Ctrl+Alt+R`。浮動視窗會隨模型回傳逐步顯示建議。完整建議通過驗證後，可編輯建議、用 `Shift+Enter` 換行，再按 `Enter` 或點擊 **套用潤飾** 寫回原輸入框。按 `Esc` 保留原稿。

切換到其他應用程式會取消目前的潤飾。修改原草稿後，可再次按快速鍵取得新建議。若要自訂快速鍵，或設定登入 Windows 時啟動，請開啟 **設定 → 一般**。

按住浮動視窗頂端中央的短橫條就能移動視窗。視窗會依建議的長度自動調整高度，只有文字超出螢幕可用高度時才需要捲動。

輸入框能提供游標位置時，快速鍵優先潤飾選取的文字。沒有選取範圍時，從同一輸入框上次成功套用的位置潤飾到游標。游標仍在該位置時，再按快速鍵會重新潤飾上次套用的範圍。首次使用或舊位置失效時，潤飾目前段落。位置保存在這次 Synumi 工作階段中。只能讀取選取範圍的編輯器可以複製建議後手動貼上。

## 介面語言和主題

Synumi 預設跟隨系統語言，系統語言不受支援時改用英文。可在 **設定 → 一般 → 介面語言** 中切換，選擇會立即儲存。介面語言與草稿的目標語言分開設定。

在 **設定 → 一般 → 介面主題** 中選擇跟隨系統、亮色或暗色。切換會立即儲存並套用到設定、潤飾浮動視窗、快速鍵指南和系統匣選單。預設跟隨 Windows 的應用程式外觀。

## 支援範圍與隱私

Synumi 支援 Windows 上可驗證讀寫的純文字輸入欄位，包括 Google 搜尋框等可編輯的網頁自動完成欄位、原生文字欄位，以及相容的 VS Code Codex 草稿欄位。

在 Windows Terminal 中，拖選要潤飾的文字，再按同一個快速鍵。跨行選取會清除行尾空格，並保留換行與縮排。建議就緒後按 `Enter` 或點擊 **複製建議**，複製成功後浮動視窗會關閉，你可以手動貼上。

快速鍵先讀取目前的輸入欄位。只有讀不到時，才嘗試讀取按鍵前 15 秒內複製的剪貼簿文字。有可用文字就直接開始潤飾，否則提示先複製文字再按快速鍵。

剪貼簿潤飾的建議可以繼續編輯。按 `Enter` 或點選 **複製建議** 後，可以回到原應用程式貼上。

本次處理的文字會送往你設定的模型服務。只能讀取整個欄位的純文字輸入框仍會潤飾整個欄位。在浮動視窗手動編輯的內容留在本機。

## 從原始碼建置

在已滿足 Tauri 開發需求的 Windows 環境中，從存放庫根目錄執行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

可攜版將潤飾邏輯和 Windows 輸入欄位連接器編入主程式，並使用系統 WebView2 Runtime。以滑鼠右鍵點擊 Synumi 系統匣圖示可開啟設定。 [Windows 建置與測試指南](frontend/ui/tauri/README.md)

## 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 與 macOS 的選單、快速鍵、介面和手動套用流程。 |
| `frontend/platforms/windows/` | 讀取、驗證和寫回 Windows 中受支援的焦點輸入欄位。 |
| `frontend/platforms/macos/` | 讀取、驗證和寫回 macOS 中受支援的焦點輸入欄位，並整合剪貼簿和鑰匙圈。 |
| `backend/src/` | 草稿潤飾、受保護內容驗證、模型設定和請求。 |

Tauri 在主程式中處理潤飾請求。模型只會收到本次草稿和編輯指示。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

## 從舊版移轉

舊版 Codex 提交掛鉤、app-server 配接器和獨立審閱服務已停用。若曾手動註冊掛鉤或將 Codex 執行檔路徑指向舊配接器，請移除舊註冊或將路徑還原成原生 Codex 程式，再使用桌面快速鍵。既有歷史資料庫會留在本機。

## 驗證

從存放庫根目錄執行。

```sh
cargo test --locked --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

測試使用合成草稿、模擬服務、暫存設定和回送服務。Windows 指南說明如何使用本機測試服務和支援的輸入框驗證。

目前的浮動視窗沿用了[分區審閱設計](prototypes/review-card/split-review.html)的版面配置。
