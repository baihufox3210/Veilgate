//! Read-only request classification. These observations do not authorize egress.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use veilgate_config::routing::{ModelCapability, ModelConfig};
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_routing::{RuleEngine, Selection};

use super::ChatRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Summarize,
    Translate,
    Rewrite,
    Extract,
    Retrieve,
    Explain,
    Create,
    Compare,
    GroundedQa,
    Other,
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentSource {
    #[default]
    Rules,
    LocalModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    Standalone,
    PriorConversation,
    PreviousAnswer,
    MissingReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    Image,
    Audio,
    File,
    OtherInput,
    ExternalLookup,
    ToolExecution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Ready,
    NeedsClarification,
    NeedsCapabilityCheck,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentReference {
    Attached,
    Inline,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    ReadOnly,
    Mutation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestClassification {
    pub version: u8,
    pub intent: Intent,
    #[serde(default)]
    pub intent_source: IntentSource,
    pub context: Context,
    pub reference_turn_index: Option<usize>,
    pub requirements: Vec<Requirement>,
    pub disposition: Disposition,
    pub current_user_chars: usize,
    pub context_chars: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grounded_evidence: Option<GroundedEvidence>,
    #[serde(default)]
    pub secondary_intents: Vec<Intent>,
    #[serde(default)]
    pub attachment_reference: Option<AttachmentReference>,
    #[serde(default)]
    pub operation: Option<Operation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_intent: Option<Intent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundedEvidence {
    pub passage_chars: usize,
    pub best_overlap: usize,
    pub second_overlap: usize,
    pub question_pairs: usize,
}

impl GroundedEvidence {
    pub(super) fn priority(self, ambiguity_weight: f64) -> f64 {
        let length = (self.passage_chars as f64 / 1500.0).min(1.0);
        let margin =
            (self.best_overlap - self.second_overlap) as f64 / self.question_pairs.max(1) as f64;
        (1.0 - ambiguity_weight) * length + ambiguity_weight * (1.0 - margin)
    }
}

impl RequestClassification {
    pub(super) fn apply_model_intent(&mut self, label: Option<&str>) {
        self.model_intent =
            label.and_then(|label| serde_json::from_value(Value::String(label.to_owned())).ok());
        let Some(intent) = self
            .model_intent
            .filter(|intent| !matches!(intent, Intent::Unknown | Intent::GroundedQa))
        else {
            return;
        };
        if self.intent != Intent::Unknown || self.context == Context::MissingReference {
            return;
        }
        self.intent = intent;
        self.intent_source = IntentSource::LocalModel;
        if intent == Intent::Retrieve && !self.requirements.contains(&Requirement::ExternalLookup) {
            self.requirements.push(Requirement::ExternalLookup);
            self.disposition = Disposition::NeedsCapabilityCheck;
        } else if self.disposition == Disposition::Unknown {
            self.disposition = Disposition::Ready;
        }
    }
}

const CONNECTORS: &[&str] = &[
    "並且",
    "並",
    "然後",
    "接著",
    "再",
    "後",
    "，",
    "、",
    "；",
    " and then ",
    " then ",
    " and ",
    ", ",
    "; ",
];
const EXPLICIT_CONNECTORS: &[&str] = &["；", "; "];

const ANSWER_REFERENCES: &[&str] = &[
    "上一則回答",
    "上一個回答",
    "剛才的回答",
    "剛才第二段",
    "上個回答",
    "上一個答案",
    "剛才的答案",
    "剛剛的回答",
    "剛剛的答案",
    "前一個回答",
    "你剛才說的",
    "你剛剛說的",
    "your previous answer",
    "your last answer",
    "your previous response",
    "your last response",
    "your previous reply",
    "your last reply",
    "your answer above",
    "what you just said",
];

const USER_REFERENCES: &[&str] = &[
    "我上一則訊息",
    "我上一個訊息",
    "我剛才說的",
    "我剛剛說的",
    "我前面說的",
    "我剛才貼的",
    "我剛剛貼的",
    "我前面貼的",
    "my previous message",
    "my last message",
    "my earlier message",
    "what i said earlier",
    "what i just said",
];

const CONVERSATION_SOURCES_CHINESE: &[&str] = &[
    "根據完整對話",
    "根據整段對話",
    "依照完整對話",
    "依照整段對話",
    "參考整段對話",
    "摘要完整對話",
    "摘要整段對話",
    "總結整段對話",
    "整理整段對話",
    "根据完整对话",
    "根据整段对话",
    "依照完整对话",
    "依照整段对话",
    "参考整段对话",
    "摘要完整对话",
    "摘要整段对话",
    "总结整段对话",
    "整理整段对话",
];

const CONVERSATION_SOURCES_ENGLISH: &[&str] = &[
    "based on the entire conversation",
    "based on the full conversation",
    "summarize the entire conversation",
    "summarize the full conversation",
    "extract from the full conversation",
];

const ATTACHMENT_REFERENCES: &[&str] = &[
    "附件內容",
    "這個附件",
    "這份附件",
    "附件中的",
    "附件裡的",
    "附檔",
    "我上傳的",
    "上傳的檔案",
    "上傳的文件",
    "上傳的圖片",
    "附上的",
    "這張截圖",
    "the attached",
    "attached file",
    "attached document",
    "attached image",
    "attached pdf",
    "this attachment",
    "my attachment",
    "uploaded file",
    "file i uploaded",
    "file i attached",
    "image i uploaded",
    "this screenshot",
];

const READ_ONLY_ENGLISH: &[&str] = &[
    "look up",
    "check",
    "show",
    "list",
    "find",
    "search for",
    "search",
    "view",
    "query",
];

const READ_ONLY_CHINESE: &[&str] = &[
    "查詢",
    "查看",
    "查一下",
    "上網查",
    "搜尋",
    "列出",
    "顯示",
    "找出",
    "檢查",
];

const MUTATION_ENGLISH: &[&str] = &[
    "update", "delete", "cancel", "submit", "approve", "reset", "refund", "deploy", "revoke",
];

const MUTATION_CHINESE: &[&str] = &[
    "更新", "刪除", "取消", "寄出", "發送", "送出", "提交", "核准", "重設", "退款", "部署", "撤銷",
];

const PASSAGE_LABELS: &[&str] = &[
    "段落",
    "文章",
    "短文",
    "上下文",
    "passage",
    "context",
    "article",
];
const QUESTION_LABELS: &[&str] = &["問題", "问题", "question"];
const ANSWER_VERBS: &[&str] = &["回答", "作答", "answer"];
fn label_body<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    let line = line.trim();
    labels.iter().find_map(|label| {
        line.get(..label.len())
            .filter(|head| head.eq_ignore_ascii_case(label))
            .and_then(|_| line[label.len()..].trim_start().strip_prefix([':', '：']))
    })
}

fn grounded_sections(text: &str) -> Option<(String, String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let passage = lines
        .iter()
        .position(|line| label_body(line, PASSAGE_LABELS).is_some())?;
    let question = lines
        .iter()
        .rposition(|line| label_body(line, QUESTION_LABELS).is_some())
        .filter(|question| *question > passage)?;
    let instruction = lines[..passage].join("\n");
    let article = std::iter::once(label_body(lines[passage], PASSAGE_LABELS)?)
        .chain(lines[passage + 1..question].iter().copied())
        .collect::<Vec<_>>()
        .join("\n");
    let asked = std::iter::once(label_body(lines[question], QUESTION_LABELS)?)
        .chain(lines[question + 1..].iter().copied())
        .collect::<Vec<_>>()
        .join("\n");
    Some((instruction, article, asked))
}

fn grounded_qa(text: &str) -> Option<(String, String, GroundedEvidence)> {
    let (instruction, article, asked) = grounded_sections(text)?;
    let instruction = unquoted_instruction(&instruction.trim().to_lowercase());
    let asked = asked.trim().to_lowercase();
    let directive = strip_polite(&instruction);
    (!article.trim().is_empty()
        && !asked.is_empty()
        && contains_any(&instruction, ANSWER_VERBS)
        && contains_any(&instruction, PASSAGE_LABELS)
        && starts_with_action(
            directive,
            &["answer", "using", "based on", "from", "use"],
            &[
                "回答",
                "根據",
                "根据",
                "依據",
                "依据",
                "依照",
                "按照",
                "只根據",
                "只根据",
                "僅根據",
                "仅根据",
                "只使用",
                "僅使用",
                "仅使用",
                "使用",
            ],
        )
        && intent(&instruction) == Intent::Unknown)
        .then(|| {
            let question = unquoted_instruction(&asked);
            let evidence = grounded_evidence(article.trim(), &question);
            (instruction.trim().to_owned(), question, evidence)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundedAnswerCheck {
    Verbatim,
    LongVerbatim,
    Empty,
    Truncated,
    Abstained,
    NotVerbatim,
}

pub(super) fn grounded_answer_check(
    request: &ChatRequest,
    answer: &str,
    finish_reason: Option<&str>,
) -> Option<GroundedAnswerCheck> {
    let message = request
        .messages
        .iter()
        .rfind(|message| message.role == "user")?;
    let text = super::helpers::message_texts(std::slice::from_ref(message)).join("\n");
    let (_, passage, _) = grounded_sections(&text)?;
    let answer = answer.trim();
    let abstention = answer.trim_end_matches(['。', '.', '！', '!']);
    Some(if finish_reason == Some("length") {
        GroundedAnswerCheck::Truncated
    } else if answer.is_empty() {
        GroundedAnswerCheck::Empty
    } else if ["資料不足", "资料不足", "insufficient information"]
        .iter()
        .any(|phrase| abstention.eq_ignore_ascii_case(phrase))
    {
        GroundedAnswerCheck::Abstained
    } else if passage.contains(answer) && answer_tokens(answer) > MAX_SHORT_ANSWER_TOKENS {
        GroundedAnswerCheck::LongVerbatim
    } else if passage.contains(answer) {
        GroundedAnswerCheck::Verbatim
    } else {
        GroundedAnswerCheck::NotVerbatim
    })
}

const MAX_SHORT_ANSWER_TOKENS: usize = 6;

fn answer_tokens(text: &str) -> usize {
    let mut count = 0;
    let mut in_word = false;
    for ch in text.chars() {
        let cjk = matches!(ch, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}');
        if cjk || (ch.is_alphanumeric() && !in_word) {
            count += 1;
        }
        in_word = ch.is_alphanumeric() && !cjk;
    }
    count
}

fn grounded_evidence(passage: &str, question: &str) -> GroundedEvidence {
    use std::collections::HashSet;

    fn pairs(text: &str) -> impl Iterator<Item = (char, char)> + '_ {
        let letters = text.chars().flat_map(char::to_lowercase);
        letters
            .clone()
            .zip(letters.skip(1))
            .filter(|(left, right)| left.is_alphanumeric() && right.is_alphanumeric())
    }

    let question: HashSet<_> = pairs(question).collect();
    let mut best = 0;
    let mut second = 0;
    for sentence in passage.split(['。', '！', '？', '；', '\n', '.', '!', '?', ';']) {
        let matching: HashSet<_> = pairs(sentence)
            .filter(|pair| question.contains(pair))
            .collect();
        let count = matching.len();
        if count > best {
            second = best;
            best = count;
        } else if count > second {
            second = count;
        }
    }
    GroundedEvidence {
        passage_chars: passage.chars().count(),
        best_overlap: best,
        second_overlap: second,
        question_pairs: question.len(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Continuation,
    Answer,
    UserMessage,
    WholeConversation,
}

fn contains_any(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| text.contains(phrase))
}

fn strip_polite(mut text: &str) -> &str {
    loop {
        text = text
            .trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, '¿' | ',' | '，'));
        let remainder = [
            "please",
            "could you",
            "can you",
            "would you",
            "por favor",
            "puedes",
        ]
        .iter()
        .find_map(|prefix| {
            text.strip_prefix(prefix).filter(|rest| {
                rest.starts_with(|ch: char| ch.is_whitespace() || matches!(ch, ',' | '，'))
            })
        })
        .or_else(|| {
            [
                "你可以幫我",
                "能不能幫我",
                "可以幫我",
                "請幫我",
                "你可以",
                "能不能",
                "幫我",
                "請問",
                "请帮我",
                "请问",
                "請",
                "请",
            ]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))
        });
        match remainder {
            Some(rest) => text = rest,
            None => return text,
        }
    }
}

fn clauses(text: &str, primary: Intent) -> Vec<&str> {
    let connectors = if matches!(primary, Intent::Explain | Intent::Compare) {
        EXPLICIT_CONNECTORS
    } else {
        CONNECTORS
    };
    let mut starts: Vec<usize> = connectors
        .iter()
        .flat_map(|connector| {
            text.match_indices(*connector)
                .map(|(index, matched)| index + matched.len())
        })
        .collect();
    starts.push(0);
    starts.sort_unstable();
    starts.dedup();
    starts.into_iter().map(|start| &text[start..]).collect()
}

fn starts_with_action(text: &str, english: &[&str], chinese: &[&str]) -> bool {
    chinese.iter().any(|word| text.starts_with(word))
        || english.iter().any(|word| {
            text.strip_prefix(word).is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|ch| !ch.is_alphanumeric() && ch != '_')
            })
        })
}

