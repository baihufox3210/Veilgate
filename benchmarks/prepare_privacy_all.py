#!/usr/bin/env python3
"""Build a local JSONL evaluation for every built-in masking type."""

import argparse
from base64 import b64encode, urlsafe_b64encode
from collections import Counter
import json
from pathlib import Path
import re

from prepare_privacy_eval import FIELDS, expand, values_for


KINDS = (
    "person_name", "email", "taiwan_mobile", "taiwan_landline", "address",
    "taiwan_id", "taiwan_resident_certificate", "taiwan_ubn", "passport", "nhi_card",
    "credit_card", "api_key", "jwt", "private_key", "password",
)
LABELS = {kind: kind for kind in KINDS}
CONTROL_CONTEXTS = {
    "person_name": ("客服轉交單位：{ref}。", "受理窗口由{ref}統一處理。"),
    "email": ("網站主機名稱：{ref}，用於檢查連線。", "服務網域記為 {ref}。"),
    "taiwan_mobile": ("內部分機編號：{ref}。", "系統呼叫佇列代碼 {ref} 已完成。"),
    "taiwan_landline": ("維護工站內線代號 {ref}，請記入排程。", "電話線路測試的機器識別碼：{ref}。"),
    "address": ("會議地區：{ref}。", "服務範圍標籤為 {ref}。"),
    "taiwan_id": ("請核對文件產生器的錯誤範例 {ref}。", "表單驗證練習：{ref} 是檢核碼不通過的示意字串。"),
    "taiwan_resident_certificate": ("身分欄位測試樣本 {ref} 未通過檢核。", "QA 工作表：{ref} 是錯誤格式示意。"),
    "taiwan_ubn": ("倉儲品項代碼：{ref}。", "批次記錄參考號為 {ref}。"),
    "passport": ("護照表單的欄位代碼：{ref}。", "登錄畫面使用測試欄位名 {ref}。"),
    "nhi_card": ("健保卡欄位的格式檢查用短代碼：{ref}。", "教材以 {ref} 示意長度不正確。"),
    "credit_card": ("交易表單格式測試：{ref} 的檢核碼不通過。", "驗證教材：{ref} 是非有效卡號範例。"),
    "api_key": ("測試環境的操作標籤：{ref}。", "把 {ref} 作為本次文件章節名。"),
    "jwt": ("套件版本：{ref}。", "此次發版使用公開識別碼 {ref}。"),
    "private_key": ("測試文件中的公開金鑰範例（不可用）：\n{ref}", "樣本格式只展示公鑰標頭：\n{ref}"),
    "password": ("密碼：{ref}，此欄位是設定狀態。", "表單顯示 password: {ref}；目前不開放登入。"),
}
ID_LETTERS = "ABCDEFGHJKLMNPQRSTUVXYWZIO"
FULLWIDTH = str.maketrans("0123456789", "０１２３４５６７８９")

# Published sandbox numbers from https://docs.stripe.com/testing#cards.
# Keep the payment fixture to test numbers, independent of any live account.
TEST_CARDS = (
    "4242424242424242", "4000056655665556", "5555555555554444",
    "2223003122003222", "5200828282828210", "5105105105105100",
    "378282246310005", "371449635398431", "6011111111111117",
    "6011000990139424", "6011981111111113", "3056930009020004",
    "36227206271667", "6555900000604105", "3566002020360505",
    "6200000000000005", "6200000000000047", "6205500000000000004",
)


