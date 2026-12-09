---
name: swordofjustice-session
description: 管理逆水寒台服官網會員中心、週三小確幸簽到與二週年活動福利：登入綁定與恢復、免費簽到領獎，以及每日投入 1～5 張已有抽獎券（預設 5 張）。當使用者要求查詢或領取自己帳號的官網福利、參加活動抽獎、設定每日排程、恢復登入或重新綁定時使用。
---

# 逆水寒丨工具箱（台服官網福利）

用逆水寒丨工具箱（[nsh-toolbox](https://github.com/MoLinOwO/nsh-toolbox)）的 Rust 指令列工具 `nsh-benefits` 處理使用者自己帳號的台服官網福利。執行檔優先使用本 skill 目錄下的 `bin/nsh-benefits`（Windows 為 `bin/nsh-benefits.exe`），其次是 PATH 上的 `nsh-benefits`；都沒有時，從 [GitHub Releases](https://github.com/MoLinOwO/nsh-toolbox/releases) 下載，或在 repo 根目錄執行 `cargo build --release -p nsh-benefits`。玩家用的桌面程式與完整說明見 [README.md](README.md)。

## 適用範圍

只處理使用者自己的帳號。工具**不繞過驗證碼或 NetEase 驗證**：登入、驗證與角色綁定一律由使用者在瀏覽器手動完成，工具只保存並重用綁定後網站發出的角色憑證（roleInfoToken）與活動登入（account token）。

## 常用指令

```bash
nsh-benefits capture vip --launch      # 開專用瀏覽器，等使用者手動綁定；成功後保存所有開放中活動的登入
nsh-benefits status                    # 檢查各活動登入是否有效（唯讀）
nsh-benefits list                      # 列出保存的身份與角色憑證到期日（憑證遮罩）
nsh-benefits benefits all              # 唯讀查詢簽到、獎勵與抽獎狀態
nsh-benefits benefits all --claim      # 簽到、領獎並投入抽獎；授權規則見下節
nsh-benefits daily                     # 排程用：失效時重新簽發，再執行 benefits all --claim
# benefits 與 daily 可加 --tickets N（1～5，預設 5）指定每日抽獎投入張數
nsh-benefits mint anniversary2026      # 用現有角色憑證為另一活動簽發登入
nsh-benefits restore vip --browser     # 重新簽發並寫回使用者以遠端偵錯開啟的瀏覽器
```

站點為 `vip`、`official`、`anniversary2026`。全域參數 `--store <檔案>` 指定登入檔；使用者已有自訂位置（例如 Hermes 先前設定的路徑）時，所有指令都要帶同一個 `--store`。`--cdp-url http://127.0.0.1:9222` 或 `--edge-udd <目錄>` 用於連接使用者自己以遠端偵錯開啟的瀏覽器，只接受本機位址。

`daily` 結束代碼：`0` 完成、`1` 失敗、`3` 需要使用者重新綁定。代碼 3 時通知使用者，不要自行反覆重試或改用其他帳號的憑證。

## 授權與領取規則

- 只問狀態、還沒授權領取時，只執行唯讀指令（`status`、`list`、`benefits` 不加 `--claim`）。
- 使用者要求簽到或領獎時，可執行 `--claim`，不必為同一批已授權的免費項目重複確認。
- **納入二週年活動的 `--claim` 與 `daily` 會每天消耗已有抽獎券（預設 5 張，`--tickets N` 可改 1～5 張）**，必須已有使用者明示的授權，並照使用者指定的張數。已有授權可在原範圍內沿用；只授權免費領獎時，改用 `benefits vip --claim`、`benefits official --claim`，二週年維持唯讀。
- 工具不自動預約、組隊、回報未完成任務、綁手機或購買抽獎券。領取組隊預約獎勵會鎖定隊伍，保留給使用者手動確認。

工具會先驗證所有選定活動的帳號、角色、伺服器與回應格式，任何寫入前完成；同一登入檔出現不同身份即拒絕。每項寫入前後都重新查詢，POST 只送一次。逾時、格式改變、網站拒絕或結果不明時停止並回報；不得重試同一項、切換帳號，或改用瀏覽器點擊來規避。回報時區分「本次完成」「原本已完成」「未達條件」，實際結果以伺服器重新查詢為準。

## 二週年活動與抽獎

[二週年活動](https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/) 的任務到 2027-01-01 23:59，已達成獎勵領取到 2027-01-15 23:59（台北時間）。2027-01-16 起工具不再連線此活動。抽獎從 2026-11-11 08:00 到 2027-01-01 23:59，每天 16:00 截止、17:00 開獎；排程必須在 16:00 前執行。

`--claim` 先領可領的活動獎勵，再重查券數，符合條件才投入設定的張數（預設 5）。今天已投過（不論幾張）、券少於設定張數、需要手機綁定或網站不允許時跳過。官方狀態沒有 `bet_day` 時，依官方前端行為送出空字串；有值時必須是今天。預熱期每日爆料已結束，不再處理。phase、tab 規則與欄位見 [references/protocol.md](references/protocol.md#二週年臨時活動)。

## 登入機制

測試顯示網站登出後，仍可用未過期的 roleInfoToken 重新簽發活動登入。這是觀察結果，不是網站保證的介面契約。`daily` 與桌面程式會先以唯讀路徑檢查登入，失效時用保存的角色憑證重新簽發；憑證過期或被拒絕時，需要使用者重新綁定。

roleInfoToken 是網站簽發給特定角色的 JWT；竄改 roleId 的測試被伺服器拒絕。持有有效憑證的人能操作對應角色的活動福利，不要分享登入檔、備份或專用瀏覽器資料。

## 重新綁定

優先使用 `capture vip --launch`：它用專用的瀏覽器資料目錄開啟 Edge（沒有時用 Chrome），從網站請求或 localStorage 取得角色憑證，並略過已過期的舊憑證。專用目錄保留官網登入，可能取到同帳號仍有效的既有憑證；綁定後用 `list` 核對 aid、role_id、server_id 是否與頁面角色一致，不一致就停止。不要為了排查清除使用者日常瀏覽器的 cookie。

`logout --browser` 會刪除共用的活動登入 cookie 與該網頁下符合 roleToken／loginAid 的 localStorage，可能影響同源的其他活動，只在使用者要求時執行。

## 驗證狀態

核心 38 項、桌面程式 16 項離線測試通過。Windows 已實測桌面程式視窗與系統匣、用 Edge 綁定真實帳號，以及排程實際投入當日 5 張抽獎券；自訂少於 5 張只有離線測試。Chrome 綁定與 Linux 桌面尚未實機驗證，不得把模擬測試說成實際領取成功。桌面程式 v0.3.0 起會從 GitHub Releases 自動更新（驗證 SHA-256），Agent 使用的指令列工具不會自行更新。

## 排查

- `status` 有效但網頁顯示未登入：瀏覽器沒有登入 cookie，使用 `restore <site> --browser`。
- `restore` 或 `mint` 簽發失敗：角色憑證多半已過期，請使用者重新綁定。
- 綁定取得憑證但活動顯示未綁定角色：使用者只登入帳號，還沒在活動頁綁定角色。
- 連線失敗先檢查網路或遠端偵錯，不要直接判定憑證過期。
