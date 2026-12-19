# 客服工單對照

在同一個 release Gateway 上設定本地與雲端模型、相同的資料保護政策，以及 usage store。若政策情境要驗證雲端轉本地，將 Taiwan ID 納入 `never_cloud`。保留執行時的設定版本與設備資料。

`support_tickets.json` 保留原本四張英文工單供快速測試。繁中資料有 [6 張開發工單](support_tickets_zh_hant_development.json) 與 [24 張保留工單](support_tickets_zh_hant_heldout.json)，兩組使用相同提示詞，包含單輪、多輪更正、全形電話、無個資工單與政策限定本地案例。需要先用開發資料調整提示詞或選模門檻。這 6 張工單只供試跑；設定正式門檻前須擴充開發資料。標成 `heldout` 的資料不輸出選模 profile 候選。

```sh
python3 benchmarks/compare.py \
  --fixture benchmarks/support_tickets_zh_hant_heldout.json \
  --deployment '填入 Gateway commit、release、設備、模型和政策版本' \
  --warmup 1 --repeats 3 --output /tmp/veilgate-comparison.json
```

上述設定共送出 288 次請求，包含 72 次暖機。隔離環境的限速需允許預期流量；基準速度很快時可先調整測試環境的 `RATE_LIMIT_REQUESTS`。

若 Gateway 需要驗證，從環境提供有權使用三組路由並讀取自身 usage 的 `VEILGATE_BENCH_KEY`。輸出包含實際使用的 provider 和模型、拒絕、改派、失敗、備援、生成 token、Gateway 價格估算與可比標記。Gateway 價格是生成 token 的估算。供應商帳單需另取。可用 `--local-generation-usd-per-hour` 傳入本地每小時假設費率並在送件中註明依據。此費率僅乘上沒有備援的本地生成時間。

每組報告 JSON 可解析率（有回答為分母）、解析後的欄位正確率，以及一次取得可用摘要的比率（全部請求為分母，包含拒絕、失敗、政策改派與備援）。四欄皆正確才算可用。欄位值忽略大小寫和首尾空白，僅 `issue` 可設定多個接受的同義值。工單可提供單輪的 `ticket` 或最後一則為使用者的 `messages`，提示詞加在最後一則使用者訊息開頭，前面的對話原樣送入 Gateway。

逐筆結果含 `field_matches` 和 `finish_reason`。排查合成開發工單時，可用 `--save-answers` 將模型答案寫入報告。保留集報告只儲存評分及請求結果。Markdown 圍欄屬於格式錯誤，原始答案必須可直接交給 JSON 解析器。

共同子集以「同工單、同重複序號」配對，三組皆成功且強制路由組由指定端回覆才納入。單輪失敗只排除該輪。報告有納入與排除母數、配對 ID、各欄延遲的有效樣本數及最近秩法 p50／p95。首段文字是客戶端收到第一個非空答案片段的時間，另列 Gateway 內部首段文字和總延遲。

成本摘要分列雲端生成估算、本地生成假設及有分析／生成用量的請求數。價格或 token 用量缺漏的列保留為不可比。每張可用摘要的生成估算在全部請求都有可用價格、無備援，且至少有一張可用摘要時才計算。

初賽的函式基線可用 `cargo run -p veilgate-cli -- evaluate --iterations 3` 重跑。模擬上游逐字對照可用 `cargo test -p veilgate-tests --test gateway_flow ticket_preview -- --nocapture` 重跑。模擬結果用於驗證請求處理流程。

### 繁中開發試跑

在隔離的 release Gateway 使用 `qwen4-abliterated` 與 `claude-haiku-5-5`，同一批 6 張開發工單，每組一輪。初版 Qwen 的本地與 Auto 回覆都包在 Markdown 圍欄。修訂提示詞要求直接輸出 JSON，並要求 `issue` 只寫核心問題。同期修正自訂限定本地規則被重疊遮罩範圍掩蓋的問題。