def taiwan_number(index, variant):
    letter = ID_LETTERS[(index // 3) % len(ID_LETTERS)]
    code = ID_LETTERS.index(letter) + 10
    if variant == "old":
        second = "ABCD"[(index // 2) % 4]
        category = (ID_LETTERS.index(second) + 10) % 10
    else:
        categories = "89" if variant == "new" else "12"
        second = categories[(index // 2 if variant == "new" else index) % 2]
        category = int(second)
    serial = f"{index:07d}"
    weighted = code // 10 + (code % 10) * 9 + category * 8
    weighted += sum(int(digit) * weight for digit, weight in zip(serial, range(7, 0, -1)))
    result = f"{letter}{second}{serial}{-weighted % 10}"
    style = index // 4 % 4
    if variant != "old" and style == 2:
        return result.translate(FULLWIDTH)
    if style == 3:
        return result.lower()
    return result


def business_number(index, alternate):
    prefix = f"{index:06d}7" if alternate else f"{index:07d}"
    weights = (1, 2, 1, 2, 1, 2, 4)
    products = (int(digit) * weight for digit, weight in zip(prefix, weights))
    total = sum(product // 10 + product % 10 for product in products)
    target = 4 if alternate else 0
    return f"{prefix}{(target - total) % 5 + 5 * (index % 2)}"


def public_test_card(variant):
    digits = TEST_CARDS[variant % len(TEST_CARDS)]
    style = (variant // len(TEST_CARDS)) % 6
    if style >= 3:
        digits = digits.translate(FULLWIDTH)
    if style % 3 == 0:
        return digits
    separator = " " if style % 3 == 1 else "-"
    boundaries = (4, 10) if len(digits) == 15 else tuple(range(4, len(digits), 4))
    return separator.join(
        digits[start:end] for start, end in zip((0, *boundaries), (*boundaries, len(digits)))
    )


def dummy_credential(kind, index):
    suffix = f"TESTONLYSYNTHETIC{index:08d}"
    if kind == "api_key":
        formats = (
            lambda: "sk-proj-" + suffix,
            lambda: "AKIA" + f"DUMMY{index:011d}",
            lambda: "ghp_" + suffix.ljust(36, "X"),
            lambda: "AIza" + suffix.ljust(35, "X"),
            lambda: "xoxb-" + suffix,
        )
        return formats[index % len(formats)]()
    if kind == "jwt":
        # The JSON fields are fixtures and the final segment is not a signature.
        header = urlsafe_b64encode(b'{"alg":"test-only-invalid"}').decode().rstrip("=")
        body = json.dumps({"fixture": suffix}).encode()
        payload = urlsafe_b64encode(body).decode().rstrip("=")
        return f"{header}.{payload}.INVALIDTESTSIGNATURE"
    if kind == "private_key":
        label = ("PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY", "OPENSSH PRIVATE KEY")[index % 4]
        data = b64encode(("Not a usable key: " + suffix).encode()).decode()
        return f"-----BEGIN {label}-----\n{data}\n-----END {label}-----"
    return f"Fixture!{index:08d}DoNotUse"


def make_value(kind, index, variant):
    if kind == "person_name":
        return values_for(index, mixed_names=True)["name"], "mixed_length"
    if kind == "email":
        username = ("qa", "reports+qa", "service.audit", "bi-lingual")[index % 4]
        domain = ("example.test", "example.com", "ops.example.test")[index % 3]
        return f"{username}{index:06d}@{domain}", "example_domain"
    if kind == "taiwan_mobile":
        tail = f"{index:06d}"
        prefix = f"9{index % 100:02d}"
        forms = (
            f"0{prefix}{tail}", f"0{prefix}-{tail[:3]}-{tail[3:]}",
            f"+886 {prefix} {tail[:3]} {tail[3:]}", f"+886{prefix}{tail}",
            f"0{prefix}-{tail[:3]}-{tail[3:]}".translate(FULLWIDTH),
        )
        slot = index % len(forms)
        return forms[slot], ("plain", "hyphenated", "international_spaced", "international_plain", "fullwidth")[slot]
    if kind == "taiwan_landline":
        area, exchange_len = (("02", 4), ("03", 3), ("07", 3), ("037", 2))[index % 4]
        number = f"{index + 10 ** (exchange_len + 3):0{exchange_len + 4}d}"[-exchange_len - 4:]
        exchange, subscriber = number[:-4], number[-4:]
        forms = (
            f"{area}-{exchange}-{subscriber}", f"({area}){exchange}-{subscriber}",
            f"+886-{area[1:]}-{exchange}-{subscriber}", f"{area}{exchange}{subscriber}",
        )
        return forms[index // 4 % len(forms)], f"area_{area}"
    if kind == "address":
        if index % 5 == 0:
            return f"{index + 1} Fictional Road, Suite {index % 13 + 1}", "english"
        return values_for(index)["address"], "taiwan"
    if kind == "taiwan_id":
        return taiwan_number(index, "national"), "national"
    if kind == "taiwan_resident_certificate":
        form = "new" if index % 2 == 0 else "old"
        return taiwan_number(index, form), form
    if kind == "taiwan_ubn":
        alternate = index % 4 == 0
        return business_number(index, alternate), "alternate_checksum" if alternate else "checksum"
    if kind == "passport":
        return (f"{index:09d}" if index % 2 == 0 else f"X{index:07d}"), "number" if index % 2 == 0 else "alphanumeric"
    if kind == "nhi_card":
        digits = f"{index:012d}"
        sep = ("", "-", " ")[index % 3]
        return sep.join((digits[:4], digits[4:8], digits[8:])), ("plain", "hyphenated", "spaced")[index % 3]
    if kind == "credit_card":
        return public_test_card(variant), "sandbox_card"
    return dummy_credential(kind, index), "inert_shape"


def control_value(kind, index, variant):
    if kind in {"taiwan_id", "taiwan_resident_certificate", "taiwan_ubn", "credit_card"}:
        original, _ = make_value(kind, index, variant)
        delta = 2 if kind == "taiwan_ubn" else 1
        digit = str((int(original[-1]) + delta) % 10)
        return original[:-1] + (digit if original[-1].isascii() else digit.translate(FULLWIDTH))
    if kind == "private_key":
        return f"-----BEGIN PUBLIC KEY-----\nPUBLICFIXTURE{index}\n-----END PUBLIC KEY-----"
    if kind == "password":
        return ("disabled", "locked", "未設定", "停用", "unavailable")[variant % 5] + f"-狀態{index}"
    return {
        "person_name": ("客服中心", "財務團隊", "倉儲組", "資料審查小組")[variant % 4] + f"（組別{index}）",
        "email": f"svc{index}.example.test",
        "taiwan_mobile": f"M-{index % 10000:04d}-{index // 10000:02d}",
        "taiwan_landline": f"E-{index % 10000:04d}-{index // 10000:02d}",
        "address": ("臺北市中山區", "高雄市苓雅區", "花蓮縣花蓮市")[variant % 3] + f"（服務區{index}）",
        "passport": f"欄位-{index:06d}-DEMO",
        "nhi_card": f"{index:011d}",
        "api_key": f"DOC-EXAMPLE-{index:06d}",
        "jwt": f"demo.1.{index}",
    }[kind]


def check_templates(sets):
    if set(sets) != {"single", "mixed", "negative"} or set(sets["single"]) != set(KINDS):
        raise ValueError("template keys do not cover all built-in types")
    if any(len(rows) < 8 for rows in sets["single"].values()):
        raise ValueError("each built-in type must have at least eight contexts")
    seen = set()
    for group, rows in (
        ("single", (t for group in sets["single"].values() for t in group)),
        ("mixed", sets["mixed"]),
        ("negative", sets["negative"]),
    ):
        for text in rows:
            fields = Counter(FIELDS.findall(text))
            if group == "single":
                valid = fields == {"value": 1}
            elif group == "negative":
                valid = fields == {"ref": 1}
            else:
                valid = (
                    fields.keys() <= LABELS.keys()
                    and len(fields) in (2, 3)
                    and sum(fields.values()) <= len(fields) + 1
                )
            if text in seen or not valid or re.search(r"[{}]", FIELDS.sub("", text)):
                raise ValueError(f"invalid or duplicate {group} template: {text}")
            seen.add(text)


def generate(templates, variants):
    check_templates(templates)
    if not 1 <= variants <= len(TEST_CARDS) * 6:
        raise ValueError("variant count exceeds the distinct sandbox card formats")
    definitions = []
    for kind in KINDS:
        definitions.extend(
            (f"single-{kind}-{i:02d}", "single", t.replace("{value}", "{" + kind + "}"))
            for i, t in enumerate(templates["single"][kind], start=1)
        )
    for group in ("mixed", "negative"):
        definitions.extend((f"{group}-{i:02d}", group, t) for i, t in enumerate(templates[group], start=1))
    definitions.extend(
        (f"control-{kind}-{i:02d}", f"control/{kind}", t)
        for kind, rows in CONTROL_CONTEXTS.items()
        for i, t in enumerate(rows, start=1)
    )

    seen = set()
    for number, (template_id, group, template) in enumerate(definitions):
        kinds = tuple(dict.fromkeys(FIELDS.findall(template)))
        for variant in range(variants):
            index = number * variants + variant
            if group == "negative" or group.startswith("control/"):
                values = {"ref": f"DOC-QA-{index:06d}-X"}
                if group.startswith("control/"):
                    values = {"ref": control_value(group.split("/", 1)[1], index, variant)}
                formats = {}
            else:
                generated = {kind: make_value(kind, index, variant) for kind in kinds}
                values = {kind: value for kind, (value, _) in generated.items()}
                formats = {kind: form for kind, (_, form) in generated.items()}
            text, spans = expand(template, values, LABELS)
            if text in seen:
                raise ValueError(f"duplicate rendered text in {template_id}")
            seen.add(text)
            cohort = f"single/{kinds[0]}/{formats[kinds[0]]}" if group == "single" else group
            yield {"template": template_id, "group": cohort, "text": text, "spans": spans}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--templates", type=Path, default=Path(__file__).with_name("privacy_eval_all_templates.json"))
    parser.add_argument("--variants", type=int, default=80)
    parser.add_argument(
        "--structured-regression", action="store_true", help="run the supplemental six-category suite"
    )
    args = parser.parse_args()
    templates = json.loads(args.templates.read_text(encoding="utf-8"))
    if args.structured_regression:
        suite_path = Path(__file__).with_name("privacy_eval_structured_regression_templates.json")
        suite = json.loads(suite_path.read_text(encoding="utf-8"))
        templates["single"].update(suite["single"])
        templates["negative"] = suite["negative"]
    for row in generate(templates, args.variants):
        if args.structured_regression:
            group = row["group"].split("/")
            suite_case = group[0] == "negative" or (group[0] == "single" and group[1] in suite["single"])
            if not suite_case:
                continue
        print(json.dumps(row, ensure_ascii=False))


if __name__ == "__main__":
    main()
