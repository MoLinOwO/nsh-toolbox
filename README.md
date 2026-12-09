# 逆水寒台服官網福利工具

`nsh-tw-web-benefits` 每天自動完成《逆水寒》台服官網的免費福利：週三小確幸簽到、會員中心禮包與登入獎勵，以及二週年活動的任務獎勵和每日抽獎（每天投入 5 張已有抽獎券）。

工具以 Rust 撰寫，分成兩個程式：

- **桌面程式 `nsh-benefits-app`**：有視窗介面，關閉後縮到系統匣，每天台北時間 00:10 自動執行。一般玩家用這個就好。
- **指令列工具 `nsh-benefits`**：給 Hermes 等 Agent 排程或沒有桌面的 Linux 主機使用。

兩者共用同一份登入資料，不需要 Python、MCP 或 Agent。登入、驗證碼與角色綁定都由你在瀏覽器親手完成，工具只保存綁定後網站發出的登入憑證。

## 它會處理什麼

| 活動 | 自動處理 | 需要你自己完成 |
|---|---|---|
| [週三小確幸](https://www.swordofjustice.com/h5/20260722/officialwebfasthmt/#/) | 今日簽到 | 無 |
| [VIP 會員中心](https://www.swordofjustice.com/h5/20260424/vip/index.html#/) | 已解鎖的日、週、月、賽季禮包與累計登入獎勵 | 達成解鎖條件 |
| [二週年活動](https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/)（至 2027-01-15） | 已完成的個人、組隊任務獎勵與個人里程碑；每日投入 5 張抽獎券 | 遊戲內任務、預約、組隊、手機綁定 |

每一項都會先查詢狀態，可以領才送出，送出後再查一次確認。網站回應不明時會停止，不會重送，避免重複領取或重複投入。

## 下載

到 [GitHub Releases](https://github.com/MoLinOwO/nsh-tw-web-benefits/releases) 下載：

| 平台 | 檔案 | 內容 |
|---|---|---|
| Windows x64 | `nsh-benefits-windows-x64.zip` | `nsh-benefits-app.exe`、`nsh-benefits.exe` |
| Linux x64 | `nsh-benefits-linux-x64.tar.gz` | `nsh-benefits-app`、`nsh-benefits` |

綁定時需要電腦上有 Microsoft Edge 或 Google Chrome。Linux 桌面程式使用 X11（Wayland 需啟用 XWayland）。

## 桌面程式

1. 執行 `nsh-benefits-app`。
2. 按「綁定／重新綁定」。程式會開啟一個專用的 Edge（沒有 Edge 時用 Chrome）視窗。
3. 在該視窗登入、完成驗證並綁定角色。最多等待 10 分鐘。
4. 抓到登入後，瀏覽器會自動關閉。程式為所有開放中的活動保存登入，並立刻執行一次。

之後每天 00:10（台北時間，與電腦時區無關）會自動執行。關閉視窗只會縮到右下角系統匣；要完全結束，請從匣圖示選單選「結束」。

- **錯過時間**：電腦在 00:10 關機或睡眠時，開機或喚醒後若今天還沒完成，會在 15:30 前補跑。
- **失敗重試**：網路等問題每 30 分鐘重試一次，15:30 後停止。抽獎每天 16:00 截止。
- **登入失效**：先自動用保存的角色憑證重新登入；憑證也過期時，畫面與匣圖示會提示重新綁定，當天不再重試。
- **設定**：可調整每日執行時間、開機自動啟動與暫停排程。

專用瀏覽器的資料保存在下方的資料目錄，所以下次重新綁定時通常不必重新輸入帳號密碼。

## 指令列（Hermes、Linux 主機）

```bash
nsh-benefits capture vip --launch      # 開啟專用瀏覽器綁定，保存所有開放中活動的登入
nsh-benefits daily                     # 排程用：失效時重新登入，再簽到、領獎與投入抽獎
nsh-benefits benefits all              # 只查詢，不會領取
nsh-benefits benefits all --claim      # 簽到、領獎並投入 5 張抽獎券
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

`--claim`（以及桌面程式、`daily`）會先領完可領的活動獎勵，再查一次券數，符合條件才投入 5 張。官方每天只能投入一次、送出後不能修改，所以今天已投過（即使只投 1～4 張）或券少於 5 張就跳過。手機尚未綁定時會提示你到活動頁手動綁定。工具不會購買抽獎券。2027-01-16 起不再連線這個活動，常設的兩個活動照常處理。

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

- 核心邏輯有 37 項離線測試，桌面程式有 4 項排程與狀態測試，全部使用模擬網站回應。
- Windows 已實測：桌面程式的視窗、系統匣、關閉後縮到匣、從匣重開與單一執行個體；一鍵綁定會開啟專用 Edge、連上遠端偵錯並監看活動頁，逾時後關閉瀏覽器。
- 尚未實測：真實帳號完成綁定、實際領獎與投入抽獎、Chrome、Linux 桌面程式與系統匣、開機自動啟動、長時間睡眠喚醒。請在第一次使用後確認活動頁與遊戲信箱的結果。

活動網站介面隨時可能改變；回應格式和預期不同時，工具會停止並顯示原因，不會猜測。API 細節見 [references/protocol.md](references/protocol.md)。

## 開發

```bash
cargo test --workspace                                  # 離線測試
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace                       # 產生 target/release 下的兩個執行檔
```

工具鏈由 `rust-toolchain.toml` 固定為 Rust 1.99.1。程式分為 `crates/core`（活動 API、登入、領獎、抽獎、瀏覽器擷取）、`crates/cli`（指令列）與 `crates/app`（GPUI 桌面程式與系統匣）。Linux 編譯桌面程式需要 X11、Vulkan 與 D-Bus 開發套件，清單見 [.github/workflows/release.yml](.github/workflows/release.yml)。推送 `v*` 標籤會建置並發布兩個平台的下載檔。