| 選擇方式 | JSON 可解析（初版 → 修訂） | 可用摘要（初版 → 修訂） |
|---|---:|---:|
| 本地 | 0／6 → 6／6 | 0／6 → 5／6 |
| 雲端 | 4／6 → 6／6 | 2／6 → 3／6 |
| Auto | 0／6 → 6／6 | 0／6 → 6／6 |

初版全雲端 6 次均由雲端回答。修訂版有 1 次按合成 ID 規則改派本地，Auto 的 6 則答案皆由本地回覆。兩輪各只有 6 張開發工單，這批結果用於定位格式問題與驗證政策，保留集另行評估。

### 繁中保留集實跑

以 `927c47b` 加上限定本地範圍重疊修正的 release binary，在隔離 Gateway 跑 `support-tickets-zh-hant-heldout-v2`。24 張工單、每組兩輪、共 144 次請求。兩端模型沿用開發試跑的設定，分析使用 Hybrid，重試設為 0、上游逾時 40 秒。兩端模型在前面的開發試跑已使用過，本輪額外暖機次數為 0。延遲由透過 SSH 隧道的客戶端量測。

| 模式 | JSON 可解析 | 全樣本可用摘要 | 42 個共同輪次可用摘要 | 共同輪次首段 p50／p95 | 共同輪次總延遲 p50／p95 |
|---|---:|---:|---:|---:|---:|
| 本地 | 48／48 | 22／48 | 16／42 | 0.74／1.75 s | 0.95／1.96 s |
| 指定雲端 | 48／48 | 16／48 | 10／42 | 2.17／3.69 s | 2.37／3.84 s |
| Auto | 48／48 | 21／48 | 15／42 | 0.78／1.76 s | 1.00／1.99 s |

沒有技術失敗。指定雲端有 6 次因合成 ID 政策改派本地，包含個資只在歷史輪次的案例。這 6 次保留在全樣本，從共同輪次排除。Auto 全數由本地回答，當次未啟用實證選模 profile。在至少一個指定端交付可用摘要的 26 個輪次中，Auto 有 21 個輪次也交付可用摘要。這個樣本下保留現行本地預設，暫不新增雲端門檻。

問題欄 `issue` 命中本地 22／48、指定雲端 16／48、Auto 21／48。其餘欄位每組至少 47／48。這是固定同義詞表的比對結果，保留集未留原始回覆，無法從本報告分辨表外同義詞與內容錯誤。待以新的開發工單驗證問題欄的評分，再凍結下一版保留集。指定雲端組實際雲端回答的 42 次生成費估算為 US$0.0066344。分析、供應商帳單及本地成本未合計，暫不計算節省比例。

保留集 SHA-256 為 `fa981d37e1be9c511d3838eae0d704bfbf2c52c05e3f38832031388e21fd1dc7`，runner 為 `7ab57ee59351c93f61aff8674a90cf2d2e89945f5e6218373219e4c0002d1029`，release binary 為 `7874566e23f6b1133e7b87044acdf2c65cf1140f0d84a025524d7f3dedadf724`。當次 benchmark 已含 gateway 路由修正，管理介面的規則測試修正另以整合測試驗證。

## 初賽基線

使用上述指令以 debug profile、內嵌 fixture、三輪函式量測重跑。延遲依機器和執行狀態而變。

| 測量 | 母數 | 本次結果 | 適用範圍 |
|---|---:|---:|---|
| PII 偵測 | 52 段文字，60 個標註，18 段負例 | 命中 59／60，誤報 0 | 預設 finder 依類型和值比對。上游遮罩與回覆還原另用 gateway 測試。 |
| 遮罩函式延遲 | 52 × 3 次 | p95 1640.6 µs | `redact_personal_data` 單函式。 |

函式延遲未經 gateway、vault 或 provider。姓名漏判是合成句「王小明明天要來公司面試」中的人名。