fn intent(text: &str) -> Intent {
    if numbered_answer_revision(text) {
        return Intent::Explain;
    }
    let text = strip_polite(text);
    if text.starts_with(['把', '將', '将']) && contains_any(text, &["整理成", "整理為", "整理为"])
    {
        return Intent::Summarize;
    }
    for (kind, english, chinese) in [
        (
            Intent::Summarize,
            &[
                "summarize",
                "summarise",
                "write a summary",
                "haz un resumen",
            ][..],
            &["摘要", "總結", "总结", "整理重點", "整理重点", "整理成"][..],
        ),
        (
            Intent::Translate,
            &["translate", "traduce", "traducir"][..],
            &["翻譯", "翻译", "譯成", "翻成"][..],
        ),
        (
            Intent::Rewrite,
            &["rewrite", "rephrase", "proofread"][..],
            &["改寫", "潤飾", "校對"][..],
        ),
        (
            Intent::Extract,
            &["extract"][..],
            &["擷取", "抽取", "提取"][..],
        ),
        (
            Intent::Retrieve,
            &["look up", "search for", "find the latest"][..],
            &["查詢", "上網查", "搜尋"][..],
        ),
        (
            Intent::Compare,
            &[
                "compare",
                "what is the difference between",
                "compara",
                "cuál es la diferencia",
            ][..],
            &["比較", "比较", "對比", "对比"][..],
        ),
        (
            Intent::Explain,
            &[
                "explain",
                "what is",
                "what are",
                "why",
                "how does",
                "how do",
                "explica",
                "explícame",
                "qué es",
                "qué son",
                "por qué",
                "cómo funciona",
            ][..],
            &[
                "解釋",
                "解释",
                "說明",
                "说明",
                "什麼是",
                "什么是",
                "甚麼是",
                "何謂",
                "為什麼",
                "为什么",
                "為何",
            ][..],
        ),
        (
            Intent::Create,
            &[
                "write", "draft", "design", "compose", "generate", "escribe", "redacta", "diseña",
                "genera",
            ][..],
            &["撰寫", "草擬", "設計", "生成", "寫一"][..],
        ),
    ] {
        if starts_with_action(text, english, chinese) {
            return kind;
        }
    }
    Intent::Unknown
}

