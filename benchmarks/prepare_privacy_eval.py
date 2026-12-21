#!/usr/bin/env python3
"""Expand synthetic privacy templates to JSONL with UTF-8 byte-span labels."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys


FIELDS = re.compile(r"\{([a-z_]+)\}")
GROUPS = ("single", "multi", "repeated", "negative")
KINDS = {
    "name": "person_name",
    "email": "email",
    "mobile": "taiwan_mobile",
    "landline": "taiwan_landline",
    "address": "address",
}
SURNAMES = "陳林黃張李王吳劉蔡楊許鄭謝郭洪邱曾廖賴徐"
GIVEN = "明雅庭恩宇安品宜哲寧書晨欣涵瑩怡鈺妍宥寬"
COMPOUND_SURNAMES = ("歐陽", "司馬", "諸葛", "上官", "司徒", "張簡", "范姜")
DISTRICTS = ("臺北市中山區", "新北市板橋區", "桃園市桃園區", "臺中市西區", "高雄市苓雅區")
ROADS = ("星橋路", "晴帆街", "南羽路", "青亭街", "松映路")


def values_for(index, mixed_names=False):
    suffix = f"{index:06d}"
    first, last = suffix[:3], suffix[3:]
    mobile = f"09{index % 100:02d}-{first}-{last}"
    landline = f"(02)7{first}-{suffix[-4:]}"
    surname = SURNAMES[index % len(SURNAMES)]
    given = GIVEN[(index // len(SURNAMES)) % len(GIVEN)]
    second = GIVEN[(index // len(GIVEN) ** 2) % len(GIVEN)]
    if mixed_names and index % 5 == 0:
        second = ""
    elif mixed_names and index % 5 == 1:
        surname = COMPOUND_SURNAMES[(index // 5) % len(COMPOUND_SURNAMES)]
    return {
        "name": surname + given + second,
        "email": f"synthetic.{suffix}@example.test",
        "mobile": mobile if index % 2 else mobile.replace("-", ""),
        "landline": landline if index % 2 else landline.replace("(02)", "02-"),
        "address": f"{DISTRICTS[index % len(DISTRICTS)]}"
        f"{ROADS[index // 3 % len(ROADS)]}{index + 1}號{index % 9 + 1}樓",
        "ref": f"VG-CASE-{suffix}-Q",
    }


def validate_templates(templates):
    if set(templates) != set(GROUPS):
        raise ValueError("unexpected template groups")
    seen = set()
    for group in GROUPS:
        if not templates[group]:
            raise ValueError(f"empty group: {group}")
        for template in templates[group]:
            counts = Counter(FIELDS.findall(template))
            if template in seen or not counts.keys() <= (KINDS.keys() | {"ref"}):
                raise ValueError(f"duplicate template or unknown field: {template}")
            seen.add(template)
            if group == "negative":
                valid = counts == {"ref": 1}
            elif "ref" in counts:
                valid = False
            elif group == "single":
                valid = list(counts.values()) == [1]
            elif group == "multi":
                valid = len(counts) in (2, 3) and set(counts.values()) == {1}
            else:
                valid = sorted(counts.values()) in ([2], [1, 2])
            if not valid or re.search(r"[{}]", FIELDS.sub("", template)):
                raise ValueError(f"invalid {group} template: {template}")


def expand(template, values, kinds=KINDS):
    chunks = []
    spans = []
    cursor = 0
    offset = 0
    for field in FIELDS.finditer(template):
        literal = template[cursor:field.start()]
        name = field[1]
        value = values[name]
        chunks.extend((literal, value))
        start = offset + len(literal.encode())
        offset = start + len(value.encode())
        if name in kinds:
            spans.append({"kind": kinds[name], "start": start, "end": offset})
        cursor = field.end()
    chunks.append(template[cursor:])
    return "".join(chunks), spans


def generate(templates, variants, mixed_names=False):
    validate_templates(templates)
    seen_text = set()
    offset = 0
    for group in GROUPS:
        for number, template in enumerate(templates[group], start=1):
            template_id = f"{group}-{number:02d}"
            for variant in range(variants):
                text, spans = expand(template, values_for(offset + variant, mixed_names))
                if text in seen_text:
                    raise ValueError(f"duplicate rendered text in {template_id}")
                seen_text.add(text)
                yield {"template": template_id, "group": group, "text": text, "spans": spans}
            offset += variants


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--templates", type=Path, default=Path(__file__).with_name("privacy_eval_templates.json")
    )
    parser.add_argument("--variants", type=int, default=55)
    parser.add_argument(
        "--mixed-names", action="store_true", help="include two- and four-character names"
    )
    args = parser.parse_args()
    if not 1 <= args.variants <= 1000:
        parser.error("--variants must be between 1 and 1000")
    templates = json.loads(args.templates.read_text(encoding="utf-8"))
    for case in generate(templates, args.variants, args.mixed_names):
        print(json.dumps(case, ensure_ascii=False), file=sys.stdout)


if __name__ == "__main__":
    main()
