# Synumi

[English](README.md) · [简体中文](README.zh-CN.md)

**在原本的應用程式裡潤飾和翻譯草稿。**

Synumi 是一款桌面工具，可以潤飾英文程式設計提示詞和日常訊息。從工作流程清單選擇「潤飾文字」，原輸入框旁便會出現建議。你可以繼續編輯，滿意後套用，再回到原本的應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

[Windows](#windows-x64) · [macOS](#macos-apple-silicon)

## 功能示範

### 潤飾程式設計提示詞

建議改善了措辭，並保留 `loadConfig()` 和 `.env`。

![在 macOS 上，Synumi 為程式設計提示詞提供更清楚的寫法，保留程式碼和檔名。](design/demos/refine-draft.gif)

### 翻譯聊天訊息

在 **Dashboard → 工作流程 → 潤飾文字 → 工作流程參數** 中開啟 **轉換成目標語言**，將目標語言設為 **简体中文**，再點選 **固化工作流程**。示範中，先複製英文聊天訊息，再按快速鍵翻譯。選擇 **複製建議** 即可使用譯文。

![在 macOS 上，Synumi 將複製的英文聊天訊息翻譯成簡體中文，並提供複製建議。](design/demos/translate-message.gif)

## 快速開始

**下載 Synumi 0.1.0 預覽版 2** · [Windows x64 ZIP](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-windows-x64.zip) · [macOS Apple Silicon DMG](https://github.com/YuAnReL/Synumi/releases/download/v0.1.0-preview.2/Synumi-v0.1.0-preview.2-macos-arm64.dmg) · [所有版本](https://github.com/YuAnReL/Synumi/releases)

### Windows (x64)

1. **啟動可攜版。** 完整解壓縮 Windows x64 ZIP，執行 `word-refiner-tauri.exe`。Synumi 使用系統的 WebView2 Runtime。若系統缺少它，請安裝 Evergreen Runtime。 [Microsoft WebView2 下載](https://developer.microsoft.com/microsoft-edge/webview2/#download-section)
2. **設定模型。** 在工作列通知區域中的 Synumi 圖示上按滑鼠右鍵，開啟 **Dashboard → 模型服務**。同一選單的 **如何潤飾** 是兩頁指南，先說明如何設定模型和選擇潤飾或翻譯，再介紹如何使用快速鍵。
3. **潤飾草稿。** 將游標放在受支援的輸入框內，或選取文字。按 **Ctrl+Alt+R**，在工作流程清單中選擇「潤飾文字」。建議就緒後可以繼續編輯，按 **Enter** 或點選 **套用潤飾** 寫回。

原生文字欄位、VS Code 中相容的 Codex 草稿欄位，以及 Google 搜尋框等可編輯的網頁自動完成欄位支援直接寫回。在 Windows Terminal 中，先選取文字，再從清單執行「潤飾文字」，然後選擇 **複製建議** 並貼到需要的位置。 [Windows 使用指南（英文）](frontend/README.md)

### macOS (Apple Silicon)

1. **安裝到 macOS 13 或更新版本。** 打開 Apple 晶片版 DMG，將 **Synumi** 拖進 **應用程式**，再從那裡啟動。
2. **設定模型。** 點選選單列的 Synumi 圖示，開啟 **Dashboard → 模型服務**。同一選單也可以開啟兩頁的 **如何潤飾** 指南。
3. **允許存取目前的輸入欄位。** 在 **Dashboard → 一般 → 輔助使用** 中點選 **打開系統設定**，進入 **隱私權與安全性 → 輔助使用** 並啟用 Synumi。若清單上沒有 Synumi，從 **應用程式** 加入，再回到 Synumi 點選 **重新檢查**。
4. **潤飾草稿。** 將游標放在受支援的輸入框內，或選取文字。按 **⌘⌥⇧空白鍵** 開啟工作流程清單，再選擇「潤飾文字」。受支援的原生文字欄位可以 **套用潤飾**。可讀取的網頁欄位支援 **複製建議**，再用 **⌘V** 貼上。

[macOS 使用指南（英文）](frontend/README.macos.md)

### 選擇模型服務

- **ChatGPT 帳號。** 連結帳號並允許使用方案額度，從該帳號的清單選擇模型，再點選 **儲存模型服務**。如果清單載入失敗，可以先儲存預設模型，或點選 **重新整理模型清單** 再試一次。
- **API 供應商。** 填入模型 ID 和 API 金鑰，再點選 **儲存並測試連線**。

## 處理草稿

- **選擇潤飾範圍。** 「潤飾文字」優先處理選取的文字。輸入欄位有提供游標位置時，首次使用會處理目前的段落，之後可以從上次通過驗證的套用位置繼續處理。只能讀取整個欄位的輸入框會處理整份草稿。
- **使用剪貼簿。** Synumi 讀不到目前的輸入欄位時，先複製文字，在 15 秒內開啟工作流程清單，再選擇「潤飾文字」。建議可以繼續編輯，選擇 **複製建議** 後手動貼上。macOS 可能會詢問是否允許讀取剪貼簿。
- **確認後再套用。** 浮動視窗會逐步顯示建議。建議就緒後，按 **Shift+Enter** 換行，按 **Enter** 依提示套用或複製。按 **Esc** 或切換應用程式即可取消。修改原稿後，可以重新執行工作流程來取得新建議。

## 設定和隱私

在 Windows 按 **Ctrl+Alt+R**，或在 macOS 按 **⌘⌥⇧空白鍵**，即可打開工作流程清單。選擇輸入符合條件的工作流程即可執行，點選灰色項目可查看原因。可在 **Dashboard → 一般** 變更清單快速鍵。

「開啟輸入表單」中的工作流程會在你選取後接收文字、圖片或媒體檔案。需要在執行時手動提供資料，可以請 Agent 產生輸入表單，填好後按「執行」。

在 **Dashboard → 一般** 中可以切換介面語言和主題，或開啟登入時啟動。工作流程預設從清單啟動。若要新增或移除直接啟動快速鍵，在 Dashboard 開啟該工作流程，編輯 **直接啟動快速鍵（選填）**，再點選 **固化工作流程**。內建的 **潤飾文字** 工作流程還能設定寫作風格和翻譯目標語言。關閉語言轉換時，Synumi 只潤飾英文，其他語言維持原樣。

開啟任一已儲存的工作流程，即可在 **工作流程參數** 調整它公開的設定。可以請 Agent 把摘要長度、輸出格式等常變更的設定做成參數。用選好的參數試跑，再點選 **固化工作流程**，下次執行就會使用這組設定。

在工作流程編輯頁，可以用同一個輸入框描述需求、提出修改或排查執行失敗。有合適的範例時，Agent 會自動試跑，並顯示驗證過的路徑和結果。滿意後點選 **固化工作流程**，即可從清單執行新版。

也可以把 Synumi 工作流程 Skill 交給其他 Agent，讓它產生 `.synumi` 檔案，再從 **Dashboard → 工作流程 → 匯入** 開啟。 [Synumi 工作流程 Skill](skills/synumi-workflow/SKILL.md)

在 **Dashboard → 工作流程 → 資料入口** 選擇文字、圖片或音訊，再選擇取得方式來試取資料。工作流程的 Input 指令碼決定讀取哪些入口。可在 **輸入設定 → 取得診斷** 查看最近一次輸入檢查中缺少的模態和未符合的條件。

選擇 **資料入口 → 圖片 → 螢幕截圖**，框選螢幕上的範圍。你可以裁切、用畫筆塗畫、加入箭頭和矩形，再選擇 **複製圖片** 或 **儲存 PNG**。如果互動式表單的圖片欄位提供 **螢幕截圖**，可以選擇 **使用此圖** 回填，預覽確認後選擇 **執行**。

需要只讀取選取範圍時，直接請 Agent 使用「選取的文字」。需要固定檔案時，在工作流程對話中按 **附加固定輸入檔案** 並描述何時使用它。Agent 會將檔案綁定到草稿，供試取資料和固化。

含 npm 相依套件的工作流程匯入後，先選擇 **準備相依套件** 再試跑。Synumi 依照鎖定檔取得相容的 JavaScript ES 模組，儲存到本機快取，再用 QuickJS 執行。 [使用 npm 相依套件的統計範例](skills/synumi-workflow/assets/statistics/workflow.json)

在 **潤飾風格** 中選擇 **公司級別友善**，然後點選 **固化工作流程**。這個風格會淡化抱怨和指責，用積極、主動的方式表達回饋，同時保留實際問題、請求和截止時間。

選擇 **自訂風格**，用不超過 1,000 個字元描述你偏好的用詞和語氣，然後點選 **固化工作流程**。切換到預設風格後，仍可在切回自訂風格時使用原本的描述。

Synumi 會將本次處理的文字傳送給你設定的模型服務。手動編輯建議的內容會留在本機。

## 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/renderer/`、`frontend/workflow-graph/` | WebView 介面和工作流程畫布。 |
| `frontend/src-tauri/` | Windows 與 macOS 桌面宿主，負責選單、快速鍵和手動套用。 |
| `frontend/platforms/windows/` | 讀取、驗證和寫回 Windows 中受支援的焦點輸入欄位。 |
| `frontend/platforms/macos/` | 讀取、驗證和寫回 macOS 中受支援的焦點輸入欄位，並整合剪貼簿和鑰匙圈。 |
| `backend/src/` | 草稿潤飾、受保護內容驗證、模型設定和請求。 |

Tauri 在主程式中處理潤飾請求。模型只會收到本次草稿和編輯指示。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

## 從原始碼建置和測試

[Windows 建置與測試指南（英文）](frontend/README.md#build-and-package) · [macOS 建置與測試指南（英文）](frontend/README.macos.md#build-and-package)

## 授權條款

Synumi 原始碼採用 [Apache License 2.0](LICENSE)。圖示和其他美術資源的著作權及 fork 建置時的替換要求請見[英文版權聲明](NOTICE)。