初賽上游對照使用同一則合成工單。單輪與雲端 HTTP 500 案例，最新使用者訊息中的郵件變為 `[EMAIL_1]`，本地備援沿用雲端嘗試的遮罩訊息。多輪案例的歷史聯絡郵件變為 `[EMAIL_1]`，最新使用者訊息使用 `[EMAIL_2]`。測試掃描完整模擬雲端請求並檢查兩個原始郵件值皆未出現。逐字對照取最新使用者訊息，佔位符說明與歷史訊息另外由 gateway 組裝。

## 請求分類與候選檢查

`cargo test -p veilgate-tests --test gateway_flow shadow_classification` 會從同一份 [分類案例](request_classification.json) 驗證原生聊天、原生串流和 OpenAI 相容入口。分類包含主意圖、是否需要對話上下文、輸入與工具需求、處理狀態和字數。引用索引從零開始，只計使用者與助手訊息。未知意圖保留為 `unknown`。這版使用明確指令開頭和可辨識的引用線索，分類結果用於比較。

原生串流透過 `analysis_completed` 回傳分類與量測時間。最終回應的 `routing` 包含相同資訊，以及本地與雲端候選的檢查結果。管理者可在自訂路由 YAML 的模型項目填寫 `capabilities: [image, audio, file, tools]`。省略代表未宣告，空陣列代表未支援這四種能力。工具已啟用代表候選模型需要能處理工具呼叫，查詢是否有合適工具會保留待查證。雲端候選即使具有能力也會標為 `needs_egress_check`，仍須檢查實際送出的資料。候選檢查以預設模型或指定模型為範圍，現行選路、資料政策和備援仍由 Gateway 決定。

三組比較記錄任務類型、最初路由與最終 provider。報告的 `offline_replay` 使用同一案例和重複序號的成功強制路由結果，模擬本地優先、最低已知生成成本和事後最佳品質。拒絕、改派與失敗保留在原始結果和全樣本分母。最低成本策略在該配對的候選費用均有資料時才計算，若涉及本地需提供每小時生成成本假設。回放只估算生成成本，分析、備援與帳單仍須另外量測。會改變狀態的工具任務應在模擬服務實跑。

### 模型能力強制檢查

使用自訂路由 YAML 宣告模型能力後，可設 `ENFORCE_MODEL_CAPABILITIES=true`。圖片、音訊、檔案、未知輸入類型及會收到工具定義的請求，在模型能力欠缺或未宣告時會在生成前回傳錯誤。備援候選也須通過同一檢查。文字本身的查詢意圖仍只用於比較。現行隱私與權限政策在能力檢查之前生效。

```sh
cargo test -p veilgate-tests --test gateway_flow capability_enforcement
```

### 依量測選模與追問

`ASK_FOR_MISSING_CONTEXT=true` 會在缺少可辨識的引用時回傳澄清問題。原生串流以 `ClarificationRequired` 標記，聊天介面可保留草稿供使用者補上內容。同一批工單的重複量測用於估計延遲，`samples` 按不同工單數計算。

#### 依任務實測選模

在自訂路由 YAML 設定 `measured_auto`，填入 `min_samples`、`min_quality`、`max_first_text_p95_ms` 及 `profiles`。這項策略用主要意圖、上下文、輸入及工具需求界定可用的量測範圍。已知且獨立的單輪文字任務，以符合品質和延遲門檻的最低估算生成成本選模。有效的雲端 profile 只能指向 `defaults.cloud`。手動指定及資料政策仍優先。缺少合格實測時使用本地預設模型，記錄 `auto.evidence_default`；使用 profile 時記錄 `auto.evidence`。

