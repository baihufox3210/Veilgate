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

### DRCD 抽取式問答

`prepare_drcd.py` 讀取 [台達 DRCD](https://github.com/DRCKnowledgeTeam/DRCD)（CC BY-SA 3.0）的官方開發與測試 JSON。只取 [選定的主題](drcd_topics.json)，排除兩份來源共有的條目標題及正規化後重複的問題。採固定種子抽樣，每篇最多取 `--per-article` 題。一半使用原段落（`short`），一半加入同篇相鄰段落（`long`）。產出前檢查兩集的正規化段落交集，並在 fixture 記錄來源、抽樣參數和雜湊。資料檔保存在 repo 外。

```sh
work_dir=$(mktemp -d)
revision=b944790de5af02c5fbb7cd9cb1473d27d169eebf
for split in dev test; do
  curl -fLsS "https://raw.githubusercontent.com/DRCKnowledgeTeam/DRCD/$revision/DRCD_$split.json" \
    -o "$work_dir/DRCD_$split.json"
done
python3 benchmarks/prepare_drcd.py --dev "$work_dir/DRCD_dev.json" --test "$work_dir/DRCD_test.json" \
  --source-revision "$revision" --source-url https://github.com/DRCKnowledgeTeam/DRCD \
  --allowlist benchmarks/drcd_topics.json --output-dir "$work_dir" \
  --dev-count 60 --holdout-count 120 --per-article 4

gateway_url=http://127.0.0.1:7126
deployment='<Gateway commit、設備、模型與政策>'
build='<release SHA-256>'
run_qa() {
  python3 benchmarks/compare.py --url "$gateway_url" --fixture "$work_dir/drcd-$1.json" \
    --deployment "$deployment" --gateway-build "$build" --warmup 0 --repeats 1 \
    --output "$work_dir/drcd-$1-report.json"
}
run_qa development
python3 benchmarks/qa_routing.py freeze --fixture "$work_dir/drcd-development.json" \
  --report "$work_dir/drcd-development-report.json" --output "$work_dir/decision.json"
run_qa heldout
python3 benchmarks/qa_routing.py validate --decision "$work_dir/decision.json" \
  --fixture "$work_dir/drcd-heldout.json" --report "$work_dir/drcd-heldout-report.json" \
  --output "$work_dir/validation.json"
```

請求內容包含提示詞、段落與問題。完整相符率（EM）比對 NFKC 正規化後的詞元序列，F1 比較詞元重疊，取各參考答案中的最高值。數字內的符號保留，例如 `1.5` 和 `1/5` 各自計分。簡繁、同義詞和多餘答句可能影響 EM。報告列出全樣本與成功子集、依長短文分組的品質、政策改派、失敗、實際 provider 和延遲。請求報告只保留分數與執行資訊。

離線候選在每個開發切片有至少 25 個可配對成功輪次、指定第二模型 EM 達 80%、比本地多 10 個百分點、首段 p95 不超過 2 秒時，才將該切片分配給第二模型。保留集檢查兩條路徑是否都用到，及候選相對全本地與政策允許時使用第二模型的 EM 差。信賴區間按文章抽樣。離線比較沿用已觀測的延遲，導入前仍須以實際路由和正式供應商驗收。`compare.py` 的問答報告只記錄量測，候選設定由獨立校準步驟產生。

#### 以固定第二模型用量驗證實際分流

`grounded_qa` 是獨立的明確格式。請求須明示依內附段落回答，並分行標示「段落」與「問題」。profile 的 `min_context_chars` 和 `max_context_chars` 使用完整請求上下文長度，包含系統提示。隱私限定本地、使用者指定和有其他能力需求的請求保有優先權。

`prepare_drcd.py` 可用 `--short-evidence-chars 150 --min-long-chars 650` 產生短證據和長文兩種操作情境。短證據取包含人工參考答案的完整句子，模擬使用者已提供直接相關段落的請求；長文包含同篇其他段落。可用 `--exclude-fixture` 排除之前已評估的保留集文章與問題。開啟 `--split-shared-articles` 時，兩份來源共有的文章按種子分配到其中一側，再檢查跨集段落重複。

在開發集跑完三組後，使用 `qa_routing.py freeze --budgeted --second-generation-cost <每次第二模型生成成本>` 產生候選 `measured_auto`。先定的半量條件是 25 個共同成功輪次、第二模型 EM 至少 60% 且 F1 至少 0.75、EM 提升至少 10 個百分點、首段 p95 不超過 2 秒。兩種長度中最多選一種。設定只取已實測且辨識為 `grounded_qa` 的長度範圍，完整提示詞、模型及政策應與開發集相同。把候選設定放到隔離 Gateway，重跑未使用過的保留集，再用 `qa_routing.py validate --check-runtime` 核對實際初始路由、最終 provider、政策、品質和延遲。驗收同時比較全本地與同第二模型用量的隨機路由，並保留相對全第二模型的結果。

#### 72 題新保留集的實際 Auto

DRCD 續輪採種子 2027、兩份主題清單、每篇至多 5 題，排除先前 120 道保留題涉及的文章和問題。開發集 60 題來自 15 篇文章，新保留集 72 題來自 18 篇文章。Qwen2.5-1.5B 及 Qwen3-8B 皆為 Q4_K_M，在同一台 RTX 3070 的兩個 llama.cpp 進程執行。8B 透過測試 Gateway 的第二 provider 接入。凍結的 profile 涵蓋完整上下文 1,431–3,475 字元。

| 72 題保留集 | 完全相符 | 平均 F1 | 首段 p95 |
|---|---:|---:|---:|
| 全 1.5B | 25／72 | 0.608 | 201 ms |
| 實際 Auto | 42／72 | 0.784 | 557 ms |
| 全 8B | 51／72 | 0.867 | 813 ms |

Auto 的 72 題均識別為 `grounded_qa`，36 題由 1.5B、36 題由 8B 回答，初始路由與凍結設定完全一致。相對全 1.5B，Auto 提升 23.6 個百分點，按文章計算的 95% 區間為 +8.1 至 +39.0 個百分點。相對同額度隨機路由，點估計多 5.6 個百分點，區間為 −7.2 至 +16.7 個百分點。保留集無政策改派；另以同樣符合長度條件的合成案例，加入限定本地的合成 email 後確認只能走 1.5B。此配置在同機量測通過，外部網路延遲與供應商費用仍需依部署設定量測。

#### 擴充問答與升級實驗

沿用上述官方來源與兩份主題清單，設定種子 2028、每篇最多 10 題、短證據上限 240 字和長文下限 500 字。排除前兩輪保留集中出現的文章與問題，再以 `prepare_qa_mix.py` 為兩集各加入 30 道無答案測試和 30 道多輪更正。180 道開發題與 300 道保留題原始問題由人工撰寫。衍生案例保留原文與來源題號，無答案案例詢問原文未提及的識別碼，更正案例在來源問答前加入合成對話。依文章分群估計信賴區間。

比較三種做法。字數基線按段落長度排序。證據分流額外看問題相鄰字元在原文句子的重疊，以及最佳句與次佳句的差距。升級先看本地答案，依停止原因、是否逐字出現在原文、是否回答資料不足等訊號挑出候選。三種做法都使用開發集校準，保留集固定第二模型呼叫上限，並報告同實際呼叫量的字數與隨機基線。逐字出現在原文是可觀察的訊號，答案正確仍以人工參考答案評分。

`grounded_evidence` 為可選的 Gateway profile 條件。設定 `ambiguity_weight` 和 `min_priority` 後，Auto 在既有的意圖、字數、可用性與政策檢查內比較證據分數。Gateway 也會對附段落問答的本地答覆回傳 `grounded_answer_check`，用於觀察升級條件。基準回放把兩次請求的時間相加；`live-cascade` 另在隔離 Gateway 順序實跑，記錄實際總時間與第二端呼叫量。

```sh
python3 benchmarks/prepare_drcd.py \
  --dev "$work_dir/DRCD_dev.json" --test "$work_dir/DRCD_test.json" \
  --source-revision b944790de5af02c5fbb7cd9cb1473d27d169eebf \
  --source-url https://github.com/DRCKnowledgeTeam/DRCD \
  --allowlist benchmarks/drcd_topics.json --allowlist benchmarks/drcd_topics_extra.json \
  --output-dir "$base" --dev-count 180 --holdout-count 300 --per-article 10 \
  --short-evidence-chars 240 --min-long-chars 500 --seed 2028 --split-shared-articles \
  --exclude-fixture "$previous_v1_heldout" --exclude-fixture "$previous_v2_heldout"
python3 benchmarks/prepare_qa_mix.py "$base" "$work_dir" --extra-per-scenario 30
# 用 compare.py 各跑一次 development 和 heldout，保留兩端強制路由和 Auto。
python3 benchmarks/qa_auto_experiment.py freeze \
  --development-fixture "$work_dir/drcd-development.json" \
  --development-report "$work_dir/development-report.json" \
  --output "$work_dir/decision.json"
python3 benchmarks/qa_auto_experiment.py validate \
  --decision "$work_dir/decision.json" --heldout-fixture "$work_dir/drcd-heldout.json" \
  --heldout-report "$work_dir/heldout-report.json" --output "$work_dir/validation.json"
python3 benchmarks/qa_auto_experiment.py live-cascade --url "$gateway_url" \
  --decision "$work_dir/decision.json" --heldout-fixture "$work_dir/drcd-heldout.json" \
  --limit 48 --output "$work_dir/live-cascade.json"
```

隔離的同機 1.5B／8B 上共執行 1,800 次配對請求。360 題保留集中有 10 次指定 8B 的政策改派，仍保留在品質分母。下表的字數與升級列使用配對回放，Auto 列為上一版 Gateway 實際運行。

| 方法 | 完全相符 | 8B 呼叫額度或實際次數 | 總時間 p95 |
|---|---:|---:|---:|
| 全 1.5B | 86／360 | 0 | 323 ms |
| 現行 Auto | 139／360 | 111 | 1,038 ms |
| 字數排序 | 181／360 | 180 | 1,700 ms |
| 先本地，必要時升級 | 215／360 | 180 | 1,714 ms |

證據權重在開發集選為 0，因而等同字數排序。升級比同額度字數分流多答對 34 題，按 53 篇文章抽樣的差值 95% 區間為 +3.3 至 +16.9 個百分點。再排除曾出現在上一輪開發集的三篇文章，剩下 331 題的結果為 198／331 對 165／331，兩者皆用 166 次第二模型額度。

在 48 題串行抽測中，本地答對 14 題，升級後答對 32 題，總時間 p95 為 733 ms。24 次升級請求中，23 次由第二模型完成、1 次依政策改派本地。此輪模型在同機執行。多輪更正目前仍是弱點，現行本地僅 1／30 完全相符，事後診斷中強調本輪優先為 2／30，合併相鄰使用者輪次為 3／30。多輪仍需另行改善與驗收。

#### 舊版閱讀問答升級實驗結果

360 題保留集原生實跑，8B 與 1.5B 同機、壓測時每分鐘上限設為 1000：答對 196 題，8B 呼叫 155 次，逾時 1 次，總時間 p95 862 ms。同次請求依字數分配相同 155 次 8B 時為 167 題。升級後 8B 答對 119／154；另有 52 題觸發升級但比例額度用盡，維持本地答案。前一版只在額度足夠時才檢查本地答案，且 60 次／分鐘上限在壓測中提早耗盡，同組只答對 134 題。

比例提高到 65% 後，同組答對 236 題，8B 呼叫 198 次，無逾時，總時間 p95 725 ms。同次請求依字數分配 198 次 8B 時為 191 題。升級後 8B 答對 161／198，觸發升級但額度用盡的剩 11 題。範例設定因此採 65%。

#### 驗證 Gateway 的本地預判與升級

上一輪閱讀問答實驗的 `grounded_qa_cascade` 設定不適用於目前版本。
目前的 Auto 升級使用 `AUTO_ESCALATION_LOCAL_MODEL` 指定另一個本地模型。
以獨立資料庫、已登入帳號和 `--warmup 0` 測首次請求。記錄路由規則、模型呼叫數和端到端延遲。
對成功的 `auto.local_escalated` 回答給正評，重啟 Gateway 後用同一帳號、設定及完整訊息重送。
預期路由為 `auto.local_remembered`，而且不再呼叫預判。用不同帳號、修改上下文及負評各驗一次。
另外盲評首次與重複請求的答覆，並統計簡單題的誤升級率與難題的漏升級率。


#### 長摘錄與多輪更正

本地答案雖為原文摘錄，但超過 6 個詞元時標為 `long_verbatim`。開發集比較 6、8、10、12、16、20 的門檻後選 6；保留集 94 個原文摘錄答案中，30 個超過門檻，本地答對 8 個、8B 答對 24 個。這類升級的預期收益低於非原文答案，Gateway 只在比例額度至少還有兩個名額時才升級。回放中也排在其他升級原因之後。

多輪更正原本不適用升級。最後一則為使用者訊息、且沒有工具訊息時，多輪請求也可以升級。答案檢查仍以最後一則使用者訊息的段落為準。

| 8B 比例 | 前版升級 | 加入長摘錄與更正 | 同額度字數分流 | 更正題答對 |
|---|---:|---:|---:|---:|
| 50% | 215／180 次 | 214／180 次 | 180 | 1 → 14 |
| 65% | 239／228 次 | 254／234 次 | 210 | 1 → 14 |
| 80% | 239／228 次 | 271／285 次 | 237 | 1 → 17 |

上表為開發集凍結後的保留集回放，數值為答對題數與 8B 呼叫次數。前版在 65% 以上已無其他升級原因可用。

同機 RTX 3070 原生實跑 65%：答對 249 題（前版原生 236 題），8B 呼叫 226 次，無逾時；同次請求依字數分配相同 226 次 8B 為 204 題。更正題由 1 題提升至 17 題。單輪總時間 p95 由 739 ms 增至 1,296 ms，更正題 p95 為 2,399 ms，因多數更正需兩次長段落生成。這次 llama.cpp 為冷啟動；前一版的 8B 已跑過同組題目，提示快取幾乎全部命中。同一程序連跑兩次時，第二次答對 248 題，單輪 p95 為 1,051 ms，更正題 p95 為 2,471 ms。

#### 實際雲端驗收

在 server 執行 Gateway 與 1.5B（RX 550 Vulkan），第二模型改用 litellm 轉接的遠端 `qwen4-abliterated`，以模型設定 `reasoning: {level: off, style: reasoning_effort}` 關閉推理。設定為 65%、每分鐘 60 次、逾時 4,000 ms。360 題答對 248 題，更正題 19 題，雲端呼叫 227 次，逾時 1 次，額度與每分鐘上限都依設定運作。

| 360 題 | 本地階段 p50／p95 | 雲端階段 p50／p95 | 總時間 p95 |
|---|---:|---:|---:|
| 單輪 | 594／4,551 ms | 274／455 ms | 4,836 ms |
| 更正 | 2,665／11,549 ms | 321／2,092 ms | 12,166 ms |

雲端階段延遲低，總延遲主要來自 RX 550 上的本地模型，且測試期間同一張 GPU 還有另一個常駐 llama-server。本地優先升級需要本地端能快速處理長段落；本地硬體較慢時，長段落或多輪請求宜直接交給第二模型。

#### 5,000 題規模

在原有 600 題（開發與保留集，89 篇文章）之外，另建立 4,400 題的第四版題庫，文章與段落都不與舊版重疊。舊 600 題已用於調校，視為開發資料；第四版保留集（4,040 題）未曾用於任何調校。

| 資料 | 題數 | 組成 |
|---|---:|---|
| 舊版開發與保留集 | 600 | 真人題 480、無答案 60、更正 60 |
| 第四版開發集 | 360 | 真人題 300、無答案 30、更正 30，72 篇文章 |
| 第四版保留集 | 4,040 | 真人題 3,200、無答案 300、更正 300、LLM 難題 240，742 篇文章 |
| **合計** | **5,000** | 真人題 4,000、衍生 780、LLM 難題 240 |

真人題取自 DRCD 的 train、dev 與 test，開發集來自官方 test，保留集來自 train 與 dev 合併後的新文章，兩邊用 `--split-shared-articles` 分配共有條目。每篇最多 5 題，一半用原段落，一半加入相鄰段落。主題清單除原有兩份外，新增 [drcd_topics_v3.json](drcd_topics_v3.json)：對 train、dev、test 中尚未列入的 1,899 個條目，由 Claude Haiku 5.5 依標題與開頭片段，以相同類別篩選（地理、藝術、教育、科學、交通、文化），排除政治、軍事、宗教、犯罪暴力、情色、醫療與人物傳記，保留 1,204 個，結果需人工抽查。

`generate_hard_qa.py` 以 Claude Sonnet 5.5 針對保留集的段落，出需要綜合兩處以上資訊、比較數字或排除干擾選項的問題。答案必須逐字出現在段落、不能出現在問題中，並由 Claude Haiku 5.5 獨立作答，正規化後完全一致才收錄。報告列為 `hard_generated`，此類題目的標準答案由模型提供，應與真人題分開解讀。

```sh
python3 benchmarks/prepare_drcd.py \
  --dev "$pool/DRCD_test.json" --test "$pool/DRCD_train_dev.json" \
  --source-revision b944790de5af02c5fbb7cd9cb1473d27d169eebf \
  --source-url https://github.com/DRCKnowledgeTeam/DRCD \
  --allowlist benchmarks/drcd_topics.json --allowlist benchmarks/drcd_topics_extra.json \
  --allowlist benchmarks/drcd_topics_v3.json --output-dir "$base" \
  --dev-count 300 --holdout-count 3200 --per-article 5 \
  --short-evidence-chars 240 --min-long-chars 500 --seed 2029 --split-shared-articles \
  --exclude-fixture "$v3/drcd-development.json" --exclude-fixture "$v3/drcd-heldout.json"
python3 benchmarks/prepare_qa_mix.py "$base" "$mix" --seed 2029 \
  --extra-per-scenario 30 --heldout-extra-per-scenario 300
python3 benchmarks/generate_hard_qa.py "$mix/drcd-heldout.json" "$out/drcd-heldout.json" \
  --count 240 --key-file "$litellm_key_file"
```

`$pool/DRCD_train_dev.json` 由官方 train 與 dev 的 `data` 陣列合併而成。第一次生成 5 題的試跑中 16 個候選有 5 題通過，正式執行 432 個候選收錄 240 題。

#### 第二模型比較（5,000 題）

在第四版 4,400 題上，對 1.5B、Qwen3-8B Q4_K_M、qwen4 與 Claude Sonnet 5.5 各收集一次答案，再以離線回放套用升級規則（逐字出現在原文、資料不足、截斷、超過 6 個詞元的摘錄，以及比例額度）。8B 與 1.5B 跑在 DGX Spark（llama.cpp CUDA，4 個請求並行）；qwen4 與 Sonnet 經 litellm 呼叫。

保留集 4,040 題，95% 區間以文章為單位自助重抽樣 300 次，排序以 5 種隨機到達順序平均：

| 做法 | 完全相符 | 寬鬆相符 | Sonnet 呼叫 | Sonnet 費用 |
|---|---:|---:|---:|---:|
| 1.5B | 21.5% | 24.1% | – | – |
| qwen4 | 68.5% | 83.5% | – | – |
| Qwen3-8B | 75.0% [73.7, 76.3] | 84.2% | – | – |
| Sonnet 5.5 | 75.4% [73.9, 77.3] | 85.0% | 4,040 | $9.68 |
| 1.5B → Sonnet（80%） | 73.9% | 83.7% | 3,155 | $7.99 |
| 8B → qwen4 | 77.6% [76.0, 79.0] | 87.6% | 0 | $0 |
| 8B → Sonnet | 78.6% [77.3, 80.1] | 88.0% | 951 | $2.57 |
| 8B → qwen4 → Sonnet | **79.0%** [77.6, 80.4] | **88.6%** | 811 | $2.10 |
| 參考：任一模型答對 | 86.7% | – | – | – |

費用由回報的詞元數與每百萬詞元 $2／$10 的定價估算，不含 qwen4 與 8B。360 題開發集趨勢相同：8B 單獨 83.3%，8B → Sonnet 約 87%。

1.5B 的答案有 78% 被標為需要升級，升級策略省下的呼叫不多，而且 1.5B 答對的題目數太少，不如直接用 8B 作為第一關。8B 的答案只有 23.5% 被標為需要升級，且單輪完全相符與 Sonnet 相當，寬鬆相符只差 0.8 個百分點。分情境結果（8B → Sonnet）：原文摘錄 76.4%、無答案 100%、更正 73.7%、LLM 難題 87.5%。

延遲：8B 在 Spark 上單請求順序量測 150 題，中位數 149 ms、p95 785 ms，輸入詞元 p50 134、p95 2,355。並行 4 個請求且與其他進程共用 GPU 時的延遲高出數倍，不代表部署延遲。

限制：以上為離線回放，每次請求只量一次，並未經過 Gateway；回放的額度規則與 Gateway 不完全相同（例如沒有每分鐘上限）。Gateway 目前一次只升級一層，三層串接需要另外實作或由 litellm 備援處理。

#### 答錯原因與 80% 額度

保留集另外直接收集 1.5B、qwen4 與 Claude Haiku 5.5 的答案。Haiku 需在請求加上 `thinking: {"type": "disabled"}`，否則 160 個輸出詞元會被思考用完而回傳空白。

| 模型單獨作答 | 完全相符 | 寬鬆相符 |
|---|---:|---:|
| 1.5B | 86 | 94 |
| Claude Haiku 5.5 | 229 | 260 |
| qwen4 | 275 | 310 |

三個模型都答錯的 61 題逐題檢查後：38 題內容正確，但多了修飾詞、少了單位或附帶格式；11 題是題目或正解有問題，例如正解錯字「氣侯」、正解年份與段落不符、題目語句錯亂或有多個合理答案；只有 12 題是模型確實答錯，主要是答案在段落中卻回答「資料不足」，或需要推理與計算。Haiku 的主要問題是過度回答「資料不足」，因此第二模型維持 qwen4。

寬鬆相符（`lenient_match`）會移除 Markdown 並取第一行，答案包含正解且最多多 4 個詞元，或正解包含答案且只少 1 個詞元時算對。報告同時列出完全相符與寬鬆相符。

server 原生實跑，1.5B 加上 qwen4、80% 額度：360 題完全相符 272 題（75.6%），寬鬆相符 296 題（82.2%），第二模型呼叫 256 次，無逾時。qwen4 單獨回答所有題目為 275 題，升級策略少用約 27% 的第二模型呼叫。範例設定改採 80%。

#### 2026-12-20 隔離實跑

以 `410c1bd` release Gateway、RTX 3070 Vulkan、兩個本機 llama.cpp 進程執行 Qwen2.5-0.5B 與 1.5B Q4_K_M。Gateway 以雲端角色呼叫第二模型的 loopback 位址。兩組共 180 題、540 次請求，保留集含 33 篇文章和 114 個共同輪次。下表 EM／F1 以 120 次請求為分母，首段 p95 取共同輪次。

| 模式 | 完全相符 | 平均 F1 | 首段 p95 |
|---|---:|---:|---:|
| 指定 0.5B | 33／120 | 0.520 | 68 ms |
| 指定 1.5B | 49／120 | 0.605 | 162 ms |
| Auto | 33／120 | 0.519 | 68 ms |

指定 1.5B 有 6 次因隱私判定改派本地。開發集的 1.5B 短文和長文 EM 各為 14／30、10／30，兩組皆欠品質下限，凍結候選維持全本地。保留集的候選相對政策允許時使用 1.5B 少 13.3 個百分點，文章群組 bootstrap 95% 區間為 −23.4 至 −2.5 個百分點。Auto 的規則分類在 120 題全為 `unknown`，須另驗證明確抽取意圖的辨識，再研究是否需要分流。此輪延遲來自同機，涵蓋單輪閱讀理解；客服、正式雲端網路與費用需分開量測。

## 初賽基線

使用上述指令以 debug profile、內嵌 fixture、三輪函式量測重跑。延遲依機器和執行狀態而變。

| 測量 | 母數 | 本次結果 | 適用範圍 |
|---|---:|---:|---|
| PII 偵測 | 52 段文字，60 個標註，18 段負例 | 命中 59／60，誤報 0 | 預設 finder 依類型和值比對。上游遮罩與回覆還原另用 gateway 測試。 |
| 遮罩函式延遲 | 52 × 3 次 | p95 1640.6 µs | `redact_personal_data` 單函式。 |

函式延遲未經 gateway、vault 或 provider。姓名漏判是合成句「王小明明天要來公司面試」中的人名。

初賽上游對照使用同一則合成工單。單輪與雲端 HTTP 500 案例，最新使用者訊息中的郵件變為 `[EMAIL_1]`，本地備援沿用雲端嘗試的遮罩訊息。多輪案例的歷史聯絡郵件變為 `[EMAIL_1]`，最新使用者訊息使用 `[EMAIL_2]`。測試掃描完整模擬雲端請求並檢查兩個原始郵件值皆未出現。逐字對照取最新使用者訊息，佔位符說明與歷史訊息另外由 gateway 組裝。

### 擴充資料與模型嘗試紀錄

[30 張繁中開發工單](support_tickets_zh_hant_tuning.json)沿用原 6 張並新增 24 張。[36 張繁中保留工單](support_tickets_zh_hant_tuning_heldout.json)為全新工單，包含 26 張單輪、10 張多輪，涵蓋肯定與否定、時間、範圍、歷史修正及限定本地政策。兩份資料共用同一提示詞。舊資料集和報告保留供重跑。

開發時以 `--fixture benchmarks/support_tickets_zh_hant_tuning.json` 選模型門檻。凍結提示詞與路由設定後，再以 `--fixture benchmarks/support_tickets_zh_hant_tuning_heldout.json` 驗證。兩組各跑一輪、額外暖機為零時，分別有 90 和 108 次請求。

逐筆結果的 `gateway_analysis_ms` 來自 Gateway 分析事件。`generation_attempts` 依客戶端收到的生成、備援與結束事件記錄上游嘗試，時間包含傳輸與串流開銷。一次 Gateway 嘗試可以包含 provider 內部重試。只有已知的最終生成用量與成本估算會填入該次嘗試，故障嘗試費用未取得時保留缺值。斷路器已開啟、跳過的路由不列為生成嘗試。

**開發集實跑。** 在隔離 release Gateway 使用 `qwen4-abliterated` 與 `claude-haiku-5-5`，Hybrid 分析，合成 ID 限定本地，無重試，一輪且無額外暖機。90 次都得到可解析 JSON，指定雲端有 3 次政策改派。全樣本嚴格可用摘要為本地 14／30、指定雲端 7／30、Auto 14／30。Claude Code 將 38 筆去重的表外描述全判為等價，三組複核後皆為 30／30。27 個共同輪次的客戶端首段 p95 為本地 1.29 秒、指定雲端 3.60 秒、Auto 1.70 秒。先延續既有 Auto 設定進入保留集。

**保留集實跑。** 以 `35c6452` 加上分類第 6 版與政策理由修正的 release binary（SHA-256 `5192323b8547cb481e481402c8ee991bc706dd1c3b0e816a2bef8c99226e3d0b`），沿用開發集凍結的 Auto 設定，上游逾時 35 秒、無重試，36 張工單三組各一輪，共 108 次。指定雲端有 2 次政策改派本地。指定雲端與 Auto 各有 1 次在生成開始前收到 `GatewayError`，留在全樣本分母，無法歸因給生成模型，因此不計入 profile 品質。直接比較保留 32 個共同輪次。

| 模式 | JSON 可解析 | 全樣本嚴格 → 複核可用摘要 | 32 個共同輪次嚴格 → 複核 | 共同輪次首段 p50／p95 | 共同輪次總延遲 p50／p95 |
|---|---:|---:|---:|---:|---:|
| 本地 | 36／36 | 1／36 → 31／36 | 0／32 → 27／32 | 0.71／1.21 s | 0.99／1.52 s |
| 指定雲端 | 35／36 | 1／36 → 33／36 | 0／32 → 30／32 | 2.66／4.07 s | 2.89／4.15 s |
| Auto | 35／36 | 1／36 → 31／36 | 0／32 → 28／32 | 0.81／1.96 s | 1.08／2.22 s |

Auto 的 35 次回答全由本地完成。其餘三欄在每組成功回答中皆全對，失分集中在 `issue`。開發集整理的同義詞表在全新工單上幾乎沒有命中，嚴格分數只能檢查格式與固定欄位，問題欄需依賴盲評。Claude Code 盲評 79 個去重候選，71 個等價、5 個不確定、3 個不同。3 個不同包含 2 個沿用多輪對話中已被更正的初判、1 個因果錯置；不確定多為描述過泛、缺少核心條件。

共同輪次複核後，兩端皆可用 26、僅本地 1、僅雲端 4、皆不可用 1。指定雲端多交付 3 個可用摘要，首段 p95 為本地的 3.4 倍。多輪更正是雲端主要的優勢來源，但單一保留集與單一模型評審不足以為多輪意圖新增雲端門檻，因此維持現行 Auto。指定雲端 33 次實際生成估算為 US$0.0053026，本地成本未提供。保留集依設計只輸出 `evidence_profile_measurements`，不輸出 routing 候選。

保留集 SHA-256 為 `e0c329527da2e9e612793fc75a019da0095f3d62be5d5be3c049932727fcd8ff`。

### 問題描述盲評

使用合成工單的 run 可加 `--issue-review-output packet.json`。嚴格報告仍按照原同義詞表評分；附包只收集表外的非空 `issue` 字串、原工單對話及問題參考答案，省略 provider、模式、重跑順序和其餘答案欄位。同工單相同的表外摘要只需審一次。

```sh
python3 benchmarks/compare.py \
  --fixture benchmarks/support_tickets_zh_hant_review_validation.json \
  --deployment '填入發行版本、模型及政策設定' --warmup 0 --repeats 1 \
  --output strict.json --issue-review-output packet.json
python3 benchmarks/review_issues.py \
  --report strict.json --packet packet.json --output verdicts.json
# 填 reviewer，並為每個候選項填 verdict 與簡短理由。
python3 benchmarks/review_issues.py \
  --report strict.json --packet packet.json --verdicts verdicts.json --output reviewed.json
```

等價 (`equivalent`) 要保留最後確認的核心問題、受影響對象及肯定或否定。可接受同義轉述及有根據的補充。問題、對象、時序、因果或重要事實有變標為 `different`；語意過泛或無法確定標為 `uncertain`。每個候選項都須有判定與理由。複核只影響另外輸出的問題欄和可用摘要，其他欄位與嚴格格式要求繼續適用。

使用 [18 個預先標註的校準案例](issue_review_calibration_zh_hant.json)可先檢查評審對同義轉述、錯誤和無法確認這三類的判斷。每類 6 筆。

```sh
python3 benchmarks/review_issues.py \
  --calibration benchmarks/issue_review_calibration_zh_hant.json \
  --packet calibration-packet.json --output calibration-verdicts.json
# 只提供 calibration-packet.json 給評審，再回填判定。
python3 benchmarks/review_issues.py \
  --calibration benchmarks/issue_review_calibration_zh_hant.json \
  --packet calibration-packet.json --verdicts calibration-verdicts.json \
  --output calibration-score.json
```

此次 Claude Code 的單模型盲評接受 6／6 個等價案例，錯誤與不確定案例合計誤接受 0／12。校準集規模小，另需人工複核。

以 [12 張新驗證工單](support_tickets_zh_hant_review_validation.json) 跑三組各一輪，共 36 次。全部可解析，指定雲端有 1 次依政策改派本地，直接比較保留 11 個配對。Claude Code 使用 Opus 5.5 做一次模型身分盲評，19 筆去重候選中有 18 筆等價、1 筆不確定。

| 模式 | 全樣本嚴格可用摘要 | 全樣本語意複核後 | 11 個共同輪次嚴格 → 複核 |
|---|---:|---:|---:|
| 本地 | 4／12 | 12／12 | 4／11 → 11／11 |
| 指定雲端 | 2／12 | 11／12 | 2／11 → 11／11 |
| Auto | 4／12 | 12／12 | 4／11 → 11／11 |

這次全部候選由單一模型複核，實跑樣本也沒有評為 `different` 的候選。結果用來估計表外同義詞造成的差異，尚不足以校準不同模型的選模門檻。保留 24 張工單的原始評分。驗證工單 SHA-256 為 `0f1eef117ee1f02d228e77a22405dbd0043d84916ed39f2662ad7b3041bd00b0`。

## 請求分類與候選檢查

`cargo test -p veilgate-tests --test gateway_flow shadow_classification` 會從同一份 [分類案例](request_classification.json) 驗證原生聊天、原生串流和 OpenAI 相容入口。分類包含主意圖、是否需要對話上下文、輸入與工具需求、處理狀態和字數。引用索引從零開始，只計使用者與助手訊息。未知意圖保留為 `unknown`。這版使用明確指令開頭和可辨識的引用線索，分類結果用於比較。

分類第 6 版會辨識「根據完整對話」等整段對話指令。如果請求帶有先前的非信任對話，將標示依賴歷史；對話全部貼在單輪訊息時，仍可直接處理。以繁中開發、保留與盲評驗證集的 42 張工單離線重播，12 張多輪從 `standalone` 改為 `prior_conversation`，30 張單輪維持原分類。這項重播只量規則輸出。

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

在自訂路由 YAML 設定 `measured_auto`，填入 `min_samples`、`min_quality`、`max_first_text_p95_ms` 及 `profiles`。這項策略用主要意圖、上下文、輸入及工具需求界定可用的量測範圍。已知且獨立的單輪文字任務，以符合品質和延遲門檻的最低估算生成成本選模。每個 profile 可以指向 `providers` 裡的任何一個聊天模型，本地或雲端皆可。手動指定及資料政策仍優先。Auto 受限於 `privacy.never_cloud` 時保留政策理由，並可在符合條件的本地模型中選擇。其餘請求缺少合格實測時記錄 `auto.evidence_default`，使用 profile 時記錄 `auto.evidence`。

加上 `learn: true` 時，Gateway 會從使用紀錄量測每個模型在每種任務的表現，`profiles` 可省略。按讚與倒讚各計 1 個樣本，要求重新回答或因長度上限中斷的回答計 0.5 個負面樣本（請求自訂 `max_tokens` 時不計），在介面中保留未評的回答計 0.25 個正面樣本，30 天後權重減半。達到 `min_samples` 後以紀錄取代手寫 profile。自己的評價全數計入，其他每個人最多計 `min_samples` 的一半，因此單獨一人無法改變別人的選模。達標模型先比品質，相差 0.1 以內再比成本和首段延遲。本地模型未達標時依序試下一個模型，都未達標才輪到雲端，並受資料政策限制。規則與本地模型辨識的意圖都可匹配雲端。備援也依紀錄排序，未達標的排在最後。採用時記錄 `auto.learned`。

確定留在本地且沒有工具的請求在 `ANALYSIS_MODE=hybrid` 下只做規則檢查，其餘請求在送出前仍做完整隱私分析。

建立量測紀錄時，`evidence_profile_measurements` 分開列出可歸因的單輪嘗試、完成、生成失敗、可用摘要及成本與首段延遲覆蓋數。`quality` 以可用摘要除以可歸因的嘗試數，已開始生成但失敗的請求留在分母。政策拒絕、改派及生成前未能歸因的失敗留在營運統計。首段延遲只用可觀測樣本，成本或延遲覆蓋不齊全時不匯出 routing 候選。僅開發集輸出 `evidence_profile_candidates`，且只涵蓋沒有歷史訊息、分類為獨立的工單。報告的 `routing_quality` 以同工單同輪次至少一個強制模式答對的案例為母數，分別計 Auto 選到已知合格模型與 Auto 實際答對的次數。沒有合格候選的案例仍列入全樣本結果。

`replay_summary.py` 可加上 `--labels held-out.jsonl`，以相同案例 ID 比較兩版的主意圖 Macro-F1、意圖混淆矩陣、上下文及需求判定一致率。每列包含 `id` 與 `expected`，後者請標註 `intent`、`context`、`requirements`；可加 `slice: "zh-Hant"` 分列繁中。按完整對話分組再切分資料，將人工標註的驗收集封存。現有 8,000 筆公開回放仍是無標註的覆蓋率比較。

在 `ANALYSIS_MODE=hybrid` 下，規則無法辨識主意圖時，本地模型會讀取當前訊息和最多四則相關的文字對話補判。工具資料和系統提示不進入語意上下文。`ANALYSIS_MODE=llm` 也對規則已有結果的案例收集模型建議，兩者衝突時採用規則。API 的 `intent_source` 標明採用來源。模型補判可匹配本地 profile，未啟用 `learn` 時，雲端 profile 只接受規則辨識的意圖。只有本地的 Hybrid 路徑若無法在五秒內完成額外分析，仍可用規則結果處理原請求。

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

### 驗證 Gateway 的本地預判與升級

上一輪閱讀問答實驗的 `grounded_qa_cascade` 設定不適用於目前版本。
目前的 Auto 升級使用 `AUTO_ESCALATION_LOCAL_MODEL` 指定另一個本地模型。
以獨立資料庫、已登入帳號和 `--warmup 0` 測首次請求。記錄路由規則、模型呼叫數和端到端延遲。
對成功的 `auto.local_escalated` 回答給正評，重啟 Gateway 後用同一帳號、設定及完整訊息重送。
預期路由為 `auto.local_remembered`，而且不再呼叫預判。用不同帳號、修改上下文及負評各驗一次。
另外盲評首次與重複請求的答覆，並統計簡單題的誤升級率與難題的漏升級率。

### 繁中客服工單的發布驗收

先在隔離 Gateway 完成路由及隱私回歸，再以真實模型跑客服驗收。固定程式版本、模型、路由政策與品質門檻後，封存至少 120 張未用於調校、彼此獨立的合成繁中工單。依同一事件或完整對話分組，避免同源工單跨開發與驗收集。現有小型 fixture 可用於試跑。

```sh
python3 benchmarks/compare.py --fixture /private/heldout.json \
  --deployment "<commit、硬體、模型及路由政策>" --warmup 0 --repeats 1 \
  --output /private/tickets.json --critical-review-output /private/critical-review.json
python3 benchmarks/ticket_release_gate.py --fixture /private/heldout.json \
  --report /private/tickets.json --evidence /private/evidence.json
```

以每張工單第一輪的 Auto、Cloud 配對作主要統計，所有重跑另外列出。失敗和拒絕留在品質分母。預設需 120 張工單、Auto 可用率至少 80%，以及 Auto 減 Cloud 的單側 95% 保守下界至少 −10 個百分點。指定 Cloud 的第一輪請求至少 95% 須由雲端完成（可用 `--min-cloud-completion` 事前設定）。若有成功回答由其他 provider 生成，基準也會標記未通過。配合報告的實際 provider 分布確認 Auto 是否真的選過不同模型。若事前納入等義摘要盲評，使用既有 `compare.py --issue-review-output` 與 `review_issues.py` 流程，在驗收指令一併傳入 `--review-packet` 和 `--review-verdicts`。

`evidence.json` 以 `report_sha256` 綁定原始 `tickets.json` 檔案的 SHA-256。驗收輸出也會列出該值。證據包含：

- 將 `critical-review.json` 交給評審，原始 `tickets.json` 保存在驗收端。評審依事前定義的分類、判準與必要的隱私紀錄，將每筆回答的 `critical_findings` 從 `null` 改為重大錯誤類型清單，無錯誤填空陣列。重大錯誤可包含個資外洩及捏造金額。將審完的 `items` 填入 `evidence.json` 的 `safety.items`，以 `safety.review_reference` 記錄審核紀錄位置。驗收程式以隨機 ID 對回路由。
- `cost.basis` 說明帳單、量測資料或情境假設的來源，`cost.monthly_tickets` 為情境月量。`cost.cloud` 和 `cost.auto` 各填 `cloud_generation_usd_per_ticket`、`cloud_analysis_usd_per_ticket`、`local_energy_usd_per_ticket`、`idle_energy_usd_per_month`、`hardware_usd_per_month`。按實際嘗試數納入失敗、重試與備援成本。分析和生成的本地增量電費都放在 `local_energy_usd_per_ticket`。用量若來自假設，驗收只支援該假設下的成本推估。

缺少安全審查或成本證據時，程式仍會列出品質結果，完整驗收的結束碼為 1。盲評包含完整工單與模型輸出，請使用合成資料。盲評包、量測資料和其他原始輸出保存在隔離環境。

### 繁體中文問答：新版分流規則成本

在以 DRCD 為基礎的問答資料中，本地使用 Gemma 4 E4B 與 Qwen3-8B 的設定各以 6 種順序回放，每種順序 500 題。新版經真實閘道處理，共 6,000 次請求，均正常完成。上游使用預先取得的答案，依標準答案逐題提供評價。舊規則在相同題目及順序下以離線程式重播，候選模型包含 Opus 5.5。

| 設定 | 完全相符率 | 每千題雲端費用估算 |
|---|---:|---:|
| Gemma，舊規則 | 75.47% | US$3.1881 |
| Gemma，新規則 | 74.30% | US$0.8560 |
| Qwen3-8B，舊規則 | 79.10% | US$2.8414 |
| Qwen3-8B，新規則 | 76.37% | US$0.0398 |
| 全用 Haiku 5.5 | 75.37% | US$0.1988 |
| 全用 Sonnet 5.5 | 79.57% | US$2.8442 |

Gemma 新規則較舊規則省 73.1%，較全用 Sonnet 省 69.9%，費用仍高於全用 Haiku。Qwen3-8B 新規則較全用 Haiku 省約 80%。費用依採用的雲端答案詞元估算，不計本地推論與硬體；這是固定問答資料與回饋方式下的估算。

### Single question and total API cost

With Veilgate running and usage tracking enabled, ask one question using Auto routing:

```sh
python3 benchmarks/single_question.py --question '一個產品原價 240 元，打八折後再加 5% 稅，最後要付多少？'
```

Set `VEILGATE_BENCH_KEY` if the gateway requires a key. Use `--question-file`
for a longer prompt, `--mode local` for a local-only run, or repeat
`--model MODEL_ID` to send the same question once to each named model through the
gateway. The output includes the answers, actual routes, token usage, and costs
in USD. `--rate` lets you score each answer interactively. A partially correct
answer is recorded in the report without sending negative feedback.

The total covers API charges only. Local generation is counted as zero API
cost. A missing price, usage record, or unaccounted cloud attempt leaves the total
at `null`; the report still shows the available subtotal. A stored cloud budget
reservation is shown as an estimate if the provider did not report actual usage.

### Multi-turn website benchmark

Quiet Shelf is one offline reading-list page revised across three user turns:
create it, adapt the grid for narrower screens, then add keyboard-operable
reading notes. Each turn uses the same Veilgate Auto endpoint and carries
forward the last accepted HTML. Chromium checks the earlier requirements as
well as the changes requested for that turn.

```sh
python -m pip install playwright
python -m playwright install chromium
python benchmarks/reading_list_multiturn.py --output ./quiet-shelf-run
```

Use `VEILGATE_BENCH_KEY` if the gateway requires a key. The output directory must
be new. To use an existing Chromium binary, pass `--chromium PATH`.

Each attempt is recorded in `scores.json` with the model, the per-check results,
the percentage passed, and Veilgate's API cost estimate. A stage advances only
after all its checks pass. A retry uses the previous request ID so Auto can
choose another model, and successful checks are preserved across revisions.
Partial results remain in the report without submitting negative feedback.
The output includes each HTML attempt, screenshots of accepted versions, and
`index.html` for the latest accepted version. Scores measure the functional
rubric, with screenshots available for a separate visual review.

To continue after an accepted round, pass `--resume` with the existing
`--output` directory. The saved scores and cost subtotal are carried forward.

To compare a single configured cloud model without storing the page or scores,
add `--model MODEL_ID --cost-only`. All accepted revisions and retries still
run through the same browser rubric. Only the cumulative gateway cost estimate
is written to `cost.json`.

Add `--interactive` to extend the same website to five turns. The extra turns
implement a status filter and favorites that survive a reload. Interactive
checks run in fresh browser contexts with an offline content security policy.
Use `--cost-only` to run the checks without saving page versions or scores.
