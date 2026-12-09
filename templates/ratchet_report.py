"""Aggregate Blocker class tags across .agents/reviews/*.md for the downward ratchet loop."""

from __future__ import annotations

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import sys


CLASS_RE = re.compile(r"^\s*(?:[-*]\s*)?\*{0,2}class\*{0,2}\s*:\s*`?([a-z0-9-]+)`?", re.I)
SEVERITY_RE = re.compile(r"^\s*(?:[-*]\s*)?\*{0,2}severity\*{0,2}\s*:\s*`?(high|critical)`?", re.I)


def scan_reviews(reviews_dir: Path, threshold: int = 2) -> dict[str, object]:
    if not reviews_dir.is_dir():
        raise FileNotFoundError(f"Reviews directory does not exist: {reviews_dir}")

    counts: dict[str, int] = defaultdict(int)
    high_counts: dict[str, int] = defaultdict(int)
    files_by_class: dict[str, list[str]] = defaultdict(list)

    review_files = sorted(p for p in reviews_dir.glob("*.md") if p.is_file())
    for path in review_files:
        lines = path.read_text(encoding="utf-8").splitlines()
        last_class: str | None = None
        for line in lines:
            c_match = CLASS_RE.match(line)
            if c_match:
                cls = c_match.group(1).lower()
                counts[cls] += 1
                if path.name not in files_by_class[cls]:
                    files_by_class[cls].append(path.name)
                last_class = cls
                continue
            s_match = SEVERITY_RE.match(line)
            if s_match and last_class is not None:
                high_counts[last_class] += 1
            elif not line.strip():
                last_class = None

    classes = []
    for cls in sorted(counts):
        count = counts[cls]
        high = high_counts[cls]
        classes.append(
            {
                "class": cls,
                "count": count,
                "high_severity": high,
                "reviews": files_by_class[cls],
                "pushdown_candidate": count >= threshold or high > 0,
            }
        )

    candidates = [entry for entry in classes if entry["pushdown_candidate"]]
    return {
        "reviews_scanned": len(review_files),
        "threshold": threshold,
        "classes": classes,
        "pushdown_candidates": candidates,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reviews_dir", type=Path, help="Path to .agents/reviews directory.")
    parser.add_argument("--threshold", type=int, default=2, help="Occurrences before proposing pushdown.")
    parser.add_argument("--format", choices=("text", "json"), default="text")
    args = parser.parse_args(argv)

    try:
        report = scan_reviews(args.reviews_dir, threshold=args.threshold)
    except (OSError, UnicodeError) as exc:
        if args.format == "json":
            print(json.dumps({"error": str(exc)}, ensure_ascii=True, indent=2))
        else:
            print(f"Error scanning reviews: {exc}", file=sys.stderr)
        return 2

    if args.format == "json":
        print(json.dumps(report, ensure_ascii=True, indent=2))
    else:
        print(f"Scanned {report['reviews_scanned']} review file(s) (threshold={args.threshold}):")
        for entry in report["classes"]:
            flag = " [PUSHDOWN]" if entry["pushdown_candidate"] else ""
            print(
                f"  - {entry['class']}: count={entry['count']}, "
                f"high={entry['high_severity']}, reviews={','.join(entry['reviews'])}{flag}"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
