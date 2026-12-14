#!/usr/bin/env python3
"""Run the lexical, shared-model, case, and Markdown-link ST bank checks."""

import argparse
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote, urlsplit
from ld_xml import verify_ld_xml
from st_common import ROOT, add_common_args, run

BANK = ROOT / "docs/scripts/st"
LINK = re.compile(r"(?<!!)\[[^]]*\]\((<[^>]+>|[^)]+)\)")
HEADING = re.compile(r"^\s{0,3}#{1,6}\s+(.+?)\s*#*\s*$", re.MULTILINE)


def anchors(path):
    seen, names = {}, set()
    for heading in HEADING.findall(path.read_text(encoding="utf-8")):
        plain = re.sub(r"\[([^]]+)\]\([^)]*\)", r"\1", heading)
        plain = re.sub(r"<[^>]+>|[`*_~]", "", plain).lower()
        slug = re.sub(r"[^\w\- ]", "", plain).replace(" ", "-")
        n = seen.get(slug, 0)
        seen[slug] = n + 1
        names.add(f"{slug}-{n}" if n else slug)
    names.update(re.findall(r'<a\s+(?:name|id)=["\']([^"\']+)["\']', path.read_text(encoding="utf-8")))
    return names


def check_markdown_links():
    errors = []
    files = sorted(BANK.rglob("*.md"))
    root = ROOT.resolve()
    for source in files:
        content = source.read_text(encoding="utf-8")
        for match in LINK.finditer(content):
            raw = match.group(1).strip().strip("<>").split()[0]
            parts = urlsplit(raw)
            if parts.scheme or parts.netloc or raw.startswith("//"):
                continue
            if not parts.path and not parts.fragment:
                continue
            target = (source.parent / unquote(parts.path)).resolve() if parts.path else source
            location = content.count("\n", 0, match.start()) + 1
            if not target.is_relative_to(root):
                errors.append(f"{source.relative_to(root)}:{location}: escapes repository: {raw}")
            elif not target.exists():
                errors.append(f"{source.relative_to(root)}:{location}: missing target: {raw}")
            elif parts.fragment and target.suffix.lower() == ".md" and unquote(parts.fragment) not in anchors(target):
                errors.append(f"{source.relative_to(root)}:{location}: missing anchor: {raw}")
    if errors:
        raise ValueError("Broken ST Markdown links:\n" + "\n".join(errors))
    print(f"Markdown: {len(files)} files, zero broken relative links")


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--case", action="append", metavar="ST-NNN")
    args = parser.parse_args()
    cases = sorted(Path(__file__).parent.glob("run_[0-9][0-9][0-9].py"))
    selected = set(args.case or [])
    known = {f"ST-{case.stem[-3:]}" for case in cases}
    if selected - known:
        parser.error(f"Unknown case(s): {', '.join(sorted(selected - known))}")
    cases = [case for case in cases if not selected or f"ST-{case.stem[-3:]}" in selected]
    check_markdown_links()
    print(run([sys.executable, BANK / "oracles/run_lexical.py", "--plc", args.plc,
               "--dendri", args.dendri.resolve()]), end="", flush=True)
    unit = subprocess.run([sys.executable, "-m", "unittest", "discover", "-s",
                           str(BANK / "oracles"), "-p", "test_common.py", "-v"],
                          cwd=ROOT, text=True, capture_output=True, check=True)
    print(unit.stdout + unit.stderr, end="", flush=True)
    forwarded = ["--plc", args.plc, "--cc", args.cc, "--dendri", args.dendri.resolve(),
                 "--stdlib", args.stdlib]
    for flag, value in (("--stdlib-lib", args.stdlib_lib), ("--tc6-schema", args.tc6_schema),
                        ("--drawio-schema", args.drawio_schema)):
        if value:
            forwarded += [flag, value]
    for case in cases:
        case_dir = BANK / f"ST-{case.stem[-3:]}"
        for ladder in sorted((case_dir / "ld").glob("*.ladder")):
            verify_ld_xml(ladder, ladder.with_suffix(".xml"), tc6_schema=args.tc6_schema, compose=args.compose)
        if args.compose:
            run([sys.executable, case, "--compose"])
        print(run([sys.executable, case, *forwarded]), end="", flush=True)
    print(f"LD PLCopen XML: {len(cases)} case(s) verified")
    print(f"ST bank: {len(cases)} case oracle(s) passed")


if __name__ == "__main__":
    main()
