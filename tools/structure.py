"""Scores what the letter counts do not show: order, paragraphs, kinds of lines, dashes and page numbers.

    alif read PAGES... -o book.json
    python tools/structure.py book.json right.json          compares the two
    python tools/structure.py book.json --write right.json  begins a new list, to be corrected by hand

The list holds the beginning of every line, so it belongs beside the pages and not in this repository.
"""

import difflib
import json
import re
import sys

MARKS = re.compile("[\u064b-\u0652\u0670]")


def lines(page):
    out = []
    for line in page["lines"]:
        text = MARKS.sub("", line["text"])
        sign = re.match(r"[-•ـ=]", text)
        number = "".join(filter(str.isdigit, text)) if line["kind"] == "page_number" else None
        words = " ".join(re.findall(r"\w+", text))[:24]
        if words:
            out.append({"words": words, "kind": line["kind"], "starts": line["starts_paragraph"],
                        "sign": sign[0] if sign else "", "number": number})
    return out


def pair(right, read):
    """For every right line, the read line that is most like it."""
    left, out = list(range(len(read))), []
    for a in right:
        like = lambda k: difflib.SequenceMatcher(None, a["words"], read[k]["words"]).ratio()
        best = max(left, key=like, default=None)
        if best is not None and like(best) > 0.6:
            left.remove(best)
            out.append(best)
        else:
            out.append(None)
    return out


def main():
    pages = [lines(p) for p in json.load(open(sys.argv[1], encoding="utf-8"))["pages"]]
    if sys.argv[2] == "--write":
        json.dump(pages, open(sys.argv[3], "w", encoding="utf-8"), ensure_ascii=False, indent=1)
        return
    all_right = json.load(open(sys.argv[2], encoding="utf-8"))
    names = ["lines", "order", "paragraphs", "kinds", "signs", "numbers"]
    total = {name: [0, 0] for name in names}
    print("page " + "".join(f"{name:>12}" for name in names))
    for n, (right, read) in enumerate(zip(all_right, pages), 1):
        found = pair(right, read)
        both = [(a, read[k]) for a, k in zip(right, found) if k is not None]
        score = {
            "lines": [len(both), len(right)],
            "order": [sum(b == a + 1 for a, b in zip(found, found[1:]) if None not in (a, b)),
                      sum(None not in pair for pair in zip(found, found[1:]))],
            "paragraphs": [sum(a["starts"] == b["starts"] for a, b in both), len(both)],
            "kinds": [sum(a["kind"] == b["kind"] for a, b in both), len(both)],
            "signs": [sum(a["sign"] == b["sign"] for a, b in both if a["sign"] or b["sign"]),
                      sum(bool(a["sign"] or b["sign"]) for a, b in both)],
            "numbers": [sum(any(a["number"] == b["number"] for b in read) for a in right if a["number"]),
                        sum(bool(a["number"]) for a in right)],
        }
        for name in names:
            total[name] = [total[name][0] + score[name][0], total[name][1] + score[name][1]]
        print(f"{n:<5}" + "".join(f"{good:>7}/{of:<4}" for good, of in (score[name] for name in names)))
    print("all  " + "".join(f"{100 * good / max(of, 1):>11.1f}%" for good, of in (total[name] for name in names)))


main()