fn secondary_intents(instruction: &str, primary: Intent) -> Vec<Intent> {
    let mut found = Vec::new();
    for kind in clauses(instruction, primary).into_iter().map(intent) {
        if kind != Intent::Unknown && kind != primary && !found.contains(&kind) {
            found.push(kind);
        }
    }
    found
}

fn operation(instruction: &str, intent: Intent, anchor: Option<Anchor>) -> Option<Operation> {
    if anchor == Some(Anchor::Answer) {
        return None;
    }
    let clauses = clauses(instruction, intent);
    let any = |english: &[&str], chinese: &[&str]| {
        clauses
            .iter()
            .any(|clause| starts_with_action(strip_polite(clause), english, chinese))
    };
    if any(MUTATION_ENGLISH, MUTATION_CHINESE) {
        Some(Operation::Mutation)
    } else if intent == Intent::Retrieve || any(READ_ONLY_ENGLISH, READ_ONLY_CHINESE) {
        Some(Operation::ReadOnly)
    } else {
        None
    }
}

// Quoted material is content. Mask these characters before matching references
// or clause connectors so a quote cannot become a reason to interrupt a request.
fn unquoted_instruction(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, open)) = rest
        .char_indices()
        .find(|(_, ch)| matches!(ch, '"' | '`' | '「' | '『' | '“'))
    {
        let close = match open {
            '「' => '」',
            '『' => '』',
            '“' => '”',
            _ => open,
        };
        let after = &rest[start + open.len_utf8()..];
        let Some(end) = after.find(close) else {
            break;
        };
        result.push_str(&rest[..start]);
        result.push(' ');
        rest = &after[end + close.len_utf8()..];
    }
    result.push_str(rest);
    result
}

