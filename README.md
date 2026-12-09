# 逆水寒丨工具箱

逆水寒丨工具箱（`nsh-toolbox`）每天自動完成《逆水寒》台服官網的免費福利：週三小確幸簽到、會員中心禮包與登入獎勵，以及二週年活動的任務獎勵和每日抽獎（每天投入已有的抽獎券，張數 1～5 可設定，預設 5 張）。桌面程式還能替你在官方 Discord 簽到，並顯示每週三公布的遊戲兌換碼。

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
| [Discord 簽到](https://discord.com/channels/1232177494984097812/1376479545426972733/1378718094813429902)（只有桌面程式，預設關閉） | 按一次「小寒」機器人的「簽到」並確認回覆 | 在專用瀏覽器登入 Discord 一次 |

每一項都會先查詢狀態，可以領才送出，送出後再查一次確認。網站回應不明時會停止，不會重送，避免重複領取或重複投入。

## 下載

到 [GitHub Releases](https://github.com/MoLinOwO/nsh-toolbox/releases) 下載：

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

視窗左側有三個頁面，左下角顯示目前狀態、下次執行時間與版本號。內容超出視窗時，右側會顯示捲軸，可以用滑鼠滾輪或拖曳捲軸捲動，每個頁面各自記住捲動位置：

- **總覽**：最上方是今天的整體狀態，以及「立即執行」（跑所有啟用的任務）與「綁定／重新綁定」按鈕。下方左欄是「今日任務」：依執行時間排序，停用或已結束的排最後，每列有時間、狀態、領取結果和單獨的「執行」按鈕。右欄由上而下是「本週兌換碼」、「儲值中心」和「帳號」（角色名稱、角色 UID、伺服器名稱、憑證到期日與剩餘天數、各活動是否已綁定）。伺服器名稱在綁定時保存；之前綁定的登入會在下一次每日執行時補上，補上前先顯示伺服器編號。
- **紀錄**：最近 200 行執行紀錄，最新的在最上面。
- **設定**：排程總開關；每個任務各自的開關與執行時間（小時、5 分鐘為單位），同樣依時間排序；開機自動啟動、外觀與更新。從舊版升級時，原本的共用時間會套用到三個官網任務。

**外觀**都會立即套用並記住：

- **霧化玻璃**：預設開啟。視窗背景半透明並模糊桌面（Windows 10／11 的 DWM 毛玻璃），系統不支援時顯示一般背景。
- **明暗模式**：跟隨系統、淺色、深色。
- **流派主題**可選碎夢、鐵衣、血河、神相、素問、九靈、龍吟、玄機、潮光、滄瀾、鴻音。預設為碎夢，舊版已移除的主題也會回到碎夢。主色取自流派圖標，淺色模式使用較深的同色系，副色用於漸層。左側導覽下方的空白處會顯示目前流派的人物圖，視窗較矮時等比縮小。
- 支援主題包的版本可在「設定 → 外觀 → 更新流派主題」單獨下載配色與圖示。下載後從系統匣結束程式，再重新開啟。v0.3.2 沒有這個按鈕。
- 主題包來源為本專案 `main` 上的 [themes/schools.json](themes/schools.json)。更新其中的六位 RGB 色碼即可調色。新增流派時，使用唯一的小寫 ID 並在 `icon_png` 放入以 Base64 編碼的 256×256 靜態 PNG；人物圖可放在 `art_png`，格式為 360×480 透明背景靜態 PNG，人物底部貼齊畫布底邊。省略圖示或人物圖的既有流派沿用內建圖，新流派沒有人物圖時側欄留白。碎夢列在首位，作為預設主題。

程式內嵌的台服流派圖標已去背並統一為 256×256；流派人物圖一律取自《逆水寒手游》官方素材，來源列在 [crates/app/assets/art/SOURCES.md](crates/app/assets/art/SOURCES.md)。原始美術版權屬網易與 Envoy Games，僅用於這個非官方的玩家工具。

**自動更新**預設開啟：程式啟動 30 秒後與之後每 24 小時查詢一次 GitHub 最新 Release；有新版時下載本平台的執行檔，比對 `SHA256SUMS` 的 SHA-256，全部相符才替換桌面程式與同資料夾的 `nsh-benefits` 指令列工具，然後自動重新啟動。任何一步失敗都保留原檔，一小時後再試。舊版會先改名為 `*.old`，新版啟動時刪除。關閉自動更新後，仍可在設定頁按「檢查更新」，有新版時按「立即更新」。程式所在資料夾需要可寫入，否則更新會失敗並保留原版本。

專用瀏覽器的資料保存在下方的資料目錄，所以下次重新綁定時通常不必重新輸入帳號密碼。

### 本週兌換碼與儲值中心

官方粉專每週三中午會在〈週三小確幸〉貼文公布一組遊戲兌換碼，**只在當天有效，23:59 就過期**。桌面程式會從粉專的 RSS 讀出這組碼，顯示在總覽頁的「本週兌換碼」卡片：

- **偵測時間**：每週三 12:00 起每 5 分鐘讀一次，讀到當週的新碼就停止，等下週三 12:00 再開始；到週三 23:59 仍沒讀到也停止。程式啟動時與按「重新整理」時也會讀一次。
- **卡片內容**：兌換碼、可用到幾點與剩餘時間，以及「複製」和「開啟貼文」按鈕。兌換要在遊戲內進行：右上角選單 → 設定 → 兌換獎勵，貼上後兌換。過期後卡片會提示下一組的公布時間。
- **儲值中心**：總覽頁另有獨立的「儲值中心」卡片，註明綁鑿禮包的販售時間（每週三 08:00～週六 04:59）。按「開啟儲值中心」後，Windows 會開啟工具箱自己的瀏覽器視窗並載入[儲值頁](https://pay.envoygames.tw/nsh/topup)。視窗上方有上一頁、下一頁、重新整理、回到儲值首頁和分頁列；網頁要開新視窗時（例如第三方登入或付款頁）會開成新分頁，網頁關閉它時分頁也會關閉。儲值頁的登入保存在資料目錄的 `webview` 資料夾，下次開啟通常不必重新登入。這個視窗使用 Windows 內建的 Microsoft Edge WebView2；無法啟動時會提示並改用系統瀏覽器。Linux 仍用系統瀏覽器開啟。儲值與購買需要你自己操作，程式不會代為付款。

RSS 來自第三方轉換服務（rss.app）；服務失效或粉專改版時卡片可能讀不到碼，請以粉專貼文為準。

### Discord 簽到

桌面程式可以每天替你到官方 Discord 的簽到頻道，按一次「小寒」機器人的「簽到」按鈕。這個任務預設關閉，開啟方式：

1. 到「設定 → 排程 → Discord 簽到」，按「登入 Discord」。程式會開啟專用瀏覽器的 Discord 登入頁。
2. 在該視窗登入 Discord（含驗證碼或兩步驟驗證）。進到頻道畫面後，視窗會自動關閉。
3. 打開「Discord 簽到」的開關，並設定時間。

之後到了設定時間，程式會短暫開啟專用瀏覽器視窗，打開簽到訊息並按一次「簽到」，看到機器人回覆「簽到成功」或「今日已經簽到」才算完成，接著關閉視窗。每次最多按一次，因為機器人規定兩次按鈕操作要隔 30 秒。沒看到回覆就算失敗，30 分鐘後再試；重按只會得到「已經簽到」。

你**不需要**在平常用的瀏覽器開啟任何偵錯功能。程式用自己的專用瀏覽器資料夾，啟動時自行帶上本機偵錯埠，也不會讀取或保存你的 Discord 密碼與憑證，登入狀態只留在專用瀏覽器裡。

要注意：

- 用程式操作 Discord 使用者帳號不符合 Discord 服務條款，有被限制或停用帳號的風險，請自行評估後再開啟。
- Discord 登入過期或要求重新驗證時，任務會顯示「需要登入 Discord」，當天不再重試；再按一次「登入 Discord」即可。
- 如果你已經用其他工具（例如 Hermes）自動簽到，只開其中一個。兩邊都跑不會重複領獎，只是後跑的那個會收到「今日已經簽到」。
- Discord 改版後如果找不到按鈕，任務會顯示失敗，不會亂按其他按鈕。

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

#### 想直接用平常的瀏覽器

瀏覽器預設關閉遠端偵錯。Edge 144、Chrome 144 以上可以在不換資料夾的情況下，臨時讓平常用的瀏覽器開放偵錯：

1. 在網址列打開 `edge://inspect/#remote-debugging`（Chrome 為 `chrome://inspect/#remote-debugging`）。
2. 勾選「Allow remote debugging for this browser instance」，頁面顯示 `Server running at: 127.0.0.1:9222` 就完成了。
3. 執行指令時加上 `--cdp-url http://127.0.0.1:9222`。第一次連線時瀏覽器可能跳出提示，請按允許。
4. 用完後回到同一頁取消勾選。開著的時候，本機任何程式都能控制這個瀏覽器並讀取 Cookie。

如果頁面一直停在 `Server running at: starting...`，通常是瀏覽器捷徑帶著 `--remote-debugging-port` 參數：新版瀏覽器用預設資料夾時會忽略這個參數，也會讓上面的開關卡住。請到捷徑的「內容 → 目標」刪掉這個參數（工作列捷徑在 `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`），完全關閉瀏覽器後重開，再勾選一次。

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
| 執行狀態、紀錄、專用瀏覽器、儲值中心登入（`webview`） | `%LOCALAPPDATA%\nsh-benefits\` | `${XDG_STATE_HOME:-~/.local/state}/nsh-benefits/` |

登入檔只開放給目前使用者讀寫（Linux 為 `0600`，Windows 移除繼承權限），但內容未加密。持有登入檔或角色憑證的人可以操作你的活動福利，不要分享或上傳。一份登入檔只放一個帳號；工具發現不同活動的帳號或角色不一致時會停止。

## 從 Python 版升級

Python 版已移除。登入檔格式與位置不變，Rust 版可以直接讀取舊檔。Hermes 排程請把 `python scripts/sword_session.py benefits all --claim` 改為 `nsh-benefits daily`；若原本用 `--store` 指定自訂位置，繼續加上同一個參數即可。

## 目前驗證範圍

- 核心邏輯有 40 項離線測試（含自訂抽獎張數與 Discord 回覆判斷）；桌面程式測試涵蓋流派主題與霧化玻璃、各任務分開排程、舊設定轉換、今日摘要、兌換碼解析、週三偵測時程與任務排序，以及更新的版本比較、SHA-256 驗證、替換失敗還原。全部不連真實網站。
- 本週兌換碼已在 Windows 實測：從真實 RSS 讀到兌換碼並正確判斷已過期；有效時的卡片顯示、複製到剪貼簿也確認正常。
- Discord 簽到已在 Windows 實測：未登入時正確回報「需要登入 Discord」；在專用瀏覽器登入後，自動打開簽到訊息、按一次「簽到」並確認機器人回覆「簽到成功」。
- 自動更新已實測：v0.2.9 測試版自行找到 v0.3.0 Release，驗證 SHA-256 後替換桌面程式與指令列工具，並自動重新啟動。
- Windows 已實測：桌面程式的視窗、三個頁面、淺色／深色與強調色、系統匣與單一執行個體；用 Edge 完成真實帳號綁定，排程實際執行並確認當日投入 5 張抽獎券。
- 尚未實測：Chrome 綁定、Linux 桌面程式與系統匣、重開機後自動啟動、長時間睡眠喚醒。請在第一次使用後確認活動頁與遊戲信箱的結果。
- 儲值中心內嵌瀏覽器已在 Windows 實測：載入儲值頁；網頁以 `window.open` 開啟的視窗變成新分頁，原頁仍能控制它；網頁或原頁關閉彈出視窗時分頁一併移除；關閉最後一個分頁會關閉視窗。實際登入儲值帳號與付款流程沒有測試。
- 伺服器名稱已用真實帳號確認可從官網帳號資訊讀到；舊登入補上名稱的流程只有離線測試。

活動網站介面隨時可能改變；回應格式和預期不同時，工具會停止並顯示原因，不會猜測。API 細節見 [references/protocol.md](references/protocol.md)。

## 開發

```bash
cargo test --workspace                                  # 離線測試
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace                       # 產生 target/release 下的兩個執行檔
```

工具鏈由 `rust-toolchain.toml` 固定為 Rust 1.99.1。程式分為 `crates/core`（活動 API、登入、領獎、抽獎、瀏覽器擷取）、`crates/cli`（指令列）與 `crates/app`（GPUI 桌面程式、主題、系統匣與自動更新）。Linux 編譯桌面程式需要 X11、Vulkan 與 D-Bus 開發套件，清單見 [.github/workflows/release.yml](.github/workflows/release.yml)。

版本號寫在根目錄 `Cargo.toml` 的 `[workspace.package] version`。發版時先改版本號並提交，再推送同版本的 `v*` 標籤（例如 `v0.3.1`），CI 會建置兩個平台的壓縮檔、單獨執行檔與 SHA-256 清單並發布 Release；已安裝的桌面程式會在下次檢查時自動更新。標籤必須是 `vX.Y.Z` 三段數字。
