pub const EMAIL_PATTERN: &str = r#"(?<![A-Za-z0-9_.+-])[A-Za-z0-9_+-]+(?:\.[A-Za-z0-9_+-]+)*@(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?![A-Za-z0-9_-])"#;
pub const TAIWAN_MOBILE_PATTERN: &str = r#"(?<![A-Za-z0-9_])(?:[0０][9９]\d{2}|(?:\+?[8８][8８][6６][- ]?)[9９]\d{2})[- ]?\d{3}[- ]?\d{3}(?![A-Za-z0-9_])"#;
pub const TAIWAN_LANDLINE_PATTERN: &str = r#"(?<![A-Za-z0-9_+])(?:\(0[2-8]\d{0,2}\)|0[2-8]\d{0,2}|\+?886[- ]?\(?[2-8]\d{0,2}\)?)[- ]?\d{2,4}[- ]?\d{4}(?![A-Za-z0-9_])"#;
pub const TAIWAN_ADDRESS_PATTERN: &str = r#"(?:(?:[台臺]北|新北|桃園|[台臺]中|[台臺]南|高雄|基隆|新竹|嘉義|苗栗|彰化|南投|雲林|屏東|宜蘭|花蓮|[台臺]東|澎湖|金門|連江)[縣市])?(?:(?:(?![在到於住家是從往去來和跟與及我你他她址])[\x{4e00}-\x{9fff}]){1,3}[區鄉鎮市])?(?:(?:(?![在到於住家是從往去來和跟與及我你他她址])[\x{4e00}-\x{9fff}]){1,3}[村里](?:\d+鄰)?)?(?:(?:(?![在到於住家是從往去來和跟與及我你他她址])[\x{4e00}-\x{9fff}])|\d){1,8}?(?:路|街|大道)(?:\s*[東西南北]?[一二三四五六七八九十\d]+段)?(?:\s*\d+\s*巷)?(?:\s*\d+\s*弄)?\s*\d+(?:[-之]\d+)?\s*號(?:\s*之\s*\d+)?(?:\s*\d+\s*[樓F](?:\s*之\s*\d+)?)?"#;
pub const STREET_ADDRESS_PATTERN: &str = r#"(?<![A-Za-z0-9_])\d{1,6}\s+(?:[A-Z][A-Za-z.'-]*\s+){1,4}(?:Street|St|Avenue|Ave|Road|Rd|Boulevard|Blvd|Lane|Ln|Drive|Dr|Way|Court|Ct|Place|Pl|Terrace|Parkway|Pkwy)\b\.?(?:,?\s*(?:Apt|Suite|Unit|#)\.?\s*[A-Za-z0-9-]+)?"#;
pub const TAIWAN_ID_PATTERN: &str = r#"(?i)(?<![A-Za-z0-9_])[A-Z][12１２]\d{8}(?![A-Za-z0-9_])"#;
pub const TAIWAN_ARC_PATTERN: &str = r#"(?i)(?<![A-Za-z0-9_])[A-Z][89]\d{8}(?![A-Za-z0-9_])"#;
pub const TAIWAN_OLD_ARC_PATTERN: &str = r#"(?i)(?:居留證|居留|統一證號|\bARC\b|\bUI No\b|resident (?:permit|certificate))[^\n]{0,24}?(?<![A-Za-z0-9])(?P<value>[A-Z][A-D]\d{8})(?![A-Za-z0-9_])"#;
pub const CREDIT_CARD_PATTERN: &str = r#"(?<!\d)(?:\d[ -]?){12,18}\d(?!\d)"#;
pub const TAIWAN_UBN_PATTERN: &str =
    r#"(?i)(?:統一編號|統編|UBN|VAT(?: number)?|tax id)\s*[:：#]?\s*(?P<value>\d{8})(?!\d)"#;
pub const PASSPORT_PATTERN: &str = r#"(?i)(?:護照(?:號碼|號)?|passport(?: (?:no\.?|number))?)\s*[:：#]?\s*(?P<value>[A-Z0-9]{6,9})(?![A-Za-z0-9_])"#;
pub const NHI_CARD_PATTERN: &str = r#"(?i)(?:健保卡(?:號|號碼)?|NHI(?: card)?(?: number)?)\s*[:：#]?\s*(?P<value>\d{4}[- ]?\d{4}[- ]?\d{4})(?!\d)"#;
pub const API_KEY_PATTERN: &str = r#"(?<![A-Za-z0-9_])(?:sk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|ASIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,}|AIza[0-9A-Za-z_-]{35}|xox[abprs]-[A-Za-z0-9-]{10,})"#;
pub const JWT_PATTERN: &str =
    r#"(?<![A-Za-z0-9_])eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}"#;
pub const PRIVATE_KEY_PATTERN: &str =
    r#"-----BEGIN (?:[A-Z]+ )*PRIVATE KEY-----[\s\S]*?-----END (?:[A-Z]+ )*PRIVATE KEY-----"#;
pub const PASSWORD_PATTERN: &str =
    r#"(?i)(?:password|passwd|pwd|passcode|密碼)\s*[:=：]\s*(?P<value>[^\s,;，；]{4,})"#;
pub const CARD_PREFIXES: &str = r#"(?:222[1-9]|22[3-9]\d|2[3-6]\d{2}|27[01]\d|2720|[3-6]\d{3})\d+"#;
pub const NOT_AFTER_WORD: &str = r#"(?<![A-Za-z0-9_])"#;
pub const NOT_BEFORE_WORD: &str = r#"(?![A-Za-z0-9_])"#;
pub const CHINESE_SURNAME: &str = "(?:歐陽|司馬|諸葛|上官|司徒|張簡|范姜|陳|林|黃|張|李|王|吳|劉|蔡|楊|許|鄭|謝|郭|洪|曾|邱|廖|賴|周|徐|蘇|葉|莊|呂|江|何|蕭|羅|潘|簡|朱|鍾|游|彭|詹|胡|施|沈|余|盧|梁|趙|顏|柯|翁|魏|孫|戴|范|宋|鄧|杜|傅|侯|曹|薛|丁|卓|阮|馬|董|溫|唐|藍|蔣|紀|姚|馮|歐|湯|康|姜|汪|鄒|尤|巫|鐘|黎|涂|龔|嚴|韓|袁|童|陸|夏|柳|邵|錢|伍|倪|譚|駱|熊|秦|顧|俞|雷|饒|闕|凌|崔|辛|辜|陶|葛|池|孟|褚|殷|麥|賀|賈|莫|裴|樊|佘|陈|黄|张|刘|杨|许|郑|谢|赖|苏|叶|庄|吕|萧|罗|钟|卢|赵|颜|孙|邓|汤|邹|龚|严|韩|陆|钱|谭|骆|顾|饶|阙)";
pub const CHINESE_GIVEN_NAME: &str =
    "(?:(?![的是在住和跟與及我你他她了啊呢嗎吧要想說也都就還來去])[\\x{4e00}-\\x{9fff}]){1,2}";
pub const CHINESE_NAME_CUE: &str = "(?:我叫|我是|叫做|名叫|姓名|名字是|本名|病患|患者|病人|客戶|聯絡人|負責人|收件人|寄件人|申請人|委託人|被保險人|要保人|立書人|家屬|员工|員工|學生|学生)";
pub const CHINESE_NAME_TITLE: &str = "(?:先生|小姐|女士|太太|醫師|醫生|護理師|律師|會計師|老師|教授|同學|經理|主任|董事長|總經理|医生|老师|经理)";
