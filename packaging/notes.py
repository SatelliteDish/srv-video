#!/usr/bin/env python3
"""Prints what CHANGELOG.md says about a version, for a release's notes.

    notes.py VERSION
"""
import re
import sys
from pathlib import Path

if len(sys.argv) != 2:
    sys.exit(__doc__)
version = sys.argv[1]
plain = version.split("-")[0]
text = (Path(__file__).resolve().parent.parent / "CHANGELOG.md").read_text()
for section in re.split(r"^## ", text, flags=re.M)[1:]:
    heading, _, body = section.partition("\n")
    if not re.search(rf"(?<![\d.]){re.escape(plain)}(?![\d.])", heading):
        continue
    # Fine for a rehearsal.
    if "unreleased" in heading.lower() and version == plain:
        sys.exit(f'CHANGELOG.md still says "{heading}". Change that to the version and date, such as "{plain} (2026-12-31)"')
    print(body.strip())
    break
else:
    sys.exit(f"CHANGELOG.md doesn't have a section for {plain}")
