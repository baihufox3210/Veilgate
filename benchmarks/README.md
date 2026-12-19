# 客服工單對照

在同一個 release Gateway 上設定本地與雲端模型、相同的資料保護政策，以及 usage store。若政策情境要驗證雲端轉本地，將 Taiwan ID 納入 `never_cloud`。保留執行時的設定版本與設備資料。

```sh
python3 benchmarks/compare.py \
  --deployment '填入 Gateway commit、release、設備、模型和政策版本' \
  --warmup 1 --repeats 3 --output /tmp/veilgate-comparison.json
```

若 Gateway 需要驗證，從環境提供有權使用三組路由並讀取自身 usage 的 `VEILGATE_BENCH_KEY`。輸出包含實際使用的 provider 和模型、拒絕、改派、失敗、備援、生成 token、Gateway 價格估算與可比標記。Gateway 價格是生成 token 的估算。供應商帳單需另取。可用 `--local-generation-usd-per-hour` 傳入本地每小時假設費率並在送件中註明依據。此費率僅乘上沒有備援的本地生成時間。

每個工單用同一段提示詞和四個固定欄位評分。答案需可解析為 JSON，欄位值忽略大小寫和首尾空白後逐項核對。三組共同子集要求該工單的所有重複執行都成功，且強制路由組須由指定端回答。政策拒絕與改派保留在全樣本分母。輸出以最近秩法計算共同子集 p50 和 p95，並保留每個延遲欄位的有效樣本數。首段文字是客戶端收到第一個非空答案片段的時間，另列 Gateway 內部時間。

初賽的函式基線可用 `cargo run -p veilgate-cli -- evaluate --iterations 3` 重跑。模擬上游逐字對照可用 `cargo test -p veilgate-tests --test gateway_flow ticket_preview -- --nocapture` 重跑。模擬結果用於驗證請求處理流程。

## 初賽基線

使用上述指令以 debug profile、內嵌 fixture、三輪函式量測重跑。延遲依機器和執行狀態而變。

| 測量 | 母數 | 本次結果 | 適用範圍 |
|---|---:|---:|---|
| PII 偵測 | 52 段文字，60 個標註，18 段負例 | 命中 59／60，誤報 0 | 預設 finder 依類型和值比對。上游遮罩與回覆還原另用 gateway 測試。 |
| 規則路由 | 600 筆標註 | 一致率 83.8% | `assess_complexity` 將 Simple 映射本地，其餘映射雲端。實際路由還受分析模型、政策、手動選擇和備援影響。 |
| 遮罩函式延遲 | 52 × 3 次 | p95 1640.6 µs | `redact_personal_data` 單函式。 |
| 路由函式延遲 | 600 × 3 次 | p95 9091.3 µs | `assess_complexity` 單函式。 |

函式延遲未經 gateway、vault 或 provider。姓名漏判是合成句「王小明明天要來公司面試」中的人名。

| 標註 | 規則判本地 | 規則判雲端 |
|---|---:|---:|
| 本地 | 213 | 57 |
| 雲端 | 40 | 290 |

初賽上游對照使用同一則合成工單。單輪與雲端 HTTP 500 案例，最新使用者訊息中的郵件變為 `[EMAIL_1]`，本地備援沿用雲端嘗試的遮罩訊息。多輪案例的歷史聯絡郵件變為 `[EMAIL_1]`，最新使用者訊息使用 `[EMAIL_2]`。測試掃描完整模擬雲端請求並檢查兩個原始郵件值皆未出現。逐字對照取最新使用者訊息，佔位符說明與歷史訊息另外由 gateway 組裝。
