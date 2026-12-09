# 逆水寒台服官網福利工具

`nsh-tw-web-benefits` 每天自動完成《逆水寒》台服官網的免費福利：週三小確幸簽到、會員中心禮包與登入獎勵，以及二週年活動的任務獎勵和每日抽獎（每天投入已有的抽獎券，張數 1～5 可設定，預設 5 張）。

工具以 Rust 撰寫，分成兩個程式：

- **桌面程式 `nsh-benefits-app`**：有視窗介面，關閉後縮到系統匣，每個活動依各自設定的時間每天自動執行（預設台北時間 00:10）。一般玩家用這個就好。
- **指令列工具 `nsh-benefits`**：給 Hermes 等 Agent 排程或沒有桌面的 Linux 主機使用。

兩者共用同一份登入資料，不需要 Python、MCP 或 Agent。登入、驗證碼與角色綁定都由你在瀏覽器親手完成，工具只保存綁定後網站發出的登入憑證。

## 它會處理什麼

| 活動 | 自動處理 | 需要你自己完成 |
|---|---|---|
| [週三小確幸](https://www.swordofjustice.com/h5/20260722/officialwebfasthmt/#/) | 今日簽到 | 無 |
| [VIP 會員中心](https://www.swordofjustice.com/h5/20260424/vip/index.html#/) | 已解鎖的日、週、月、賽季禮包與累計登入獎勵 | 達成解鎖條件 |
| [二週年活動](https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/)（至 2027-01-15） | 已完成的個人、組隊任務獎勵與個人里程碑；每日投入 1～5 張抽獎券（預設 5 張） | 遊戲內任務、預約、組隊、手機綁定 |

每一項都會先查詢狀態，可以領才送出，送出後再查一次確認。網站回應不明時會停止，不會重送，避免重複領取或重複投入。

## 下載

到 [GitHub Releases](https://github.com/MoLinOwO/nsh-tw-web-benefits/releases) 下載：

| 平台 | 檔案 | 內容 |
|---|---|---|
| Windows x64 | `nsh-benefits-windows-x64.zip` | `nsh-benefits-app.exe`、`nsh-benefits.exe` |
| Linux x64 | `nsh-benefits-linux-x64.tar.gz` | `nsh-benefits-app`、`nsh-benefits` |

同一個 Release 也附上單獨的執行檔（例如 `nsh-benefits-app-windows-x64.exe`）與 `SHA256SUMS-*.txt`，這些是給自動更新用的，一般下載壓縮檔即可。

綁定時需要電腦上有 Microsoft Edge 或 Google Chrome。Linux 桌面程式使用 X11（Wayland 需啟用 XWayland）。

## 桌面程式

1. 執行 `nsh-benefits-app`。
2. 按「綁定／重新綁定」。程式會開啟一個專用的 Edge（沒有 Edge 時用 Chrome）視窗。
3. 在該視窗登入、完成驗證並綁定角色。最多等待 10 分鐘。
4. 抓到登入後，瀏覽器會自動關閉。程式為所有開放中的活動保存登入，並立刻執行一次。

之後會員中心、週三小確幸、二週年活動三個任務各自依設定的時間每天執行（預設都是台北時間 00:10，與電腦時區無關）。二週年的每日抽獎跟著二週年活動的時間。關閉視窗只會縮到右下角系統匣；要完全結束，請從匣圖示選單選「結束」。

- **錯過時間**：電腦在預定時間關機或睡眠時，開機或喚醒後若該任務今天還沒完成，會在 15:30 前補跑。
- **失敗重試**：每個任務各自重試，網路等問題每 30 分鐘一次，15:30 後停止。抽獎每天 16:00 截止。
- **登入失效**：先自動用保存的角色憑證重新登入；憑證也過期時，畫面與匣圖示會提示重新綁定，該任務當天不再重試。

視窗左側有三個頁面，左下角顯示目前狀態、下次執行時間與版本號：

- **總覽**：今天的整體狀態、「立即執行」（跑所有啟用的任務）與「綁定／重新綁定」按鈕、帳號資訊（角色、伺服器、憑證到期日與剩餘天數、各活動是否已綁定），以及「今日任務」：每個任務的時間、狀態、領取結果和單獨的「執行」按鈕。
- **紀錄**：最近 200 行執行紀錄，最新的在最上面。
- **設定**：排程總開關；每個任務各自的開關與執行時間（小時、5 分鐘為單位）；開機自動啟動、外觀與更新。從舊版升級時，原本的共用時間會套用到三個任務。

**外觀**可選「跟隨系統／淺色／深色」，以及青竹、靛藍、朱紅、琥珀、紫藤、墨色六種強調色，立即套用並記住。

**自動更新**預設開啟：程式啟動 30 秒後與之後每 24 小時查詢一次 GitHub 最新 Release；有新版時下載本平台的執行檔，比對 `SHA256SUMS` 的 SHA-256，全部相符才替換桌面程式與同資料夾的 `nsh-benefits` 指令列工具，然後自動重新啟動。任何一步失敗都保留原檔，一小時後再試。舊版會先改名為 `*.old`，新版啟動時刪除。關閉自動更新後，仍可在設定頁按「檢查更新」，有新版時按「立即更新」。程式所在資料夾需要可寫入，否則更新會失敗並保留原版本。

專用瀏覽器的資料保存在下方的資料目錄，所以下次重新綁定時通常不必重新輸入帳號密碼。

## 指令列（Hermes、Linux 主機）

```bash
nsh-benefits capture vip --launch      # 開啟專用瀏覽器綁定，保存所有開放中活動的登入
nsh-benefits daily                     # 排程用：失效時重新登入，再簽到、領獎與投入抽獎
nsh-benefits benefits all              # 只查詢，不會領取
nsh-benefits benefits all --claim      # 簽到、領獎並投入抽獎券（預設 5 張，--tickets 3 改投 3 張）
nsh-benefits status                    # 檢查各活動登入是否有效
nsh-benefits list                      # 列出保存的登入與憑證到期日
```

`daily` 的結束代碼：`0` 完成、`1` 失敗（可稍後重試）、`3` 需要重新綁定。Hermes 只要每天在台北時間 16:00 前執行一次 `nsh-benefits daily`，例如 00:10。

其他指令：`mint <site>` 用現有憑證為另一個活動簽發登入，`restore <site> [--browser]` 重新簽發並可寫回瀏覽器，`logout <site> [--browser]` 登出，`refresh <site>` 失效時重簽。`<site>` 為 `vip`、`official` 或 `anniversary2026`。全域參數 `--store <檔案>` 指定登入檔位置，可為不同帳號分開保存。

沒有桌面的 Linux 主機無法開瀏覽器綁定。可先在自己的電腦綁定，再把登入檔安全地複製到主機，設為 `0600` 權限，並用 `--store` 指定。

### 改用自己開啟的瀏覽器

不想使用專用瀏覽器時，可以自己用遠端偵錯開啟 Edge 或 Chrome，再執行 `capture`（不加 `--launch`）：

```powershell
$browserData = Join-Path $env:LOCALAPPDATA 'SwordSessionBrowser\edge-account-a'
$edge = 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
Start-Process -FilePath $edge -ArgumentList @(
    '--remote-debugging-port=9222',
    "--user-data-dir=`"$browserData`"",
    '--remote-allow-origins=http://127.0.0.1:9222,http://localhost:9222'
)
nsh-benefits --cdp-url http://127.0.0.1:9222 capture vip --wait 300
```

Chrome 的參數相同，執行檔通常在 `C:\Program Files\Google\Chrome\Application\chrome.exe`；Linux 用 `google-chrome` 或 `microsoft-edge`。Chrome 136 起遠端偵錯必須搭配非預設的 `--user-data-dir`（[Chrome 說明](https://developer.chrome.com/blog/remote-debugging-port)）。`--remote-allow-origins` 只允許本機，不要改成 `*`。Chrome 與 Edge 不能同時占用 9222。

## 二週年活動與每日抽獎

| 項目 | 時間（台北） |
|---|---|
| 週年任務 | 2026-11-27 10:00 至 2027-01-01 23:59 |
| 每日抽獎 | 2026-11-11 08:00 至 2027-01-01 23:59，每天 16:00 截止、17:00 開獎 |
| 已達成獎勵領取 | 至 2027-01-15 23:59 |

`--claim`（以及桌面程式、`daily`）會先領完可領的活動獎勵，再查一次券數，符合條件才投入設定的張數。張數可設 1～5 張，預設 5 張：桌面程式在「設定 → 二週年活動 → 抽獎張數」調整；指令列在 `benefits` 或 `daily` 後加 `--tickets N`。官方每天只能投入一次、送出後不能修改，所以今天已投過（不論幾張）或券少於設定張數就跳過，不會自動改投較少張。手機尚未綁定時會提示你到活動頁手動綁定。工具不會購買抽獎券。2027-01-16 起不再連線這個活動，常設的兩個活動照常處理。

預熱期的每日「查看今日爆料」已於 2026-11-27 結束，工具不再處理。

## 資料位置與安全

| 資料 | Windows | Linux |
|---|---|---|
| 登入檔 | `%LOCALAPPDATA%\sword-session\sessions.json` | `${XDG_STATE_HOME:-~/.local/state}/sword-session/sessions.json` |
| 桌面程式設定 | `%LOCALAPPDATA%\nsh-benefits\settings.json` | `${XDG_CONFIG_HOME:-~/.config}/nsh-benefits/settings.json` |
| 執行狀態、紀錄、專用瀏覽器 | `%LOCALAPPDATA%\nsh-benefits\` | `${XDG_STATE_HOME:-~/.local/state}/nsh-benefits/` |

登入檔只開放給目前使用者讀寫（Linux 為 `0600`，Windows 移除繼承權限），但內容未加密。持有登入檔或角色憑證的人可以操作你的活動福利，不要分享或上傳。一份登入檔只放一個帳號；工具發現不同活動的帳號或角色不一致時會停止。

## 從 Python 版升級

Python 版已移除。登入檔格式與位置不變，Rust 版可以直接讀取舊檔。Hermes 排程請把 `python scripts/sword_session.py benefits all --claim` 改為 `nsh-benefits daily`；若原本用 `--store` 指定自訂位置，繼續加上同一個參數即可。

## 目前驗證範圍

- 核心邏輯有 38 項離線測試（含自訂抽獎張數）；桌面程式有 16 項測試，涵蓋各活動分開排程、舊設定轉換、主題、今日摘要，以及更新的版本比較、SHA-256 驗證、替換失敗還原。全部不連真實網站。
- 自動更新已實測：v0.2.9 測試版自行找到 v0.3.0 Release，驗證 SHA-256 後替換桌面程式與指令列工具，並自動重新啟動。
- Windows 已實測：桌面程式的視窗、三個頁面、淺色／深色與強調色、系統匣與單一執行個體；用 Edge 完成真實帳號綁定，排程實際執行並確認當日投入 5 張抽獎券。
- 尚未實測：Chrome 綁定、Linux 桌面程式與系統匣、重開機後自動啟動、長時間睡眠喚醒。請在第一次使用後確認活動頁與遊戲信箱的結果。

活動網站介面隨時可能改變；回應格式和預期不同時，工具會停止並顯示原因，不會猜測。API 細節見 [references/protocol.md](references/protocol.md)。

## 開發

```bash
cargo test --workspace                                  # 離線測試
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace                       # 產生 target/release 下的兩個執行檔
```

工具鏈由 `rust-toolchain.toml` 固定為 Rust 1.99.1。程式分為 `crates/core`（活動 API、登入、領獎、抽獎、瀏覽器擷取）、`crates/cli`（指令列）與 `crates/app`（GPUI 桌面程式、主題、系統匣與自動更新）。Linux 編譯桌面程式需要 X11、Vulkan 與 D-Bus 開發套件，清單見 [.github/workflows/release.yml](.github/workflows/release.yml)。

版本號寫在根目錄 `Cargo.toml` 的 `[workspace.package] version`。發版時先改版本號並提交，再推送同版本的 `v*` 標籤（例如 `v0.3.1`），CI 會建置兩個平台的壓縮檔、單獨執行檔與 SHA-256 清單並發布 Release；已安裝的桌面程式會在下次檢查時自動更新。標籤必須是 `vX.Y.Z` 三段數字。
