#!/usr/bin/env python3
"""Writes latest.json, the file installed copies of Tidy read to find an update.

Usage: latest-json.py ASSET_DIR TAG OWNER/REPO NOTES_FILE

ASSET_DIR holds the release files, including the `.sig` signature beside each one that can
be installed as an update. Fails if any supported platform is missing, so that a release
cannot silently leave some people without the update.
"""
import datetime
import json
import pathlib
import sys

# File name ending -> the platforms that download it.
PLATFORMS = {
    "-setup.exe": ["windows-x86_64"],
    ".app.tar.gz": ["darwin-x86_64", "darwin-aarch64"],  # one universal build
    ".AppImage": ["linux-x86_64"],
}


def build(assets, tag, repo, notes):
    platforms = {}
    for sig in sorted(assets.glob("*.sig")):
        name = sig.name[: -len(".sig")]
        if not (assets / name).is_file():
            sys.exit(f"{sig.name} has no matching file")
        for ending, keys in PLATFORMS.items():
            if name.endswith(ending):
                for key in keys:
                    if key in platforms:
                        sys.exit(f"two files for {key}")
                    platforms[key] = {
                        "signature": sig.read_text().strip(),
                        "url": f"https://github.com/{repo}/releases/download/{tag}/{name}",
                    }
    missing = sorted({k for keys in PLATFORMS.values() for k in keys} - set(platforms))
    if missing:
        sys.exit(f"no signed update file for: {', '.join(missing)}")
    return {
        "version": tag.removeprefix("v"),
        "notes": notes.strip(),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    assets = pathlib.Path(sys.argv[1])
    notes = pathlib.Path(sys.argv[4]).read_text(encoding="utf-8")
    result = build(assets, sys.argv[2], sys.argv[3], notes)
    (assets / "latest.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
