# Synomi

[English](README.en.md) · [简体中文](../../README.md) · **繁體中文**

**讓寫給程式設計助理的英文提示詞更清楚。**

Synumi 是一款 Windows 桌面工具，用來潤飾正在撰寫的英文提示詞。按下快速鍵，原輸入框旁便會出現建議。你可以編輯並套用建議，再回到原應用程式送出。

Synumi 會改善文法和措辭，保留你的原意、語氣和要求，也會保留草稿中的程式碼、路徑、連結和 Markdown 格式。

## 範例

**原稿**

> Can you check why `loadConfig()` fail when `.env` is not exist? Please only explain the cause for now.

**潤飾後**

> Can you check why `loadConfig()` fails when `.env` is missing? Please only explain the cause for now.

## 快速開始

1. **啟動 Synumi。** 解壓縮整個 Windows x64 可攜版 ZIP，執行 `word-refiner-tauri.exe`。首次執行會顯示快速鍵指南，之後可在系統匣內選擇 **如何潤飾** 再次查看。
2. **設定模型。** 以滑鼠右鍵點擊 Windows 系統匣中的 Synumi 圖示，開啟 **設定 → 模型服務**。 連結 ChatGPT 帳號，或選擇 API 供應商並輸入金鑰。選擇模型後，點擊 **儲存模型服務**。
3. **潤飾草稿。** 將游標留在輸入框中，按預設快速鍵 `Ctrl+Alt+R`。在浮動視窗檢查或編輯建議，點擊紫色龍貓按鈕 **套用潤飾**，或按 `Ctrl+Enter` 寫回原輸入框。若要保留原稿，在浮動視窗按 `Esc`。

切換到其他應用程式會取消目前的潤飾。修改原草稿後，可再次按快速鍵取得新建議。若要自訂快速鍵，或設定登入 Windows 時啟動，請開啟 **設定 → 一般**。

## 介面語言

Synumi 預設跟隨系統語言，系統語言不受支援時改用英文。可在 **設定 → 一般 → 介面語言** 中切換，選擇會立即儲存。介面語言與草稿的目標語言分開設定。

## 支援範圍與隱私

Synumi 支援 Windows 上的 VS Code Codex 輸入框，以及相容的瀏覽器表單和標準文字欄位。應用程式會驗證欄位是否可讀寫。 [輸入框支援說明](../../docs/2026-10-18-focused-inputs.md)

目前的草稿會送往你設定的模型服務。在浮動視窗手動編輯的內容留在本機。

## 從原始碼建置

在已滿足 Tauri 開發需求的 Windows 環境中，從存放庫根目錄執行以下命令。

```powershell
cargo build --locked --release --manifest-path frontend/ui/tauri/src-tauri/Cargo.toml
```

在存放庫根目錄使用 Windows 原生 Python 3.10 以上版本啟動從原始碼建置的程式。可攜版隨附 Python 和潤飾檔案，並使用系統 WebView2 Runtime。也可執行 `Settings.cmd` 直接開啟設定。 [Windows 建置與測試指南](../../frontend/ui/tauri/README.md)

## 專案架構

| 位置 | 職責 |
| --- | --- |
| `frontend/ui/tauri/` | Windows 系統匣、快速鍵、WebView2 介面和手動套用流程。 |
| `frontend/platforms/windows/` | 原生輸入框的讀取、驗證和寫入，含 Codex 專用設定。 |
| `backend/api/refine_draft.py`, `backend/api/model_settings.py` | 草稿潤飾、執行條件檢查和模型設定。 |
| `backend/refinement/`, `backend/providers/` | 受保護內容驗證、編輯指示和隔離的模型呼叫。 |
| `backend/storage/`, `backend/reviews/` | 歷史記錄、儲存的建議和舊版核准記錄。 |
| `frontend/adapters/codex/`, `hooks/`, `contracts/` | 舊版 Codex 相容入口和審閱中繼資料。 |
| `backend/api/review-server.js`, `frontend/shared/review_client.py` | 經身分驗證的舊版審閱傳輸，由獨立主機提供明確的審閱決策回呼。 |

Tauri 透過私人通道將草稿交給原生 Python 背景程序。模型請求與存放庫、工具和原始對話隔離。接受建議前會驗證程式碼、行內常值、URL、路徑和 Markdown 結構。模型必須保留原意、限制和確定程度。

桌面應用程式內建 Codex 專用連線。舊版 VS Code 整合的歷史可參考以下記錄。 [擴充功能停用記錄](../../docs/2026-10-25-remove-vscode-extension.md)

## 相容性與歷史記錄

以下啟動入口仍可使用。

```sh
python3 hooks/word_refiner.py --help
python3 -m hooks.word_refiner --help
python3 hooks/codex_adapter.py --version
```

專案保留舊版掛鉤、擷取和 app-server 的命令列引數與歷史記錄格式。需要審閱的提交在審閱服務無法使用時會被阻擋。配接器原樣轉送回應，並尋找原生 Codex 執行檔，可用 `codex_path` 指定路徑。若要在提交時潤飾，請設定 API 供應商並在掛鉤或配接器的程序環境中提供金鑰。

若要讓桌面快速鍵與已註冊的舊版掛鉤或配接器並存，請在專案模型設定中保留 `"interaction_mode": "shortcut"`。 [舊版安裝清理記錄](../../docs/2026-10-18-legacy-plugin-cleanup.md)

擷取的訊息留在 Git 忽略的 `data/` 目錄。可在本機檢視歷史記錄。

```sh
python3 hooks/word_refiner.py messages
python3 hooks/word_refiner.py messages --limit 100 --session YOUR_SESSION_ID
```

舊版除錯擷取需透過 `debug` 主動啟用。請勿將擷取的草稿、快照、認證資料、資料庫或產生的套件提交到版本控制。

## 驗證

從存放庫根目錄執行。

```sh
python3 -m unittest discover -s tests -v
node --test tests/review-server.test.js
node --test frontend/ui/tauri/test/bridge.test.cjs frontend/ui/tauri/test/tray.test.cjs
```

測試使用合成草稿、模擬服務、暫存資料庫和回送服務。Windows 指南說明如何使用本機測試服務和支援的輸入框驗證。

目前的浮動視窗採用[分區審閱設計](../../prototypes/review-card/split-review.html)。帶日期的報告和 [審閱卡片原型](../../prototypes/review-card/README.md) 記錄早期版本，可能提及已停用的元件。
