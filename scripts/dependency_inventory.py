#!/usr/bin/env python3
"""Report the licenses of every dependency in `Cargo.lock`.

FamCore has no chosen project license yet (see ADR-011 in the specification's backlog).
This script makes no licensing decision: it only reports what each dependency declares,
so the owner can review obligations before choosing one.

Usage:
    scripts/dependency_inventory.py                 # Markdown to stdout
    scripts/dependency_inventory.py > report.md
"""

from __future__ import annotations

import json
import subprocess
import sys
from collections import defaultdict


def metadata() -> dict:
    """Read cargo metadata without touching the network or writing build output."""
    out = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--all-features"],
        text=True,
    )
    return json.loads(out)


def main() -> int:
    data = metadata()
    workspace_names = set(data["workspace_members"])
    registry = sorted(
        (p for p in data["packages"] if p.get("source")),
        key=lambda p: (p["name"].lower(), p["version"]),
    )

    by_license: dict[str, list[str]] = defaultdict(list)
    for package in registry:
        expression = package.get("license") or "NO LICENSE DECLARED"
        by_license[expression].append(f"{package['name']} {package['version']}")

    print("# Dependency license inventory")
    print()
    print("Generated from `Cargo.lock` and `cargo metadata --locked --format-version 1`.")
    print("This is a factual report, not a license decision for FamCore itself.")
    print()
    print(f"- Registry packages: {len(registry)}")
    print(f"- Workspace packages: {len(workspace_names)}")
    print()
    print("## License expressions")
    print()
    print("| License expression | Packages |")
    print("|---|---:|")
    for expression, names in sorted(by_license.items(), key=lambda kv: -len(kv[1])):
        print(f"| `{expression}` | {len(names)} |")
    print()
    print("## Packages")
    print()
    print("| Package | Version | License | Repository |")
    print("|---|---|---|---|")
    for package in registry:
        license_text = package.get("license") or "NO LICENSE DECLARED"
        repo = package.get("repository") or ""
        print(f"| {package['name']} | {package['version']} | {license_text} | {repo} |")

    missing = [p for p in registry if not p.get("license") and not p.get("license_file")]
    if missing:
        print()
        print("## Packages without declared license")
        print()
        for package in missing:
            print(f"- {package['name']} {package['version']}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
