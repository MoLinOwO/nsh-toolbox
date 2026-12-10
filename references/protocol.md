# 網站 protocol 細節

所有觀察自 `www.swordofjustice.com` 的 H5 活動頁，API host 為 `https://api.swordofjustice.com`。

## 端點

### 簽發 activity account token

```
GET /public/nshm/common_activity_auth/web/login/account
    ?channel=unisdk
    &activityName=<activity>
    &roleInfoToken=<jwt>
```

Headers：`Origin: https://www.swordofjustice.com`、`Referer: <該活動頁網址>`。

回應 JSON `code == 0` 時，`data` 內含 `aid`、`username`、`channelExtra`，後者帶 `roleId`、`roleName`、`serverId`、`serverName`。

工具把 `serverName` 存成 session 的 `server_name`。舊版保存的 session 沒有這個欄位，`daily` 在登入仍有效時以 `login/info/account` 讀取，伺服器 ID 相符才補上。2026-12-10 實測 `channelExtra` 另有 `jobId`、`level`、`nickname` 等欄位；`level`、`jobId` 為整數，`nickname` 可為空字串，會員名片把它們列為「登入資料」欄位（見[會員名片](#會員名片)）。

**token 本身在 `Set-Cookie` 裡**，不在 JSON body：

```
nshmhmt_common_h5_account_token=<jwt>; domain=.swordofjustice.com; path=/; secure; HttpOnly
```

### 登出

```
GET /public/nshm/common_activity_auth/logout/account
```

帶上 `nshmhmt_common_h5_account_token` cookie。觀察到回應 code == 0，並以 value=deleted; Max-Age=0 要求刪除該 cookie；這不能證明伺服器撤銷了所有舊 token。工具的 HTTP 呼叫不會自動更改瀏覽器的 cookie，需另行操作。

本機帳號測試中，此操作後 roleInfoToken 仍能簽發；其他帳號、其他登出流程或未來版本可能不同。

### UniSDK 登入狀態

```
GET /public/share/common_auth/unisdk/getlogin/l36naxx2hmt
```

### 活動首頁 probe

用來檢查 session 是否仍有效：

- vip：`GET /nshm-hmt-vip-center-server/activity/home-page`
- official：`GET /nshm-nshna-officialwebfast-2026/front/home/data`

official 的 API **強制要求 `area: hmt` header**，缺少會回 `code 20002`。

## 站點設定

| key | 活動 | activityName | api base | probe |
|---|---|---|---|---|
| `vip` | 會員中心 | `nshm_viphmt_20260424` | `/nshm-hmt-vip-center-server` | `/activity/home-page` |
| `official` | 週三小確幸 | `nshm_offwebfast2_20260730` | `/nshm-nshna-officialwebfast-2026` | `/front/home/data` |

## roleInfoToken

來源有兩個，內容等價：

1. 封包中 `GET /public/nshm/common_activity_auth/web/login/account?...roleInfoToken=...` 的 query string。
2. localStorage 的 `<activity>_roleToken`（例如 `nshm_viphmt_20260424_roleToken`）。

觀察到 roleInfoToken 的 JWT payload 為 exp 與 roleId。roleName、serverId 等資料來自簽發 API 回應的 channelExtra，aid 位於 data；不要混淆兩種資料。

同一枚 token 已驗證可為本工具的 vip 與 official 簽發 account token；不能據此推論所有活動都支援。

## 瀏覽器端狀態

可能影響頁面登入狀態的項目包括：

- cookie `nshmhmt_common_h5_account_token`（domain `.swordofjustice.com`）
- cookie `L36NAXX2HMT_UNISDK_TOKEN`、`L36NAXX2HMT_UNISDK_AUTH`
- localStorage `netease_global_sauth_json`（以及各活動的 `*_roleToken`、`*_loginAid`）

殘留的 UniSDK 登入或角色資料可能使頁面重載後恢復登入。工具 logout --browser 目前只刪 account cookie 與符合 roleToken / loginAid 的 localStorage key，不會清掉上面所有狀態，不能當成完整帳號切換工具。

## CDP 操作注意

Chrome 與 Edge 的固定 9222 埠使用 --cdp-url http://127.0.0.1:9222，工具從 /json/version 的 webSocketDebuggerUrl 建立連線；失敗時會停止，不會暗中改連另一個 profile。不帶此參數時保留既有的 --edge-udd / DevToolsActivePort 探索方式。

Chromium 的固定埠模式不應依賴 DevToolsActivePort 檔案：目前[上游原始碼](https://chromium.googlesource.com/chromium/src/+/main/chrome/browser/devtools/remote_debugging_server.cc)只在 port=0 時設定輸出目錄。Chrome 136 起也要求[非預設的 User Data 目錄](https://developer.chrome.com/blog/remote-debugging-port)。啟動範例見 [README.md](../README.md#首次綁定或重新擷取)。Chrome 完整綁定流程尚未實機驗證。

用 `Storage.setCookies` 帶 `expires: 1` 寫入過期 cookie，瀏覽器會自動移除它，這是只刪特定網域 cookie 的安全做法。

不要使用全瀏覽器 cookie 清除操作。Storage.clearCookies / Storage.deleteCookies 不是此工具可依賴的 CDP 方法；Network.clearBrowserCookies 則是全瀏覽器範圍，不適合此流程。先前將「方法不存在」與「清除全域 cookie」混寫的說明已修正。

## 驗證與簽章

`roleInfoToken` 的 JWT payload 只有 `exp` 與 `roleId`（不含 aid 或使用者名稱），但簽章由伺服器驗證。

實測：

| 操作 | 結果 |
|---|---|
| 用同一枚 token 簽發 vip 與 official | 兩者 data.aid 及 channelExtra 的角色、伺服器資訊相符 |
| 改 payload 的 `roleId`、保留原簽名 | `code=5`「数据错误」，拒絕 |
| 延長 `exp`、保留原簽名 | 同上被拒 |

此測試僅證明當次修改 payload 且保留原簽章的請求被拒絕。有效 token 的持有者可重用對應活動登入，實際有效性仍取決於伺服器；exp 不是保證。

## 與 MCP 的關係

此 skill 不需要 Chrome DevTools MCP。crates/core/src/browser.rs 自己實作最小 CDP 客戶端（tungstenite）。capture、帶 --browser 的操作，以及 refresh 退回 capture 時都需要 CDP；restore 不帶 --browser、mint、status 走 HTTP。

外部的 MCP 工具（例如用來在頁面上點擊或檢視渲染結果）可以輔助驗證，但不是必要條件。

## 免費福利 API

2026-10-26 核對網站公開前端：VIP 的 [html0.0f3caa44.js](https://www.swordofjustice.com/pc/zt/20260421095635/static/js/html0.0f3caa44.js) 與 [pages-index-index.5df662ca.js](https://www.swordofjustice.com/pc/zt/20260421095635/static/js/pages-index-index.5df662ca.js)，official 的 [html0.874c9be2.js](https://www.swordofjustice.com/pc/zt/20260714074625/static/js/html0.874c9be2.js)（模組 3da3）與 [pages-index-index.51b29b76.js](https://www.swordofjustice.com/pc/zt/20260714074625/static/js/pages-index-index.51b29b76.js)。檔名含版本雜湊，網站更新後需重新核對。

先以 account cookie 呼叫前述 login/info/account，核對 data.aid、activityName 及 channelExtra.roleId / serverId 與保存資料相符。福利程式使用 SITES 內固定的 API host，不採用 session 檔內的自訂 api_base。

| 站點 | 方法／路徑（接在該站 api base 後） | 參數／狀態 |
|---|---|---|
| official | GET /user/info | signed_today 為布林值；role_id、server_id 需與身份一致 |
| official | POST /checkin/do | 前端不傳 body；signed_today=false 時才執行 |
| vip | GET /activity/home-page | benefits 與 milestones 提供領取狀態 |
| vip | POST /activity/claim-gift-pack | JSON：gift_type，允許 1（日）、2（週）、3（月）、4（賽季） |
| vip | POST /activity/claim-milestone | JSON：login_count，取伺服器目前可領取項目的天數 |

VIP 前端常數：禮包 status=1 未解鎖、2 可領、3 已領、4 可補領差額；里程碑 status=1 未達成、2 可領、3 已領。未知值或重複 ID 會使工具停止，不猜測資格。補領差額與一般領取使用同一個 claim-gift-pack 端點。

官方簽到頁與 VIP 寫入都帶 account cookie、Origin、Referer，official 另帶 area:hmt。回應 code=0 後重新讀狀態，需確認該項為已完成才回報成功；POST 回應的 data 可以為空，不作為唯一成功依據。

領取前會再讀一次該項狀態，避免另一分頁已完成。一次操作不自動重送，不跟隨重導向；POST 逾時或後續狀態未確認時，先唯讀查詢結果。這並非跨程序的原子鎖，仍應避免對同一帳號平行執行多個領取程序。

本機帳號實查 signed_today=true，VIP 日、週禮包與所有登入里程碑為已完成，月、賽季禮包未達條件。因此當日沒有可驗證的新獎勵寫入；自動領取分支以 mock 測試驗證。

## 二週年臨時活動

2026-11-07 核對 [活動頁](https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/)、[主程式](https://www.swordofjustice.com/pc/zt/20261022115521/assets/main-DeBIuvoJ.js)、[任務／互動模組](https://www.swordofjustice.com/pc/zt/20261022115521/assets/tab-2weOJlTJ.js) 與 [任務領取介面](https://www.swordofjustice.com/pc/zt/20261022115521/assets/index-BAL64nfx.js)。

- key：anniversary2026；activityName：nshhmt_yyhd_20261030。
- API base：https://api.swordofjustice.com/nshm-nshhmt-yyhd-20261030。
- 任務完成期限為 2027-01-01 23:59；領獎期限另到 2027-01-15 23:59。工具以 UTC+8 設 exclusive cutoff 2027-01-16 00:00，原文未標時區，另尊重伺服器 phase。

| 方法與路徑 | 回應／參數 |
|---|---|
| GET /activity-status?location=hmt | phase、booked、role_bound |
| GET /user-info?lang=zh_hant | is_bound、role_name、server_name、user_type；不依賴此處提供角色 ID |
| GET /ccc-task/list | task_groups；各組 tab_id、locked、ended、tasks |
| POST /ccc-task/receive | JSON task_id；只領 task_status=2 的已完成任務 |
| GET /personal-milestone-list | completion_count、milestones；每項 milestone_id、claim_status、locked、ended |
| POST /personal-milestone-claim | JSON milestone_id；只領 claim_status=2 且已解鎖的項目 |
| GET /ccc-lottery/get/status | 當日投入、可用券餘額、手機綁定、投入資格及截止時間 |
| POST /ccc-lottery/bet/submit | JSON bet_day 使用狀態回傳值（沒有則空字串），ticket_count 固定為 5 |

主程式的請求攔截器把前端 camelCase 轉為 snake_case，所以原始 HTTP payload 使用 task_id / milestone_id，不能照抄前端的 taskId / milestoneId。

伺服器 phase：1 未開、2 預約、3 週年、4 領獎期、5 已結束、6 預熱。與前端 store 的 phase 數字不同。任務狀態 task_status：1 未完成、2 可領、3 已領、4 已結束；里程碑 claim_status：1 未達、2 可領、3 已領。

遵循前端階段限制：tab=1 在 phase=2/3/6 可領；tab=2/3 在 phase=3/4 可領；個人里程碑在 phase=3/4 可領。2027-01-02 起只保留伺服器容許的既有獎勵，不完成新任務；2027-01-16 起由本地截止檢查在 HTTP/CDP 之前阻擋該活動。每次 POST 前都重新檢查期限。

預熱期每日爆料（task_id=1001，GET /news/info 後 POST /ccc-task/complete）已於 2026-11-27 10:00+08:00 結束，2026-12-10 起移除自動完成；1001 若仍有可領狀態，與其他任務一樣只走 receive。

未實作 appointment/submit、team/create、team/enter、team/claim、任務的 complete 或手機綁定。team/claim 的前端會要求首次領取者確認不能退出／解散隊伍，與一般免費任務領獎不同。

已用既有角色憑證簽發新活動 session 並通過共用 account info 的身份核對，唯讀驗證 raw snake_case 任務回應，確認已領時不寫入。沒有新的實機 POST 領獎成功紀錄，領取流程以離線回歸測試驗證。

2026-11-28 依目前[主程式](https://www.swordofjustice.com/pc/zt/20261022115521/assets/main-DTCitlhL.js)及[互動模組](https://www.swordofjustice.com/pc/zt/20261022115521/assets/tab-gH5u3Ghs.js)加入每日抽獎。前端提交 betDay / ticketCount，經既有攔截器轉為原始 HTTP 的 bet_day / ticket_count。

抽獎狀態欄位：bet_id 為當日投入紀錄 ID；ticket_count 為當日已投入張數；score 為可用券餘額。button_status 為 1 未登入、2 可投入、3 已投入、4 截止、5 已結算，另檢查 can_bet、phone_bound、max_tickets=5。display_date、server_time、bet_deadline 須為同一個台北日期；官方時間含 9 位小數，以 RFC 3339 解析。

bet_day 依官方前端 `betDay ?? ""` 處理：狀態有值時保留原格式（YYYYMMDD 或 YYYY-MM-DD）並須為同一天，不同天就停止；狀態沒有此欄位時送空字串，由伺服器決定當日輪次，工具不以本機日期猜填。2026-11-28 版本在缺少時直接停止，是排程未投入的可能原因（未取得排程紀錄確認），2026-12-10 修正。

抽獎活動從 2026-11-11 08:00 至 2027-01-01 23:59；工具在活動窗外不查抽獎 API。每日投入上限採台北時間 16:00 與伺服器 bet_deadline 較早者，另核對 server_time；17:00 開獎。即使帳上仍有券或 session 有效，截止後也不投入。

benefits 的 --claim 先領活動獎勵，再重讀抽獎狀態，僅在手機綁定、伺服器允許、尚未投入且餘額至少達設定張數（--tickets，1～5，預設 5；上限對應 max_tickets=5）時，以 ticket_count=設定張數提交一次，並確認狀態變為已投入同樣張數。今天已投過也跳過，不追加或修改；券不足不改投較少張，也不購券或充值。唯讀查詢不投入。代理使用 --claim 前須已有每日消耗該張數的使用者授權，同一授權無須每次重問。

寫入前重新確認日期與截止，寫入後重查同日 bet_id>0、ticket_count=5、can_bet=false 且 button_status 為 3/4/5，才回報已確認投入。POST 逾時、回應拒絕或驗證失敗時停止，不重送、不另開瀏覽器投入。這不是跨程序鎖，仍應避免同帳號平行執行。

當日只驗證公開 GET 原始回應與已截止時跳過；環境無可用 session，沒有實際扣券成功紀錄。登入後可投入回應與完整實機流程尚待驗證；投入張數（預設 5、自訂 1～5）、重查、跨日、截止、逾時及先領獎後投入由離線測試覆蓋。Hermes cron 設定沒有修改；排程須使用新版腳本、含 anniversary2026 的有效 store，且在台北時間 16:00 前執行。

## 會員名片

`nsh_benefits_core::member::fetch` 唯讀讀取會員中心的名片、權益與攜友摘要。只用前端會呼叫的 GET 路由，不寫入、不領取；結果不含 account token、roleInfoToken 或 cookie。

### 核對來源與路由

2026-12-10 核對台服會員中心公開前端：[入口頁](https://www.swordofjustice.com/h5/20260424/vip/index.html)載入的 [html0.e36eb4ca.js](https://www.swordofjustice.com/pc/zt/20260421095635/static/js/html0.e36eb4ca.js)（API 模組與 Vuex store）與 [pages-index-index.3f531293.js](https://www.swordofjustice.com/pc/zt/20260421095635/static/js/pages-index-index.3f531293.js)（名片、權益與攜友頁面）。手機版 [vipm](https://www.swordofjustice.com/h5/20260424/vipm/) 的路由表在 [chunk-common.e0a73769.js](https://www.swordofjustice.com/pc/zt/20260421095635/static/js/chunk-common.e0a73769.js)，與 html0 的 32 筆路由完全相同，頁面檔與發佈雜湊（`pubos_hash` 1aab978f）也相同。檔名含版本雜湊，網站更新後需重新核對。

API 根與 [免費福利 API](#免費福利-api) 相同，請求帶 account cookie、Origin、Referer。前端網頁版共 18 條 GET 路由（另有小程式專用的 `/activity/detail`、`/auth/token`）。未登入時，除公開的 `/activity/banners` 與 `/ccc-table-conf/fed-url` 外，這些路由都回 `{"code":20000,"message":"用戶未登入"}`，只用來確認路由存在，沒有嘗試前端以外的路徑。

| 路由（GET） | 用途 | 是否讀取 |
|---|---|---|
| `/public/nshm/common_activity_auth/login/info/account` | 共用帳號資訊，核對 aid、roleId、serverId、activityName | 是，必要 |
| `/activity/vip-card` | 個人名片 | 是，必要 |
| `/activity/home-page` | 權益、登入里程碑與各項計數 | 是，選用 |
| `/activity/referral/home` | 攜友首頁：身分、人數、返利總額、抽獎次數、活動時間 | 是，選用 |
| `/activity/referral/upstream-milestone` | 大神里程碑 | 僅 `is_upstream` 為 true |
| `/activity/referral/milestone` | 小芽里程碑 | 僅 `my_upstream.is_bound` 為 true |
| `/activity/gift-pack-info`、`/activity/referral/rebate-summary` | 禮包頁明細、返利逐人明細 | 否：首頁已含權益；返利明細含他人暱稱 |
| `/activity/referral/my-upstream`、`downstream-list`、`apply/queue`、`my-records`、`role-card`、`peripheral/gift` | 大神與隊員名單、申請紀錄、名片查詢、周邊（含收件資料） | 否：含他人角色名稱與 ID 或收件資料 |
| `/activity/referral/privilege`、`red-dot`、`/ccc-lottery/luck/record`、`/activity/banners`、`/ccc-table-conf/fed-url` | 特權、紅點、抽獎紀錄、橫幅、設定檔網址 | 否：與名片無關 |

### 身份核對

名片與首頁都沒有 `role_id`。流程先以 `login/info/account` 核對 session 的 aid、roleId、serverId 與 activityName（與福利領取相同的檢查），再讀名片：

- 名片的 `role_name`、`server_name` 與登入資料 `channelExtra.roleName`、`serverName` 兩邊都有值時必須相同，不同就停止並回傳錯誤，不顯示該名片。任一邊沒有該欄位時採用另一邊。
- 首頁的 `role_name` 與已驗證名稱不同時整份首頁不採用，攜友首頁帶有可比較的數字 `role_id`（0 視為未填）且與 session 不同時整份攜友資料不採用；兩者都以該區的狀態列說明，名片其餘部分照常回傳。
- `MemberProfile.role_id` 取自已通過核對的 session。session 的 `site` 不是 vip 時不送出任何請求。

### 名片 vip-card

欄位來自擁有者以自己的帳號做的唯讀查詢（只列欄位與型別）：`appellation`、`avatar`、`gang`、`job_name`、`login_days`、`personal_sign`、`rank_badge`、`role_name`、`season_name`、`server_name`、`title`、`vip_level`、`vip_title`；`rank_badge[]` 為 `gameplay_name`、`level_name`、`level`、`sub_level`。型別：`appellation` 是非空文字，`title` 在該帳號是空字串；`login/info/account` 的 `channelExtra.level`、`jobId` 是整數，`nickname` 為空。前端另會讀 `info_items`（每項 `{label, value}`）與 `rank_list`（未顯示）；擁有者列出的欄位不含這兩個。

| 名片欄位 | MemberProfile | 規則 |
|---|---|---|
| `role_name` | `role_name` | 見身份核對；沒有時用登入資料的 `roleName` |
| `server_name` | `server_name` | 同上，登入資料為 `serverName` |
| `job_name` | `school` | 流派，不轉換 |
| `gang` | `guild` | 幫會 |
| `avatar` | `avatar` | 只接受 https 且主機為 `easebar.com` 或其子網域的網址；有帳密、連接埠、空白或反斜線的一律略過。官網把它當 `<img src>`，用在名片與分享圖，工具不下載 |
| `personal_sign` | `signature` | 去掉遊戲色碼：以 `#` 接英文字母或底線的標籤（`#cffffff`、`#Color_Default` 等），規則與官網前端相同；去完沒有文字就略過 |
| `vip_title` | `vip_title` | 名片優先，沒有時用首頁的 `vip_title` |
| `vip_level` | details「會員等級」 | 非負整數 |
| `login_days` | details「累計登入天數」 | 非負整數 |
| `appellation` | details「名片稱謂」 | 獨立欄位，不併入 `vip_title` |
| `title` | details「名片標題」 | 獨立欄位；空字串不呈現 |
| `info_items[]` | details，名稱用 `label` | 沿用官網分類，內容為 `value` |
| `season_name` | details「賽季」 | 官網顯示在段位上方 |
| `rank_badge[]` | details「段位・{gameplay_name}」 | 內容為 `level_name`，並附（等級 `level`，子等級 `sub_level`）；`rank_badge` 為 null 或缺少時，官網顯示「目前階段已過期，請重新登入遊戲獲得最新數據」，改成 details「段位」的狀態列；空陣列不補官網的預設段位 |
| 登入資料 `level`、`jobId` | details「角色等級（登入資料）」「職業編號（登入資料）」 | 整數，0 視為未填；名稱帶「登入資料」以免與會員等級、流派混淆 |
| 登入資料 `nickname` | details「暱稱（登入資料）」 | 非空才呈現 |

段位圖示是官網的本機素材：`level` 1–6 對應 `images/duanwei/{level}.png`，`level` 0 且 `sub_level` 2–5 對應 `0_{sub_level}.png`，不是伺服器給的網址，所以不處理。文字欄位一律把空白與控制字元收成單一空格，空字串或超過 256 字視為沒有。

### 權益 home-page

`benefits[]` 欄位為 `gift_type`、`gift_name`、`status`、`claim_time`、`vip_level_name`、`reward_desc`、`rewards`、`next_level_name`、`next_reward_desc`、`next_rewards`；`milestones[]` 為 `login_count`、`reward_desc`、`status`、`rewards`。前端另讀 `vip_level`、`vip_title`、`avatar`、`role_name`、`next_level_name`、`login_count`、`total_benefit_count`、`unlocked_benefit_count`、`claimable_benefit_count` 與 `red_dot_*`；獎勵項目為 `prize_name`、`prize_count`、`prize_icon`。

- 每個禮包一列，名稱為 `gift_name`（沒有時用官網的分類名），內容依序為「類型」（`gift_type`：1 日禮包、2 週禮包、3 月禮包、4 賽季禮包）、「狀態」（1 未解鎖、2 可領取、3 已領取、4 可補領差額，其他數值顯示「狀態碼 N」）、「獎勵」（`名稱×數量` 以「、」相連，沒有清單時用 `reward_desc`）、「解鎖等級」、「上次領取」（台北時間，接受 RFC 3339、秒或毫秒時間戳，2000 年以前與 0 視為沒有紀錄）、「下一級」（`next_level_name` 與下一級獎勵）。`prize_icon` 不收。
- 每個登入里程碑一列，名稱「登入 N 天獎勵」，內容為狀態（1 未解鎖、2 可領取、3 已領取）與獎勵；前面另有「登入里程碑進度」（`login_count`）與「已解鎖權益」（`unlocked_benefit_count` / `total_benefit_count`）。
- `claimable` 為禮包狀態 2 或 4 加上里程碑狀態 2 的數量，與領取流程判斷的項目一致，不採用網站的 `claimable_benefit_count`；只有首頁沒有禮包與里程碑清單時，才退回該計數。
- 官網的「登入好禮」「尊榮閣權益」等卡片是前端寫死的內容，不是 API 資料，不收。

### 攜友 referral

攜友首頁欄位依前端使用情況讀取：`is_upstream`、`my_upstream.is_bound`、`downstream_count`、`rebate_total`、`lottery.remaining`、`now`、`start_time`、`end_time`、`settle_end_time`、`extra_lottery_expire_time`、`role_id`。`invite_code`、`upstream_role_name` 等不收。

| friends 列 | 條件 | 內容 |
|---|---|---|
| 本期活動 | 有 `now` 與活動時間 | 尚未開始、進行中、本期已結束（結算期內加註「返利結算中」） |
| 大神身分、小芽身分 | 欄位為布林值 | 已開啟／未開啟、已綁定大神／未綁定 |
| 已邀請小芽、我的返利、攜友抽獎次數 | 欄位為非負整數 | `N 人`、返利總額、`餘 N 次` |
| 大神里程碑進度、大神待領獎勵 | 僅 `is_upstream` 為 true | 目前完成人數／最高階人數與已領取階數；`claimable` 為真且 `claimed` 為假的階段與其門檻 |
| 返利結算 | 僅 `is_upstream` 為 true | 與官網相同的判斷：`now` 不晚於 `end_time` 為實時累計；之後 `now` 早於 `settle_end_time` 為結算中，否則已結算；附發放日期（台北時間） |
| 小芽里程碑進度、小芽待領獎勵 | 僅 `my_upstream.is_bound` 為 true | `total_score`／最高階分數與已領取階數；待領階段與其分數門檻 |

里程碑清單：大神每階為 `brought_count`（門檻人數）、`level`、`prize_id`、`claimable`、`claimed`，進度為頂層 `brought_count`；小芽每階為 `required_score`、`milestone`、`prize_id`、`claimable`、`claimed`，進度為頂層 `total_score`，`required_score` 為 0 或缺少的階段官網稱「加入隊伍」。數字缺少時與官網一樣視為 0，`claimable`、`claimed` 用與前端 `!!` 相同的判斷。官網在 `now` 晚於 `end_time` 或 `extra_lottery_expire_time` 後，把未領取的階段一律顯示為「已結束」，所以待領獎勵改為「本期已結束，N 階未領取（官網標示為已結束）」。未參加的身分不送出請求也不加列；獎勵名稱要查另一份設定檔（`prizes-mark`），這裡只列門檻。這些里程碑獎勵不在 `claimable` 內，領取流程也不會領取。

### 選用端點的狀態

首頁與攜友（含里程碑）是選用端點：被網站拒絕（code 非 0）時，以「未取得：網站拒絕（code=…）：訊息」放進該區（benefits 的「權益查詢」、friends 的「攜友查詢」，里程碑為「大神里程碑」「小芽里程碑」）；連線失敗為「未取得：請求失敗（原因）」，回應格式改變為「未取得：…」；名片其餘資料照常回傳。名片與登入資料本身失敗或身份不符才回傳錯誤，網站拒絕時是 `Error::Rejected`，與其他核心流程一致。

### 尚未驗證

- 已以目前綁定角色唯讀確認攜友首頁會回傳活動專用的不透明 role_id，與數字遊戲 UID 格式不同。身分沿用已核對的會員登入；若攜友首頁提供數字 UID 則另外比對。兩種身分的里程碑與結算各狀態以官網欄位及離線測試覆蓋。
- `info_items`、`rank_list` 不在擁有者列出的名片欄位內，`info_items` 的處理只依前端的使用方式。
- 首頁的頂層計數與 `claim_time` 的實際型別未逐一確認，兩者都以多種型別容錯解析。
