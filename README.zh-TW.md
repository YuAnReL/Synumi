# Synumi

[English](README.md) · [简体中文](README.zh-CN.md)

**在原本的應用程式裡潤飾和翻譯草稿。**

Synumi 是一款桌面工具，可以潤飾英文程式設計提示詞和日常訊息。按下快速鍵，原輸入框旁便會出現建議。你可以繼續編輯，滿意後套用，再回到原本的應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## 功能示範

### 潤飾程式設計提示詞

建議改善了措辭，並保留 `loadConfig()` 和 `.env`。

![在 macOS 上，Synumi 為程式設計提示詞提供更清楚的寫法，保留程式碼和檔名。](design/demos/refine-draft.gif)

### 翻譯聊天訊息

在 **設定 → 一般 → 潤飾** 中開啟 **轉換成目標語言**，將目標語言設為 **简体中文**，再點選 **儲存一般設定**。示範中，先複製英文聊天訊息，再按快速鍵翻譯。選擇 **複製建議** 即可使用譯文。

![在 macOS 上，Synumi 將複製的英文聊天訊息翻譯成簡體中文，並提供複製建議。](design/demos/translate-message.gif)

## 快速開始

**下載 Synumi 0.1.0 預覽版 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [所有版本](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **啟動可攜版。** 完整解壓縮 Windows x64 ZIP，執行 `word-refiner-tauri.exe`。Synumi 使用系統的 WebView2 Runtime。若系統缺少它，請安裝 Evergreen Runtime。 [Microsoft WebView2 下載](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **設定模型。** 在工作列通知區域中的 Synumi 圖示上按滑鼠右鍵，開啟 **設定 → 模型服務**。同一選單的 **如何潤飾** 是兩頁指南，先說明如何設定模型和選擇潤飾或翻譯，再介紹如何使用快速鍵。
3. **潤飾草稿。** 將游標放在受支援的輸入框內，或選取文字，再按 **Ctrl+Alt+R**。建議就緒後可以繼續編輯，按 **Enter** 或點選 **套用潤飾** 寫回。

原生文字欄位、VS Code 中相容的 Codex 草稿欄位，以及 Google 搜尋框等可編輯的網頁自動完成欄位支援直接寫回。在 Windows Terminal 中，先選取文字再按快速鍵，然後選擇 **複製建議** 並貼到需要的位置。 [Windows 使用指南（英文）](frontend/ui/tauri/README.md)

### macOS (Apple Silicon)

1. **安裝到 macOS 13 或更新版本。** 打開 Apple 晶片版 DMG，將 **Synumi** 拖進 **應用程式**，再從那裡啟動。
2. **設定模型。** 點選選單列的 Synumi 圖示，開啟 **設定 → 模型服務**。同一選單也可以開啟兩頁的 **如何潤飾** 指南。
3. **允許存取目前的輸入欄位。** 在 **設定 → 一般 → 輔助使用** 中點選 **打開系統設定**，進入 **隱私權與安全性 → 輔助使用** 並啟用 Synumi。若清單上沒有 Synumi，從 **應用程式** 加入，再回到 Synumi 點選 **重新檢查**。
4. **潤飾草稿。** 將游標放在受支援的輸入框內，或選取文字，再按 **⌘⌥R**。受支援的原生文字欄位可以 **套用潤飾**。可讀取的網頁欄位支援 **複製建議**，再用 **⌘V** 貼上。

[macOS 使用指南（英文）](frontend/ui/tauri/README.macos.md)

### 選擇模型服務

- **ChatGPT 帳號。** 連結帳號並允許使用方案額度，從該帳號的清單選擇模型，再點選 **儲存模型服務**。如果清單載入失敗，可以先儲存預設模型，或點選 **重新整理模型清單** 再試一次。
- **API 供應商。** 填入模型 ID 和 API 金鑰，再點選 **儲存並測試連線**。

## 處理草稿

- **選擇潤飾範圍。** 快速鍵優先處理選取的文字。輸入欄位有提供游標位置時，首次使用會處理目前的段落，之後可以從上次通過驗證的套用位置繼續處理。只能讀取整個欄位的輸入框會處理整份草稿。
- **使用剪貼簿。** Synumi 讀不到目前的輸入欄位時，先複製文字，在 15 秒內按快速鍵。建議可以繼續編輯，選擇 **複製建議** 後手動貼上。macOS 可能會詢問是否允許讀取剪貼簿。
- **確認後再套用。** 浮動視窗會逐步顯示建議。建議就緒後，按 **Shift+Enter** 換行，按 **Enter** 依提示套用或複製。按 **Esc** 或切換應用程式即可取消。修改原稿後，可以再按快速鍵取得新建議。

## 設定和隱私

在 **設定 → 一般** 中可以切換介面語言和主題、自訂快速鍵，或開啟登入時啟動。在 **潤飾** 中可以選擇寫作風格或翻譯目標語言。關閉語言轉換時，Synumi 只潤飾英文，其他語言維持原樣。

在 **潤飾風格** 中選擇 **公司級別友善**，然後點選 **儲存一般設定**。這個風格會淡化抱怨和指責，用積極、主動的方式表達回饋，同時保留實際問題、請求和截止時間。

在 **潤飾風格** 中選擇 **自訂風格**，填寫想要的措辭和語氣，然後點選 **儲存一般設定**。例如，可以寫「使用短句，語氣平和直接」。開啟語言轉換時，翻譯也會參考這段說明。切換風格後，Synumi 會保留已儲存的說明。

Synumi 會將本次處理的文字傳送給你設定的模型服務。選用 **自訂風格** 時，風格說明會隨草稿一起傳送。手動編輯建議的內容會留在本機。

## 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 與 macOS 的選單、快速鍵、介面和手動套用流程。 |
| `frontend/platforms/windows/` | 讀取、驗證和寫回 Windows 中受支援的焦點輸入欄位。 |
| `frontend/platforms/macos/` | 讀取、驗證和寫回 macOS 中受支援的焦點輸入欄位，並整合剪貼簿和鑰匙圈。 |
| `backend/src/` | 草稿潤飾、受保護內容驗證、模型設定和請求。 |

Tauri 在主程式中處理潤飾請求。模型只會收到本次草稿和編輯指示。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

## 從原始碼建置和測試

[Windows 建置與測試指南（英文）](frontend/ui/tauri/README.md#build-and-package) · [macOS 建置與測試指南（英文）](frontend/ui/tauri/README.macos.md#build-and-package)

## 授權條款

Synumi 原始碼採用 [Apache License 2.0](LICENSE)。圖示和其他美術資源的著作權及 fork 建置時的替換要求請見[英文版權聲明](NOTICE)。