建立量測紀錄時，工單報告提供 `evidence_profile_candidates`，其中 `quality` 是所有必填欄位都正確的成功生成比例。只用沒有歷史訊息、且分類也判為獨立的工單產生單輪 profile 候選。比對模型版本、樣本範圍，以及另列的失敗與拒絕紀錄，再將合格 profile 放入設定。將獨立保留的測試工單依 [工單 fixture](support_tickets.json) 格式存成另一份檔案，以 `compare.py --fixture …` 執行。報告的 `routing_quality` 以同工單同輪次至少一個強制模式答對的案例為母數，分別計 Auto 選到已知合格模型與 Auto 實際答對的次數。沒有合格候選的案例仍列入全樣本結果。

`replay_summary.py` 可加上 `--labels held-out.jsonl`，以相同案例 ID 比較兩版的主意圖 Macro-F1、意圖混淆矩陣、上下文及需求判定一致率。每列包含 `id` 與 `expected`，後者請標註 `intent`、`context`、`requirements`；可加 `slice: "zh-Hant"` 分列繁中。按完整對話分組再切分資料，將人工標註的驗收集封存。現有 8,000 筆公開回放仍是無標註的覆蓋率比較。

在 `ANALYSIS_MODE=hybrid` 下，規則無法辨識主意圖時，本地模型會讀取當前訊息和最多四則相關的文字對話補判。工具資料和系統提示不進入語意上下文。`ANALYSIS_MODE=llm` 也對規則已有結果的案例收集模型建議，兩者衝突時採用規則。API 的 `intent_source` 標明採用來源。模型補判可匹配本地 profile，雲端 profile 只接受規則辨識的意圖。只有本地的 Hybrid 路徑若無法在五秒內完成額外分析，仍可用規則結果處理原請求。

用 `classify.py --fixture benchmarks/semantic_intent_pilot.json` 在隔離 Gateway 指定本地路由，可用 `intent_comparison` 比較規則、本地模型和實際分類的 Macro-F1。這份 fixture 是事先標註的合成驗證題。缺少模型建議的案例計為 `unknown`。正式評測可用 `slice` 指定繁中或多輪等子集，並採用獨立保留的人工標註語料。

### 正式模型觀察基線

在 `b516c76` release 容器內，以隔離的 usage store 和正式部署的模型設定執行。套用的資料政策取自隔離 Gateway 的有效設定，沒有匯入帳號、對話及使用紀錄。模型為本地 `qwen4-abliterated` 與雲端 `claude-haiku-5-5`。四個合成工單，每組兩次，沒有暖機，共 24 次請求。

| 選擇方式 | 完成指定路由或 Auto 的請求 | 政策改派 | 失敗 | 共同子集欄位分數 | 首段文字 p50／p95 | 總延遲 p50／p95 |
|---|---:|---:|---:|---:|---:|---:|
| 本地 | 8／8 | 0 | 0 | 0% | 1031／2924 ms | 1480／3349 ms |
| 雲端 | 4／8 | 3 | 1 | 87.5% | 1248／2120 ms | 1401／2255 ms |
| Auto | 7／8 | 0 | 1 | 0% | 612／1165 ms | 1042／1594 ms |

這次舊版試跑以「每輪都成功」選共同工單，納入 `duplicate-charge` 與 `technical-triage`，各組分母為 4 次請求、16 個欄位。評分要求可解析的 JSON，再逐欄核對固定值。零分可能來自格式或欄位不符。Auto 完成的 7 次都由本地回答。雲端實際回答 4 次，合計 1,318 個輸入 token 與 214 個輸出 token，生成價格估算為 US$0.0002388。未輸入本地成本假設，也未取得供應商帳單。這批資料用於檢查量測流程與差異，尚不足以設定正式選模門檻。

### 分類與澄清 benchmark

在隔離的 Gateway 使用模擬上游跑合成案例。程式共用原本的驗證方式，需要時可由環境提供 `VEILGATE_BENCH_KEY`。每筆讀到 `analysis_completed` 或提前錯誤事件便停止讀取，Gateway 和上游仍可能先一步開始生成。

```sh
python3 benchmarks/classify.py --url http://127.0.0.1:7126 \
  --deployment 'Gateway 版本與模型設定' --warmup 1 --repeats 3 \
  --output /tmp/veilgate-classification.json
```

