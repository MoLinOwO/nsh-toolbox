---
name: swordofjustice-session
description: 管理逆水寒台服官網會員中心、簽到與臨時活動福利，包括登入 session 擷取與恢復、免費領獎及使用已有券參與抽獎。當使用者要求查詢或領取自己帳號的官網福利、參加活動抽獎、恢復登入或重新綁定時使用。
---

# 逆水寒台服官網福利

用 `scripts/sword_session.py` 管理 swordofjustice.com 台服官網會員中心與簽到福利活動頁（vip、official）的已登入 session。Repository 名稱為 nsh-tw-web-benefits，skill 識別名稱為 swordofjustice-session。

本 repo 目前沒有桌面 GUI 或 EXE 包裝，玩家使用 Python CLI。完整 standalone Linux 安裝與操作流程見 [README.md](README.md#玩家快速流程linux)；本 skill 僅供代理遵循下列授權、判斷與安全規則。

## 適用範圍

只處理使用者自己的帳號與已授權的角色綁定。工具**不繞過 CAPTCHA 或 NetEase 驗證**：角色綁定與驗證一律由使用者手動完成，工具只擷取與重用既有的授權憑證。

## 關鍵機制

本機帳號的測試顯示，登出後仍可用既有 `roleInfoToken` 簽發活動 session。這是當次觀察，不是網站保證的長期介面契約：

| 層 | 登出後 | 備註 |
|---|---|---|
| `L36NAXX2HMT_UNISDK_TOKEN` / `_AUTH` | 依網站登入流程而異 | 工具的 logout 不會主動清除這兩枚 cookie |
| `nshmhmt_common_h5_account_token` | 登出 API 回應要求刪除 | 不能僅憑 Set-Cookie 判定伺服器是否撤銷舊 token |
| `roleInfoToken` | 測試中仍有效 | 觀察到的 JWT payload 為 exp / roleId |

恢復路徑是拿仍有效的 `roleInfoToken` 換一份新的 activity account token，再按需要寫回瀏覽器 cookie。token 過期、被拒絕或網站重新要求驗證時，需要使用者手動綁定；不能只靠本地 exp 推定伺服器一定接受。

詳細 API 與欄位見 [references/protocol.md](references/protocol.md)。

## 常用指令

```powershell
python scripts/sword_session.py capture vip --wait 180   # 開頁面監封包，等使用者手動綁定
python scripts/sword_session.py restore vip --browser    # 重簽 token 並注入 Edge、重新載入頁面
python scripts/sword_session.py logout vip --browser     # 伺服器登出 + 清 Cookie 與 localStorage
python scripts/sword_session.py status                  # 用已保存 session 打 API 檢查有效性
python scripts/sword_session.py list                    # 列出各站 session 與 roleInfoToken 有效期
python scripts/sword_session.py mint official            # 用已擷取的 roleInfoToken 為另一站簽發
python scripts/sword_session.py refresh vip              # 失效時重簽，失敗則退回要求手動綁定
python scripts/sword_session.py benefits all             # 唯讀查詢已選活動狀態
python scripts/sword_session.py benefits all --claim     # 依下方規則核對領取與扣券授權
```

常設站點為 vip（會員中心）與 official（週三小確幸）；臨時活動 anniversary2026 的使用方式與截止日期見下節。以上指令從 skill 根目錄執行，或把腳本路徑換成安裝位置的絕對路徑。

## 臨時活動與截止時間

anniversary2026 對應 [二週年活動](https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/)。任務與組隊到 2027-01-01 23:59，已達成獎勵領取到 2027-01-15 23:59。規則未明示時區，工具採台北時間 UTC+8 作本地上限並尊重伺服器 phase。2027-01-16 00:00+08:00 起禁止該活動的登入、查詢與寫入，不因舊 session 仍有效而延長。

同一角色可先 `mint anniversary2026 --source vip`，再用 `benefits anniversary2026` 唯讀核對。需要活動角色綁定時由使用者在網頁手動完成。store 裡沒有 `anniversary2026` session 或活動已到期時，`all` 照常只處理 `vip` 和 `official`。

`--claim` 會自動處理每日「查看今日爆料」（task_id=1001）。工具讀取並輸出官方當日爆料，再回報完成，重新查詢確認可領後領獎，最後確認已領。限預熱／預約階段且未鎖定，完成上限為 2026-11-27 10:00+08:00。內容未公布、已領或已截止時跳過完成，已完成待領則直接領取。跨台北午夜停止，每日未領獎勵不跨日保留。

其他任務與個人里程碑只領伺服器已完成且可領的獎勵。預約、其他任務條件、組隊與手機驗證由使用者手動完成。組隊預約獎勵會鎖隊，須手動確認。

抽獎從 2026-11-11 08:00 至 2027-01-01 23:59，每日台北時間 16:00 截止、17:00 開獎。`benefits anniversary2026 --claim` 與納入該活動的 `benefits all --claim` 會先處理可領的活動獎勵，再重查並依資格投入 5 張已有券。每日一筆，提交後張數鎖定。已有投入（含 1～4 張）或券餘額不足 5 張時跳過。

預熱 tab=1 只在 server phase=2/3/6 領取；週年 tab=2/3 與個人里程碑只在 phase=3/4 領取。未知狀態、locked 或 ended 一律不寫入。每項寫入前後均重查，過期時不嘗試其他途徑或重送。參見 [臨時活動說明](README.md#臨時活動二週年預約與任務) 與 [API 記錄](references/protocol.md#二週年臨時活動)。

## Standalone 使用

玩家安裝方式、Linux CLI 範例與目前驗證範圍集中於 [README.md 的 standalone Linux 流程](README.md#玩家快速流程linux)。代理應依本 skill 的授權規則處理使用者要求，不應把文件範例當成已執行的領獎操作。

## 執行前提

- capture 與帶有 --browser 的指令需要 Chrome 或 Edge 開啟遠端偵錯。固定 9222 埠使用全域參數 --cdp-url http://127.0.0.1:9222，透過 /json/version 取得 WebSocket 位址。不帶 --cdp-url 時才讀 --edge-udd 所指目錄的 DevToolsActivePort；參數名稱保留 edge，但目錄也可屬於 Chrome。--cdp-url 優先，工具不會核對位址與資料目錄是否相符。
- Chrome 與 Edge 的 9222 啟動指令及檢查方式見 [README.md](README.md#首次綁定或重新擷取)。Chrome 136 起需使用非預設的 --user-data-dir；兩種瀏覽器不能同時占用 9222。只允許本機 CDP 位址。
- 需要 Python 3.10 以上及 `requirements.txt` 中的套件；安裝方式見 [README.md](README.md#安裝)。
- 首次使用需要 `capture`：由使用者在瀏覽器手動登入、驗證並綁定角色，工具從封包或 localStorage 取得 `roleInfoToken`。先讀下方「重新擷取與目前限制」。

## MCP、瀏覽器與 HTTP 的依賴

這個 skill 不使用 Chrome DevTools MCP，也不依賴 MCP 伺服器存在。所有能力都在 `scripts/sword_session.py` 內，用 `requests` 直接打 API、用 `websocket-client` 直接講 CDP。

其中**恢復路徑完全不需要瀏覽器**：

```python
import sword_session as S
store = S.load_store(S.DEFAULT_STORE)
session = S.build_session("vip", store["vip"]["role_info_token"], None)
```

`build_session` 只做 HTTP 呼叫，簽發出來的 `account_token` 拿去打活動 API 即可，完全不碰 CDP。`--browser` 只是選擇要不要順便把 cookie 注入 Edge 讓頁面顯示登入狀態。

各指令需要的條件：

| 操作 | 瀏覽器／CDP | MCP |
|---|---|---|
| capture、重新手動綁定 | 需要 | 不需要 |
| restore 不帶 --browser、mint、status | 不需要，只需有效的本地憑證 | 不需要 |
| restore --browser、logout --browser | 需要 | 不需要 |
| refresh | 重簽成功時不需要；退回 capture 時需要 | 不需要 |
| benefits（包含 --claim） | 不需要，只需已保存的有效 session | 不需要 |

## 簽到與免費領獎

先用 `benefits all` 唯讀查詢。只授權免費簽到或領獎時，可依授權對常設站執行 `benefits vip --claim` 或 `benefits official --claim`。確定 `all` 只涵蓋這兩站時，也可用 `benefits all --claim`。

**任何納入二週年的 `--claim` 都須已有使用者明示的每日投入 5 張已有券授權。** 已有授權可在原範圍內沿用，無須每次確認。只要求查詢或只授權免費領獎時，對二週年維持唯讀。CLI 以同一個 `--claim` 觸發二週年領獎與抽獎投入。

常設範圍為 official 今日簽到，以及 vip 日／週／月／賽季禮包、補領差額與累計登入獎勵；另可處理上述臨時活動的已完成獎勵。根據伺服器狀態選擇可領項目，已完成與未達條件的跳過，不修改資格或時間。

工具會先驗證所有所選站點的帳號、角色、伺服器、活動及回應格式，再開始操作；all 模式身份混用會拒絕。每項領取前後都查狀態，POST 只送一次。逾時、格式改變、網站拒絕或結果不明時停止並報告，不能重試同一項、切換另一個帳號的 token，或改用瀏覽器再次點擊以規避結果不明。

若登入失效，回到手動綁定／恢復流程。單次最多支援 32 項。回報時區分本次確認、原本已完成與未達條件，實際領獎或投入以伺服器重查結果為準。Hermes 的版本、session 與執行時間條件見 [二週年活動說明](README.md#臨時活動二週年預約與任務)。

2026-10-26 本機帳號的今日簽到與可解鎖會員獎勵已完成，因此當日只驗證了實機查詢及跳過分支；可領取時的寫入與驗證流程以 mock 測試覆蓋。具體 API 見 [references/protocol.md](references/protocol.md#免費福利-api)。

## 重新擷取與目前限制

同一帳號的 session 失效時，可先嘗試一次 restore；若角色憑證被拒絕，改為手動綁定並 capture，不要反覆重簽。重新擷取指令為：

```powershell
python scripts/sword_session.py capture vip --wait 300
```

目前 capture 會取 localStorage 裡第一枚含 roleId 的 *_roleToken，沒有依活動、到期時間或本次登入篩選，也沒有保存前的身份確認。因此它可能在使用者完成新綁定前，就讀到舊帳號或過期 token；增加 --wait 不會解決這點。不能把 capture 成功解讀成「已取得本次新憑證」。

重新綁定時先在使用者授權的乾淨、專用瀏覽器資料目錄操作，避免舊登入殘留；擷取後用 list 核對 aid、role_id、server_id，並與頁面上的角色核對。身份不符就停止，不要注入或執行後續活動。不能為了排查清除整個日常瀏覽器的 cookie。

目前尚未實作：只接受本次新綁定憑證、保存前身份確認、帳號隔離。現有測試沒有涵蓋真實的新使用者首次綁定，不得宣稱已完成該流程的端到端驗證。

## 換人使用會發生什麼

`roleInfoToken` 是伺服器簽發給**特定帳號**的 JWT，payload 含 `roleId` 與 `exp`，簽章由伺服器驗證。實測結果：

- 拿 A 帳號的 `roleInfoToken` 簽發，得到的 `channelExtra` 一律是 A 的 `roleId` / `roleName` / `serverId`，換 activity 也一樣（`roleInfoToken` 不分站點）。
- 偽造 JWT（改 `roleId` 但保留原簽名）會被伺服器拒絕：`code=5`「数据错误」。

持有有效 roleInfoToken 的人能重用對應角色的活動登入權限。不要分享 token、sessions.json、其備份或瀏覽器 profile；不要把一次篡改被拒絕的測試擴大解讀為完整的安全保證。

其他人在自己電腦使用時，交付 repo 即可。他們需安裝 Python 與 requirements.txt 依賴，以自己的 Chrome 或 Edge 完成手動綁定並保存自己的 session。首次綁定需要 GUI 瀏覽器；Linux headless 在取得有效 session 後，可透過 HTTP 執行 restore（不帶 `--browser`）、status、mint 與 benefits。Linux 完整流程尚未實機驗證；目前 capture 讀取舊 token 的限制見「重新擷取與目前限制」。

預設 session 路徑：Windows 為 `%LOCALAPPDATA%\sword-session\sessions.json`，`LOCALAPPDATA` 未設定時退回使用者 home 下的 `AppData/Local`；Linux 為 `${XDG_STATE_HOME:-$HOME/.local/state}/sword-session/sessions.json`。Linux 預設 Edge 設定目錄為 `${XDG_CONFIG_HOME:-$HOME/.config}/microsoft-edge`。相對的 XDG 變數會忽略並使用 home 下的預設目錄。POSIX 每次儲存都將 session 檔設為 `0600`；新建的最末層 store 目錄設為 `0700`，既有目錄權限不變。檔案仍是明文憑證，不是加密保管。這些預設值都是每位 OS 使用者共用，不是每個遊戲帳號一份。

既有自訂 session 檔不會自動搬到新預設位置。若此前已用自訂位置（例如 Hermes 工作流程指定的位置），請繼續在所有指令加上 `--store /path/to/your-existing-session.json`，並以自己的實際路徑取代範例值。

在同一台電腦管理多個人的帳號時，至少要分開瀏覽器 User Data 目錄與 --store 檔案，所有指令都指定相同的一組路徑；--store 本身不會隔離瀏覽器：

```powershell
python scripts/sword_session.py --edge-udd 'D:\SwordProfiles\user-a' --store 'D:\SwordSessions\user-a.json' capture vip --wait 300
python scripts/sword_session.py --store 'D:\SwordSessions\user-a.json' mint official --source vip
python scripts/sword_session.py --edge-udd 'D:\SwordProfiles\user-a' --store 'D:\SwordSessions\user-a.json' restore vip --browser
```

路徑為示例，瀏覽器需事先以對應 User Data 目錄開啟遠端偵錯。工具不會自動建立或啟動這些 profile。同一份 store 只能保存同一個帳號的資料：restore / mint 的來源選擇會退回另一個活動的 token，沒有核對是否同一帳號。

## 重要行為細節

- 同一角色的 roleInfoToken 已驗證可簽發 vip、official 與 anniversary2026 的 session；臨時活動不能超過自己的期限。
- logout --browser 會刪除共用的活動 account cookie，以及目前網頁 origin 下所有符合 roleToken / loginAid 的 localStorage key，可能影響同源的其他活動；它不會完整清除 UniSDK 登入。只有使用者要求登出或測試時才執行。
- 不使用全瀏覽器 cookie 清除操作，也不使用未確認存在的 Storage.clearCookies 方法。
- POSIX save_store 會將 session 檔設為 `0600`，但不會調整既有 store 目錄的權限；檔案仍未加密。Windows ACL 設定依 Windows 實作處理，不能宣稱資料已加密。
- status 的 code=0 代表該 API 接受 session；不能單靠它證明瀏覽器頁面顯示登入。restore --browser 後另行讀取頁面，核對角色及登出入口。
- 連線失敗先查網路或 CDP，不要直接推定 token 過期。需要重新啟動瀏覽器時，保留使用者原有分頁與 profile，遵循當前授權。

## 驗證

WSL Ubuntu 24.04 / Python 3.12.3 的隔離 venv 已安裝依賴，48 項測試通過，包含 POSIX session 檔 `0600` 與新建末層 store 目錄 `0700`。CLI `--help`、`list`、缺少 store 的 `status` smoke checks 預期結果為退出碼 0／0／2。這不涵蓋 Linux 瀏覽器、live binding 或實際獎勵領取。

```powershell
python -m unittest discover -s scripts -p 'test_*.py' -v
```

單元測試不需網路，涵蓋 JWT 解析、來源選擇、指令註冊與 cookie 名稱等不變量。改動腳本後必須跑一次。

## 排查

- 頁面顯示「未登入」但 `status` 正常：瀏覽器端 cookie 沒注入，用 `restore --browser` 重跑。
- `restore` 報簽發失敗：多半是 `roleInfoToken` 過期，需要使用者重新手動綁定並再 `capture`。
- `capture` 抓到 token 但角色是「未綁定」：使用者只登入了 UniSDK，還沒綁定角色，請在頁面上完成綁定。
