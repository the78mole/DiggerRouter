"""Tests for version and release of the board library (tools/board_version.py)."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import board_version  # noqa: E402


def git(repo: Path, *arguments: str) -> None:
    subprocess.run(["git", *arguments], cwd=repo, check=True, capture_output=True)


def write(repo: Path, version: str, source: str = "pub fn a() {}\n") -> None:
    (repo / "board" / "src").mkdir(parents=True, exist_ok=True)
    (repo / "board" / "Cargo.toml").write_text(
        f'[package]\nname = "digger-board"\nversion = "{version}"\n', encoding="utf-8"
    )
    (repo / "board" / "src" / "lib.rs").write_text(source, encoding="utf-8")


def commit(repo: Path, message: str = "change") -> None:
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    git(tmp_path, "init", "-q")
    git(tmp_path, "config", "user.email", "test@example.invalid")
    git(tmp_path, "config", "user.name", "Test")
    git(tmp_path, "config", "commit.gpgsign", "false")
    write(tmp_path, "0.1.0")
    commit(tmp_path)
    return tmp_path


def test_first_version_is_due_for_release(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    assert board_version.state(repo) == {"version": "0.1.0", "tag": "digger-board/v0.1.0", "release": "true"}
    board_version.check(repo)


def test_released_version_is_not_released_again(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    git(repo, "tag", "digger-board/v0.1.0")
    # A commit that does not touch the library, such as one of the plugin.
    (repo / "plugin.py").write_text("x = 1\n", encoding="utf-8")
    commit(repo)
    assert board_version.state(repo)["release"] == "false"
    board_version.check(repo)


def test_tags_of_the_plugin_do_not_count(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    git(repo, "tag", "v0.1.0")
    git(repo, "tag", "v7.0.0")
    git(repo, "tag", "digger-board/vnext")
    assert board_version.released_versions(repo) == []
    assert board_version.state(repo)["release"] == "true"


def test_changed_source_needs_a_new_version(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    git(repo, "tag", "digger-board/v0.1.0")
    write(repo, "0.1.0", "pub fn b() {}\n")
    commit(repo)
    with pytest.raises(SystemExit, match="Raise"):
        board_version.check(repo)
    write(repo, "0.2.0", "pub fn b() {}\n")
    commit(repo)
    board_version.check(repo)
    assert board_version.state(repo) == {"version": "0.2.0", "tag": "digger-board/v0.2.0", "release": "true"}


def test_guide_and_tests_may_change_without_a_new_version(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    git(repo, "tag", "digger-board/v0.1.0")
    (repo / "board" / "README.md").write_text("guide\n", encoding="utf-8")
    (repo / "board" / "tests").mkdir()
    (repo / "board" / "tests" / "t.rs").write_text("// test\n", encoding="utf-8")
    commit(repo)
    board_version.check(repo)


def test_version_below_the_newest_release_is_an_error(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    git(repo, "tag", "digger-board/v0.1.0")
    git(repo, "tag", "digger-board/v0.10.0")
    git(repo, "tag", "digger-board/v0.9.0")
    assert board_version.released_versions(repo) == ["0.1.0", "0.9.0", "0.10.0"]
    write(repo, "0.9.1")
    commit(repo)
    with pytest.raises(SystemExit, match="already released"):
        board_version.check(repo)


def test_version_that_is_no_version_is_an_error(repo: Path) -> None:
    """@relation(ARCH-025, scope=function)"""
    write(repo, "1.0")
    with pytest.raises(SystemExit, match="major.minor.patch"):
        board_version.state(repo)


def test_main_writes_the_outputs_for_the_workflow(repo: Path, tmp_path: Path, monkeypatch, capsys) -> None:
    """@relation(ARCH-025, scope=function)"""
    output = tmp_path / "out.txt"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    assert board_version.main(["--root", str(repo), "--check"]) == 0
    expected = "version=0.1.0\ntag=digger-board/v0.1.0\nrelease=true\n"
    assert output.read_text(encoding="utf-8") == expected
    assert capsys.readouterr().out == expected


def test_the_repository_itself_passes() -> None:
    """The version in ``board/Cargo.toml`` of this repository is valid.

    @relation(ARCH-025, scope=function)
    """
    assert board_version.VERSION.fullmatch(board_version.manifest_version(ROOT))