啟用 `ASK_FOR_MISSING_CONTEXT=true` 的 Gateway 要加上 `--expect-clarification`，此時缺引用的案例驗證提前回傳的 `ClarificationRequired`。其他案例逐欄比對意圖、上下文與能力。輸出包含各案例結果、各欄誤判、分類函式與客戶端等待分析的 p50／p95。提前追問列只計客戶端等待時間。存在失敗時，程式仍寫出報告並回傳非零狀態。生成品質及模型費用仍用 `compare.py` 量測。

首次驗證使用 `bbe8f7c` Gateway 和模擬上游，開啟追問，35 個案例各跑兩次，共 **70／70 通過**。其中 62 次取得分類且所有標註欄位相符，8 次收到預期追問。分類函式 p50／p95 為 0.011／0.015 ms，客戶端收到分類或追問的 p50／p95 為 5.47／13.52 ms。這組延遲適用於同機模擬環境。

### 公開真人對話回放

採用 [OpenAssistant Conversations 1](https://huggingface.co/datasets/OpenAssistant/oasst1) 公開募集的對話。在 23 種語言中取 8,000 個不同對話樹的請求，包含 6,000 筆單輪及 2,000 筆帶有對話歷史的多輪輸入。抽樣跳過標記含個資、不適合使用或刪除的訊息及其分支，依最新使用者文字去重。原始語料與抽樣文字留在工作目錄之外。

在遠端機器 checkout 本節對應版本，執行以下指令。Python 需 3.11 以上。

```sh
work_dir=$(mktemp -d)
curl -fL \
  https://huggingface.co/datasets/OpenAssistant/oasst1/resolve/37d790373da332a4c8be24bd29ec1550e7f04c3f/2023-04-12_oasst_ready.trees.jsonl.gz \
  -o "$work_dir/oasst-trees.jsonl.gz"
python3 benchmarks/prepare_oasst.py "$work_dir/oasst-trees.jsonl.gz" \
  "$work_dir/oasst-8000.jsonl" --count 8000 --seed 821

for revision in 921f4aa 14157e0; do
  git archive "$revision" > "$work_dir/$revision.tar"
  mkdir "$work_dir/$revision"
  tar -xf "$work_dir/$revision.tar" -C "$work_dir/$revision"
  (
    cd "$work_dir/$revision"
    CARGO_TARGET_DIR="$work_dir/target" cargo run --locked -q \
      -p veilgate-services --example classification_replay \
      < "$work_dir/oasst-8000.jsonl" > "$work_dir/$revision.jsonl"
  ) || exit 1
done

python3 benchmarks/replay_summary.py "$work_dir/921f4aa.jsonl" "$work_dir/14157e0.jsonl"
```

來源 SHA-256 為 `2a9a8fd343e9b28e04a895a669d3253f82d93e9c174d440199ae19d5fafbdff7`，抽樣 SHA-256 為 `932513b6e74a3b5c1b08ad06e538ea253c20d2fbac0abb8beecc771e73fb70f2`。回放逐筆呼叫 Gateway 共用的分類函式，輸出分類結果與函式時間，全程無模型請求。

| 範圍 | 樣本數 | 重寫前 `unknown` | 重寫後 `unknown` |
|---|---:|---:|---:|
| 全部 | 8,000 | 7,982 | 6,872 |
| 單輪 | 6,000 | 5,987 | 5,069 |
| 多輪 | 2,000 | 1,995 | 1,803 |
| 英文 | 2,853 | 2,836 | 2,050 |
| 西班牙文 | 2,992 | 2,992 | 2,680 |
| 中文 | 286 | 286 | 283 |

1,110 筆從 `unknown` 轉為具名意圖，其中 730 筆為解說、316 筆為創作、46 筆為比較。遠端共享主機的單次 debug 回放，分類函式延遲 p50／p95 由 0.019／0.044 ms 變為 0.032／0.076 ms。此語料沒有意圖標註，表格衡量覆蓋率。分類正確性由具標註的案例驗證，服務端延遲則由 Gateway benchmark 量測。

在同一份語料上回放加入上下文修正的 `3287b49`，具名意圖由 1,128／8,000 提升至 1,144／8,000，中文由 3／286 提升至 18／286。這次回放只跑分類函式，實證選模須另外用有品質標準和實際模型回答的工單驗證。

### 語意意圖保留集（未用於調整規則）

`semantic_intent_heldout.json` 有 102 題單一標註者撰寫的題目：繁中單輪 72、繁中多輪 12、英文 18，涵蓋 9 種意圖。題目在查看任何結果前寫定，結果出來後沒有依此調整規則或提示詞。先前 28 題的 pilot 在開發時用過，不能當驗收。

在隔離的 Gateway 使用 `ANALYSIS_MODE=llm` 與 Zed 設定中的 `qwen4-abliterated`，停用生成，並把 `RATE_LIMIT_REQUESTS` 調高。預設每分鐘 60 次的限制會讓第 61 題起回 HTTP 429，第一次執行因此只有前 60 題有效。資料集 SHA-256 為 `58e3d81f61fe5a7006d9b60ca8a47c88ecf648f9e96d6dc86828d2b328d12ac8`。

| 範圍 | 規則 Macro-F1 | 本地模型 Macro-F1 | 實際採用 Macro-F1 |
|---|---:|---:|---:|
| 全部（100 題有分類） | 0.302 | 0.918 | 0.900 |
| 繁中單輪 | 0.253 | 0.918 | 0.906 |
| 繁中多輪 | 0.111 | 0.644 | 0.644 |
| 英文 | 0.496 | 1.000 | 0.941 |

102 題中 91 題完全相符（89.2%），2 題在分析階段回傳 GatewayError，兩者都計入分母。分析延遲 p50／p95 為 466／759 ms。

錯誤集中在三處：多輪追問（本地模型 Macro-F1 0.644）、閒聊與意見題被判成解說（4 題），以及規則在模型之前就採用的錯誤結果（`zh-translate-3`、`en-retrieve-1`）。`other` 的標註有主觀成分。本結果未達整體 90% 的驗收目標，且保留集規模小、標註者只有一人，只能視為方向性證據。

### 擴大保留集與長對話

`semantic_intent_heldout_v2.json` 有 238 題，由固定種子的模板產生，題目與前一份不重複：繁中單輪 156、英文 28、繁中長對話 54（歷史 6 則與 10 則各 27 題，最後一句承接前文，前面夾雜不同任務）。資料集 SHA-256 為 `e245d4b5522365dcfbf449fa297a2f5ba8a4736ed7ef07c029478804477e45aa`。部署與參數同上一節。

| 範圍 | 完全相符 | 規則 Macro-F1 | 本地模型 Macro-F1 | 實際採用 Macro-F1 |
|---|---:|---:|---:|---:|
| 全部 | 223／238（93.7%） | 0.206 | 0.969 | 0.945 |
| 繁中單輪 | 148／156 | 0.120 | 0.967 | 0.950 |
| 英文 | 25／28 | 0.618 | 0.937 | 0.903 |
| 長對話（歷史 6 則） | 25／27 | 0.130 | 0.978 | 0.940 |
| 長對話（歷史 10 則） | 25／27 | 0.130 | 0.978 | 0.929 |

分析延遲 p50／p95 為 466／847 ms。3 題在分析階段回傳 GatewayError，計入分母。歷史超過上限 4 則後，準確度沒有下降，長對話 50／54 與整體相當。

兩份保留集都顯示，實際採用的結果低於本地模型單獨的結果。v2 有 7 題是規則先給出錯誤意圖（5 題把擷取判成摘要，2 題把比較判成解說）而覆蓋了模型。題目模板由同一人撰寫，句型變化有限，結果高估真實使用情境的表現。
