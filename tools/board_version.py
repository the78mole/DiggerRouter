#!/usr/bin/env python3
"""Version and release of the board library ``digger-board`` (ARCH-025).

The library has a version of its own, independent of the plugin. It is the
``version`` in ``board/Cargo.toml``, raised by hand in the pull request that
changes the library. A release of the library carries the tag
``digger-board/v<version>``.

    python tools/board_version.py           # version, tag, whether a release is due
    python tools/board_version.py --check   # additionally: was the version raised?

Without options the script prints three lines ``version=``, ``tag=`` and
``release=`` and appends them to the file that ``GITHUB_OUTPUT`` names.
``release`` is ``true`` if no tag exists for the version yet.

``--check`` fails if the version is lower than the newest tag, or if the
source of the library (``board/src``, ``board/Cargo.toml``) differs from the
newest tag while the version is still the same. A tool that pins a tag then
never gets two different states under one version.

@relation(ARCH-025, scope=file)
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

#: Tags of the releases of the library: ``digger-board/v1.2.3``.
TAG_PREFIX = "digger-board/v"
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)")

#: What makes up the library for a tool that includes it. The guide and the
#: tests may change without a new version.
SOURCE_PATHS = ("board/src", "board/Cargo.toml")


def parse(version: str) -> tuple[int, int, int]:
    match = VERSION.fullmatch(version)
    if not match:
        raise SystemExit(f"{version!r} is not a version of the form major.minor.patch.")
    major, minor, patch = (int(part) for part in match.groups())
    return major, minor, patch


def manifest_version(root: Path) -> str:
    """The version in ``board/Cargo.toml``."""
    with open(root / "board" / "Cargo.toml", "rb") as stream:
        version = tomllib.load(stream)["package"]["version"]
    parse(version)
    return version


def git(root: Path, *arguments: str) -> subprocess.CompletedProcess:
    """Starts git without a shell, with fixed arguments."""
    path = shutil.which("git")
    if path is None:
        raise SystemExit("git is not installed or not in PATH.")
    # git with its full path, no shell. The arguments are fixed texts of this
    # script and tags that matched VERSION. Hence the exception for the
    # scanner.
    # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit, python.django.security.injection.command.subprocess-injection
    return subprocess.run(  # nosec B603
        [os.path.abspath(path), *arguments], cwd=root, capture_output=True, text=True, check=False, shell=False
    )


def released_versions(root: Path) -> list[str]:
    """The versions that have a tag, oldest first. Tags that do not name a
    version are skipped."""
    result = git(root, "tag", "--list", f"{TAG_PREFIX}*")
    if result.returncode != 0:
        raise SystemExit(f"git tag failed: {result.stderr.strip()}")
    versions = [tag[len(TAG_PREFIX) :] for tag in result.stdout.split()]
    return sorted((v for v in versions if VERSION.fullmatch(v)), key=parse)


def source_changed_since(root: Path, version: str) -> bool:
    """Does the source of the library differ from the release ``version``?"""
    result = git(root, "diff", "--quiet", f"{TAG_PREFIX}{version}", "HEAD", "--", *SOURCE_PATHS)
    if result.returncode not in (0, 1):
        raise SystemExit(f"git diff failed: {result.stderr.strip()}")
    return result.returncode == 1


def state(root: Path) -> dict[str, str]:
    version = manifest_version(root)
    released = released_versions(root)
    return {
        "version": version,
        "tag": f"{TAG_PREFIX}{version}",
        "release": "false" if version in released else "true",
    }


def check(root: Path) -> None:
    """Fails if the library changed without a new version."""
    version = manifest_version(root)
    released = released_versions(root)
    if not released:
        return
    newest = released[-1]
    if parse(version) < parse(newest):
        raise SystemExit(
            f"board/Cargo.toml names version {version}, but {TAG_PREFIX}{newest} is already released."
        )
    if version == newest and source_changed_since(root, newest):
        raise SystemExit(
            f"The source of digger-board differs from the release {TAG_PREFIX}{newest}, "
            f"but the version is still {version}. Raise \"version\" in board/Cargo.toml "
            "and run \"cargo build\" so that Cargo.lock follows (see board/README.md)."
        )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT, help="root of the repository")
    parser.add_argument("--check", action="store_true", help="fail if the library changed without a new version")
    args = parser.parse_args(argv)
    if args.check:
        check(args.root)
    lines = [f"{key}={value}" for key, value in state(args.root).items()]
    print("\n".join(lines))
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as stream:
            stream.write("\n".join(lines) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