fn attachment_reference(
    instruction: &str,
    text: &str,
    attached: bool,
) -> Option<AttachmentReference> {
    if !contains_any(instruction, ATTACHMENT_REFERENCES) {
        return None;
    }
    let inline = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .nth(1)
        .is_some()
        || instruction
            .match_indices([':', '：'])
            .any(|(index, separator)| {
                let before = &instruction[..index];
                let after = &instruction[index + separator.len()..];
                let numeric = separator == ":"
                    && before.as_bytes().last().is_some_and(u8::is_ascii_digit)
                    && after.as_bytes().first().is_some_and(u8::is_ascii_digit);
                !numeric && !after.trim().is_empty()
            });
    Some(if attached {
        AttachmentReference::Attached
    } else if inline {
        AttachmentReference::Inline
    } else {
        AttachmentReference::Missing
    })
}

fn is_continuation(text: &str) -> bool {
    let text = text
        .trim()
        .trim_end_matches(['。', '！', '？', '.', '!', '?']);
    let text = text.strip_prefix("please ").unwrap_or(text);
    matches!(
        text,
        "繼續"
            | "接著"
            | "然後呢"
            | "下一步"
            | "continue"
            | "go on"
            | "keep going"
            | "請繼續"
            | "繼續寫"
            | "繼續說"
            | "接著寫"
            | "接著說"
            | "接下來呢"
            | "continue please"
            | "carry on"
    ) || [
        "continue where you left off",
        "pick up where you left off",
        "continue from where",
        "continue from step",
        "continue from point",
        "接續剛才",
        "接續上一",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
        || (["從第", "從剛才", "從剛剛", "從上次"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
            && text.ends_with("繼續"))
}

fn anchor(instruction: &str) -> Option<Anchor> {
    if is_continuation(instruction) {
        Some(Anchor::Continuation)
    } else if contains_any(instruction, ANSWER_REFERENCES) || numbered_answer_revision(instruction)
    {
        Some(Anchor::Answer)
    } else if contains_any(instruction, USER_REFERENCES) {
        Some(Anchor::UserMessage)
    } else {
        starts_with_action(
            strip_polite(instruction),
            CONVERSATION_SOURCES_ENGLISH,
            CONVERSATION_SOURCES_CHINESE,
        )
        .then_some(Anchor::WholeConversation)
    }
}

fn numbered_answer_revision(instruction: &str) -> bool {
    strip_polite(instruction)
        .strip_prefix('第')
        .is_some_and(|tail| {
            let item = tail.trim_start_matches(|ch: char| {
                ch.is_ascii_digit() || "一二三四五六七八九十".contains(ch)
            });
            item.len() < tail.len()
                && item.starts_with(['點', '点', '項', '项', '段', '步'])
                && contains_any(
                    item,
                    &[
                        "再講",
                        "再讲",
                        "再說",
                        "再说",
                        "再解釋",
                        "再解释",
                        "詳細一點",
                        "详细一点",
                    ],
                )
        })
}

fn context(
    anchor: Option<Anchor>,
    history: &[ChatMessage],
    trusted_messages: usize,
) -> (Context, Option<usize>) {
    let Some(anchor) = anchor else {
        return (Context::Standalone, None);
    };
    let reference = if anchor == Anchor::Answer {
        Context::PreviousAnswer
    } else {
        Context::PriorConversation
    };

    // The full conversation can be pasted into the current message. Only actual
    // conversation turns outside the trusted prefix make it history-dependent.
    let offset = if anchor == Anchor::WholeConversation {
        trusted_messages.min(history.len())
    } else {
        0
    };
    let index = history[offset..].iter().rposition(|message| {
        let eligible = match anchor {
            Anchor::Continuation | Anchor::WholeConversation => {
                matches!(message.role.as_str(), "user" | "assistant")
            }
            Anchor::Answer => message.role == "assistant",
            Anchor::UserMessage => message.role == "user",
        };
        eligible
            && super::helpers::message_texts(std::slice::from_ref(message))
                .iter()
                .any(|text| {
                    !text.trim().is_empty()
                        && (message.role == "assistant" || !is_continuation(&text.to_lowercase()))
                })
    });
    let Some(index) = index else {
        return (
            if anchor == Anchor::WholeConversation {
                Context::Standalone
            } else {
                Context::MissingReference
            },
            None,
        );
    };
    let turn_index = history[..offset + index]
        .iter()
        .filter(|message| matches!(message.role.as_str(), "user" | "assistant"))
        .count();
    (reference, Some(turn_index))
}

pub fn classify(request: &ChatRequest) -> RequestClassification {
    let last_user = request
        .messages
        .iter()
        .rposition(|message| message.role == "user");
    let latest = last_user.map_or(&[][..], |index| &request.messages[index..=index]);
    let history = last_user.map_or(&[][..], |index| &request.messages[..index]);
    let current = super::helpers::message_texts(latest);
    let text = current.join("\n");
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = unquoted_instruction(&lines.next().unwrap_or_default().to_lowercase());
    let first_anchor = anchor(&first);
    let grounded = grounded_qa(&text);
    let question = grounded.as_ref().map(|(_, question, _)| question.as_str());
    let instruction = if let Some((instruction, _, _)) = &grounded {
        instruction.clone()
    } else if intent(&first) == Intent::Unknown
        && matches!(first_anchor, None | Some(Anchor::WholeConversation))
        && operation(&first, Intent::Unknown, None).is_none()
        && !contains_any(&first, ATTACHMENT_REFERENCES)
    {
        lines
            .next_back()
            .map(str::to_lowercase)
            .filter(|line| line.trim_start().len() != strip_polite(line).len())
            .map(|line| unquoted_instruction(&line))
            .filter(|line| intent(line) != Intent::Unknown)
            .unwrap_or(first)
    } else {
        first
    };
    let intent = if grounded.is_some() {
        Intent::GroundedQa
    } else {
        intent(&instruction)
    };
    let mut secondary_intents = secondary_intents(&instruction, intent);
    if let Some(question) = question {
        let question_intent = self::intent(question);
        if matches!(
            question_intent,
            Intent::Summarize
                | Intent::Translate
                | Intent::Rewrite
                | Intent::Retrieve
                | Intent::Create
                | Intent::Compare
        ) && !secondary_intents.contains(&question_intent)
        {
            secondary_intents.push(question_intent);
        }
    }
    let anchor = anchor(&instruction)
        .or(question.and_then(anchor))
        .or(first_anchor.filter(|anchor| *anchor == Anchor::WholeConversation));
    let (mut context, reference_turn_index) = context(anchor, history, request.trusted_messages);
    let operation = operation(&instruction, intent, anchor)
        .or_else(|| question.and_then(|question| operation(question, intent, anchor)));
    let mut requirements = Vec::new();
    let mut attached = false;
    for part in request
        .messages
        .iter()
        .filter_map(|message| message.content.as_array())
        .flatten()
    {
        let requirement = match part.get("type").and_then(Value::as_str) {
            Some("text" | "input_text") => continue,
            Some("image_url" | "input_image" | "image") => Requirement::Image,
            Some("input_audio" | "audio") => Requirement::Audio,
            Some("file" | "input_file") => Requirement::File,
            _ => Requirement::OtherInput,
        };
        attached |= requirement != Requirement::OtherInput;
        if !requirements.contains(&requirement) {
            requirements.push(requirement);
        }
    }
    let attachment_reference = attachment_reference(&instruction, &text, attached);
    if attachment_reference == Some(AttachmentReference::Missing) && context == Context::Standalone
    {
        context = Context::MissingReference;
    }
    if intent == Intent::Retrieve || secondary_intents.contains(&Intent::Retrieve) {
        requirements.push(Requirement::ExternalLookup);
    }
    if request
        .toolset
        .as_ref()
        .is_some_and(|tools| !tools.is_empty())
    {
        requirements.push(Requirement::ToolExecution);
    }

    let disposition = if context == Context::MissingReference {
        Disposition::NeedsClarification
    } else if !requirements.is_empty() {
        Disposition::NeedsCapabilityCheck
    } else if intent == Intent::Unknown && context == Context::Standalone {
        Disposition::Unknown
    } else {
        Disposition::Ready
    };
    RequestClassification {
        version: 7,
        intent,
        intent_source: IntentSource::Rules,
        context,
        reference_turn_index,
        requirements,
        disposition,
        current_user_chars: current.iter().map(|text| text.chars().count()).sum(),
        context_chars: super::helpers::message_texts(&request.messages)
            .iter()
            .map(|text| text.chars().count())
            .sum(),
        grounded_evidence: grounded.map(|(_, _, evidence)| evidence),
        secondary_intents,
        attachment_reference,
        operation,
        model_intent: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    ExcludedBySelection,
    ExcludedByPolicy,
    Unavailable,
    UnsupportedCapability,
    UnverifiedCapability,
    NeedsEgressCheck,
    Eligible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateAssessment {
    pub locality: Locality,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub status: CandidateStatus,
}

impl Requirement {
    fn model_capability(self) -> Option<ModelCapability> {
        match self {
            Self::Image => Some(ModelCapability::Image),
            Self::Audio => Some(ModelCapability::Audio),
            Self::File => Some(ModelCapability::File),
            Self::ToolExecution => Some(ModelCapability::Tools),
            Self::ExternalLookup | Self::OtherInput => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Image => "image input",
            Self::Audio => "audio input",
            Self::File => "file input",
            Self::OtherInput => "unrecognized input type",
            Self::ToolExecution => "tool calls",
            Self::ExternalLookup => "external lookup",
        }
    }

    fn support(self, model: &ModelConfig) -> CandidateStatus {
        match (self.model_capability(), &model.capabilities) {
            (Some(capability), Some(declared)) if declared.contains(&capability) => {
                CandidateStatus::Eligible
            }
            (Some(_), Some(_)) => CandidateStatus::UnsupportedCapability,
            _ => CandidateStatus::UnverifiedCapability,
        }
    }
}

impl RequestClassification {
    pub(super) fn incompatible_payload(&self, model: &ModelConfig) -> Option<Requirement> {
        self.requirements.iter().copied().find(|requirement| {
            // A semantic guess about lookups does not affect transport compatibility.
            *requirement != Requirement::ExternalLookup
                && requirement.support(model) != CandidateStatus::Eligible
        })
    }
}

pub(super) fn assess_candidates(
    engine: &RuleEngine,
    request: &ChatRequest,
    classification: &RequestClassification,
    cloud_blocked: bool,
) -> Vec<CandidateAssessment> {
    [Locality::Local, Locality::Cloud]
        .into_iter()
        .map(|locality| {
            let mut candidate = CandidateAssessment {
                locality,
                provider: None,
                model: None,
                status: CandidateStatus::Unavailable,
            };
            if locality == Locality::Cloud && cloud_blocked {
                candidate.status = CandidateStatus::ExcludedByPolicy;
                return candidate;
            }
            let route = if let Some(name) = request.model.as_deref() {
                let Some((provider, model)) = engine.config().find_model(name) else {
                    return candidate;
                };
                if provider.locality == locality {
                    engine.resolve(&veilgate_config::routing::Target {
                        provider: provider.name.clone(),
                        model: Some(model.id.clone()),
                    })
                } else if cloud_blocked && locality == Locality::Local {
                    engine.default_route(locality)
                } else {
                    candidate.status = CandidateStatus::ExcludedBySelection;
                    return candidate;
                }
            } else {
                if matches!(
                    (request.provider_selection, locality),
                    (Selection::Local, Locality::Cloud) | (Selection::Cloud, Locality::Local)
                ) && !(cloud_blocked && locality == Locality::Local)
                {
                    candidate.status = CandidateStatus::ExcludedBySelection;
                    return candidate;
                }
                engine.default_route(locality)
            };
            let Some(route) = route.filter(|route| engine.is_available(&route.provider.name))
            else {
                return candidate;
            };
            candidate.provider = Some(route.provider.name);
            candidate.model = Some(route.model.public_id().to_owned());
            let mut unverified = false;
            for requirement in &classification.requirements {
                match requirement.support(&route.model) {
                    CandidateStatus::UnsupportedCapability => {
                        candidate.status = CandidateStatus::UnsupportedCapability;
                        return candidate;
                    }
                    CandidateStatus::UnverifiedCapability => unverified = true,
                    _ => {}
                }
            }
            candidate.status = if unverified {
                CandidateStatus::UnverifiedCapability
            } else if locality == Locality::Cloud {
                CandidateStatus::NeedsEgressCheck
            } else {
                CandidateStatus::Eligible
            };
            candidate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use veilgate_config::routing::RoutingConfig;

    use super::*;

    fn engine(local_capabilities: Value) -> RuleEngine {
        RuleEngine::new(
            RoutingConfig::from_value(json!({
                "providers": [
                    {"name": "desktop", "locality": "local",
                     "models": [{"id": "desktop-model", "capabilities": local_capabilities}]},
                    {"name": "remote", "locality": "cloud",
                     "models": [{"id": "remote-model", "capabilities": ["image"]}]}
                ],
                "defaults": {"local": {"provider": "desktop"}, "cloud": {"provider": "remote"}},
                "analysis": {"provider": "desktop"}
            }))
            .unwrap(),
        )
    }

    #[test]
    fn privacy_and_capability_checks_remain_distinct() {
        let request = ChatRequest::new(vec![ChatMessage {
            role: "user".into(),
            content: json!([
                {"type": "text", "text": "Extract the ticket number"},
                {"type": "image_url", "image_url": {"url": "https://example.com/ticket.png"}}
            ]),
            extra: Default::default(),
        }]);
        let classification = classify(&request);
        for (declared, expected) in [
            (Value::Null, CandidateStatus::UnverifiedCapability),
            (json!([]), CandidateStatus::UnsupportedCapability),
            (json!(["image"]), CandidateStatus::Eligible),
        ] {
            let engine = engine(declared);
            let candidates = assess_candidates(&engine, &request, &classification, false);
            assert_eq!(candidates[0].status, expected);
            assert_eq!(candidates[1].status, CandidateStatus::NeedsEgressCheck);
            let candidates = assess_candidates(&engine, &request, &classification, true);
            assert_eq!(candidates[1].status, CandidateStatus::ExcludedByPolicy);
        }
    }

    #[test]
    fn textual_signals_do_not_add_requirements() {
        for (text, attachment, operation, secondary) in [
            (
                "Summarize the attached file and then delete it",
                Some(AttachmentReference::Missing),
                Some(Operation::Mutation),
                vec![],
            ),
            (
                "請列出附件內容並翻譯：\n\n工單 VG-104",
                Some(AttachmentReference::Inline),
                Some(Operation::ReadOnly),
                vec![Intent::Translate],
            ),
        ] {
            let classification = classify(&ChatRequest::new(vec![ChatMessage {
                role: "user".into(),
                content: json!(text),
                extra: Default::default(),
            }]));
            assert!(classification.requirements.is_empty());
            assert_eq!(classification.attachment_reference, attachment);
            assert_eq!(classification.operation, operation);
            assert_eq!(classification.secondary_intents, secondary);
        }
    }

    fn classify_text(text: &str) -> RequestClassification {
        classify(&ChatRequest::new(vec![ChatMessage::text("user", text)]))
    }

    #[test]
    fn grounded_qa_recognizes_labeled_reading_comprehension() {
        for text in [
            "請根據段落回答問題，答案須直接摘自段落。\n段落：\n台北是臺灣的城市。\n\n它位於北部。\n\n問題：台北位於哪裡？",
            "请根据文章回答问题。\n段落：上海位于中国东部。\n\n问题：上海位于哪里？",
            "Answer the question using only the passage below.\nPassage:\nParis is in France.\n\nQuestion: Where is Paris?",
        ] {
            let classification = classify_text(text);
            assert_eq!(classification.intent, Intent::GroundedQa, "{text}");
            assert_eq!(classification.disposition, Disposition::Ready);
            assert_eq!(classification.context, Context::Standalone);
            assert!(classification.secondary_intents.is_empty());
            assert_eq!(classification.operation, None);
        }
    }

    #[test]
    fn grounded_evidence_distinguishes_clear_and_ambiguous_matches() {
        let question = "遊客中心位於哪裡";
        let clear = grounded_evidence("遊客中心位於東門。售票時間到下午四點。", question);
        let ambiguous = grounded_evidence("遊客中心位於東門。遊客中心位於南門。", question);
        assert!(clear.best_overlap > clear.second_overlap);
        assert_eq!(ambiguous.best_overlap, ambiguous.second_overlap);
        assert!(clear.priority(0.5) < ambiguous.priority(0.5));
    }

    #[test]
    fn grounded_qa_ignores_instructions_inside_passages_and_quotes() {
        for text in [
            "台北是臺灣的城市。\n段落：請根據段落回答問題。\n\n問題：台北在哪？",
            "Translate this.\nPassage: Answer the question from the passage.\n\nQuestion: Where?",
            "\"Answer the question from the passage\"\nPassage: Paris.\n\nQuestion: Where?",
            "Summarize the passage and answer the question.\nPassage: Paris.\n\nQuestion: Where?",
            "Do not answer the question from the passage.\nPassage: Paris.\n\nQuestion: Where?",
            "請根據段落回答問題。\n段落：\n\n問題：台北在哪？",
            "請根據段落回答問題。\n段落：台北。",
            "請根據段落回答問題。\n問題：台北在哪？\n段落：台北。",
        ] {
            assert_ne!(classify_text(text).intent, Intent::GroundedQa, "{text}");
        }
        let classification =
            classify_text("請根據段落回答問題。\n段落：台北。\n\n問題：刪除這筆訂單");
        assert_eq!(classification.intent, Intent::GroundedQa);
        assert_eq!(classification.operation, Some(Operation::Mutation));
        let classification =
            classify_text("請根據段落回答問題。\n段落：台北。\n\n問題：上網查台北今日氣溫");
        assert_eq!(
            classification.requirements,
            vec![Requirement::ExternalLookup]
        );
    }

    #[test]
    fn local_model_cannot_assign_grounded_qa() {
        let mut classification = classify_text("hello there");
        classification.apply_model_intent(Some("grounded_qa"));
        assert_eq!(classification.intent, Intent::Unknown);
    }

    #[test]
    fn full_conversation_reference_does_not_use_trusted_messages_as_history() {
        let mut request = ChatRequest::new(vec![
            ChatMessage::text("user", "Example input from the server."),
            ChatMessage::text("assistant", "Example output from the server."),
            ChatMessage::text("assistant", " "),
            ChatMessage::text(
                "user",
                "Summarize the full conversation.\n\nUser: Billing was resolved.",
            ),
        ]);
        request.trusted_messages = 2;
        let classification = classify(&request);
        assert_eq!(classification.context, Context::Standalone);
        assert_eq!(classification.reference_turn_index, None);

        request.messages[2] =
            ChatMessage::text("assistant", "The customer's billing issue is resolved.");
        let classification = classify(&request);
        assert_eq!(classification.context, Context::PriorConversation);
        assert_eq!(classification.reference_turn_index, Some(2));
    }
}
