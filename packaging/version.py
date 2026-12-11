#!/usr/bin/env python3
"""The version of everything, which is written in several places and has to be the same in them all.

    version.py              says what it is, or which files disagree
    version.py 0.2.0        sets it everywhere
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = ROOT / "Cargo.toml"
PACKAGES = sorted((ROOT / "packages").glob("*/package.json")) + [ROOT / "apps/mobile/package.json"]
APP = ROOT / "apps/mobile/app.json"
# What the workspace says about itself, and about its own crates.
IN_CARGO = re.compile(r'^(version = |srv-[a-z]+ = \{ path = "[^"]+", version = )"([^"]+)"', re.M)
IN_JSON = re.compile(r'^(\s*"version": )"([^"]+)"', re.M)
VERSION = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?")


def plain(version):
    """App stores only take numbers."""
    return version.split("-")[0]


def versions():
    for match in IN_CARGO.finditer(CARGO.read_text()):
        yield f"Cargo.toml ({match[1].split(' = ')[0]})", match[2]
    for path in PACKAGES:
        yield str(path.relative_to(ROOT)), json.loads(path.read_text())["version"]


def check():
    found = dict(versions())
    version = found["Cargo.toml (version)"]
    wrong = {where: v for where, v in found.items() if v != version}
    app = json.loads(APP.read_text())["expo"]["version"]
    if app != plain(version):
        wrong[str(APP.relative_to(ROOT))] = app
    if wrong:
        sys.exit(f"Cargo.toml says {version}, but:\n" + "\n".join(f"  {where} says {v}" for where, v in wrong.items()) + f"\nFix it with: packaging/version.py {version}")
    print(version)


def change(path, pattern, version, count=0):
    path.write_text(pattern.sub(lambda m: f'{m[1]}"{version}"', path.read_text(), count=count))


def main():
    if len(sys.argv) == 1:
        return check()
    version = sys.argv[1]
    if len(sys.argv) > 2 or not VERSION.fullmatch(version):
        sys.exit(__doc__)
    change(CARGO, IN_CARGO, version)
    for path in PACKAGES:
        change(path, IN_JSON, version, count=1)
    change(APP, IN_JSON, plain(version), count=1)
    # Only this workspace's own crates, and not their dependencies.
    subprocess.run(["cargo", "update", "--workspace", "--offline", "--quiet"], cwd=ROOT, check=True)
    check()


main()
