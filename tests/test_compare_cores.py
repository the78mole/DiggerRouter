"""Tests for the comparison of two cores (tools/compare_cores.py)."""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import compare_cores  # noqa: E402

pytestmark = pytest.mark.skipif(os.name == "nt", reason="needs shell scripts as cores")


def fake_core(path: Path, script: str) -> Path:
    """A core as a shell script: ``$1`` is ``run``, the request comes from standard input."""
    # Like the real core: no answer without the command ``run``.
    guard = '[ "$1" = run ] || { echo "usage: run" >&2; exit 2; }\n'
    path.write_text("#!/bin/sh\n" + guard + script, encoding="utf-8")
    path.chmod(0o755)
    return path


def request(folder: Path, name: str, **fields) -> Path:
    folder.mkdir(exist_ok=True)
    path = folder / name
    path.write_text(json.dumps({"schema": 1, "command": "route", **fields}), encoding="utf-8")
    return path


def test_equal_cores_give_equal_answers(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    same = fake_core(tmp_path / "b", "cat\n")
    requests = [request(tmp_path / "r", f"{i}.json", nets=[str(i)]) for i in range(5)]
    result = compare_cores.compare(echo, same, requests, jobs=3)
    assert (result.same, result.different, result.skipped) == (5, [], [])


def test_difference_in_one_answer_is_named(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    # Answers the request with the net X one character differently.
    other = fake_core(tmp_path / "b", "sed 's/\"X\"/\"Y\"/'\n")
    plain = request(tmp_path / "r", "1.json", nets=["A"])
    hit = request(tmp_path / "r", "2.json", nets=["X"])
    result = compare_cores.compare(echo, other, [plain, hit], jobs=2)
    assert (result.same, result.different) == (1, [hit])


def test_messages_and_exit_code_count(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    plain = fake_core(tmp_path / "a", "cat\n")
    chatty = fake_core(tmp_path / "b", "echo '{\"event\":\"progress\"}'\ncat\n")
    failing = fake_core(tmp_path / "c", "cat\nexit 1\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(plain, chatty, requests).different == requests
    assert compare_cores.compare(plain, failing, requests).different == requests


def test_error_output_counts(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    plain = fake_core(tmp_path / "a", "cat\n")
    warning = fake_core(tmp_path / "b", "echo note >&2\ncat\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(plain, warning, requests).different == requests
    assert compare_cores.compare(warning, warning, requests).different == []


def test_core_is_called_with_the_command_run(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    core = fake_core(tmp_path / "a", "cat\n")
    path = request(tmp_path / "r", "1.json", nets=["A"])
    out, err, code = compare_cores.answer(core, path, None).split(b"\0")
    assert (json.loads(out)["nets"], err, code) == (["A"], b"", b"0")


def test_requests_with_a_time_limit_are_left_out(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    other = fake_core(tmp_path / "b", "echo different\n")
    timed = request(tmp_path / "r", "1.json", options={"time_limit_ms": 5000})
    # A time limit of 0 always ends at once: that does not depend on the clock.
    zero = request(tmp_path / "r", "2.json", options={"time_limit_ms": 0})
    broken = tmp_path / "r" / "3.json"
    broken.write_text("not JSON", encoding="utf-8")
    result = compare_cores.compare(echo, other, [timed, zero, broken])
    assert result.skipped == [timed]
    assert result.different == [zero, broken]


def test_core_that_hangs_counts_as_different(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    stuck = fake_core(tmp_path / "b", "exec sleep 30\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(echo, stuck, requests, timeout=0.5).different == requests
    # If both hang, nothing is compared: that does not count as equal either.
    result = compare_cores.compare(stuck, stuck, requests, timeout=0.5)
    assert (result.same, result.different) == (0, requests)


def test_requests_from_several_folders(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    first = request(tmp_path / "x", "b.json")
    second = request(tmp_path / "y", "a.json")
    (tmp_path / "x" / "note.txt").write_text("", encoding="utf-8")
    assert compare_cores.collect([tmp_path / "x", tmp_path / "y"]) == [first, second]


def test_call_needs_exactly_one_reference(capsys):
    """@relation(ARCH-014, scope=function)"""
    with pytest.raises(SystemExit):
        compare_cores.main([])
    with pytest.raises(SystemExit):
        compare_cores.main(["--base", "main", "--old", "core"])
    assert "exactly one" in capsys.readouterr().err


def test_call_with_finished_cores(tmp_path, capsys):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    other = fake_core(tmp_path / "b", "sed 's/\"X\"/\"Y\"/'\n")
    request(tmp_path / "r", "1.json", nets=["A"])
    common = ["--old", str(echo), "--no-tests", "--requests", str(tmp_path / "r")]
    assert compare_cores.main([*common, "--new", str(echo)]) == 0
    assert "1 of 1 answers equal." in capsys.readouterr().out
    hit = request(tmp_path / "r", "2.json", nets=["X"])
    assert compare_cores.main([*common, "--new", str(other)]) == 1
    out = capsys.readouterr().out
    assert f"DIFFERENT: {hit}" in out and "1 of 2 answers equal." in out
    assert compare_cores.main(["--old", str(echo), "--new", str(echo), "--no-tests"]) == 2


def test_only_cargo_and_git_are_started(tmp_path, monkeypatch):
    """@relation(ARCH-014, scope=function)"""
    assert compare_cores.PROGRAMS == ("cargo", "git")
    with pytest.raises(ValueError):
        compare_cores.program("sh")
    with pytest.raises(ValueError):
        compare_cores.run("rm", ["-rf", str(tmp_path)], tmp_path)
    # The path comes from PATH once and is full.
    fake_core(tmp_path / "git", "cat\n")
    monkeypatch.setenv("PATH", str(tmp_path))
    assert compare_cores.program("git") == str(tmp_path / "git")
    # A link stays as it is: cargo is often one to rustup.
    (tmp_path / "cargo").symlink_to(tmp_path / "git")
    assert compare_cores.program("cargo") == str(tmp_path / "cargo")
    (tmp_path / "cargo").unlink()
    with pytest.raises(SystemExit, match="cargo is not installed"):
        compare_cores.program("cargo")


@pytest.mark.parametrize("ref", ["", "-h", "--upload-pack=touch x", "--output=x", "does-not-exist", "HEAD:README.md"])
def test_revision_for_base_has_to_be_a_commit(ref):
    """@relation(ARCH-014, scope=function)"""
    with pytest.raises(SystemExit, match="not a revision in git"):
        compare_cores.resolve_commit(ref)
    if ref:
        with pytest.raises(SystemExit, match="not a revision in git"):
            compare_cores.main([f"--base={ref}", "--no-tests"])


def test_revision_for_base_becomes_the_commit_id():
    """@relation(ARCH-014, scope=function)"""
    commit = compare_cores.resolve_commit("HEAD")
    assert compare_cores.COMMIT_ID.fullmatch(commit)
    assert compare_cores.resolve_commit(commit) == commit


def test_finished_core_has_to_be_an_executable_file(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    core = fake_core(tmp_path / "a", "cat\n")
    assert compare_cores.core_path(Path(os.path.relpath(core))) == core.resolve()
    plain = tmp_path / "text"
    plain.write_text("not a program", encoding="utf-8")
    for wrong in (tmp_path / "missing", tmp_path, plain):
        with pytest.raises(SystemExit, match="not an executable core"):
            compare_cores.core_path(wrong)
    with pytest.raises(SystemExit, match="not an executable core"):
        compare_cores.main(["--old", str(plain), "--new", str(core), "--no-tests"])


@pytest.mark.parametrize(
    "content",
    ['"text"', "[1, 2]", "null", '{"options": [1]}', '{"options": "x"}', '{"options": {"time_limit_ms": "soon"}}',
     '{"options": {"time_limit_ms": null}}', '{"options": {"time_limit_ms": true}}', "\xff\xfe not text"],
)
def test_unusual_requests_are_compared_not_skipped(tmp_path, content):
    """@relation(ARCH-014, scope=function)"""
    path = tmp_path / "1.json"
    path.write_bytes(content.encode("latin-1"))
    assert not compare_cores.depends_on_clock(path)
    echo = fake_core(tmp_path / "a", "cat\n")
    assert compare_cores.compare(echo, echo, [path]).same == 1


def test_nothing_compared_is_not_a_success(tmp_path, capsys):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    request(tmp_path / "r", "1.json", options={"time_limit_ms": 5000})
    arguments = ["--old", str(echo), "--new", str(echo), "--no-tests", "--requests", str(tmp_path / "r")]
    assert compare_cores.main(arguments) == 2
    captured = capsys.readouterr()
    assert "skipped (time limit)" in captured.out and "No request was compared." in captured.err


def test_reference_is_not_overwritten_by_the_build(tmp_path, monkeypatch, capsys):
    """@relation(ARCH-014, scope=function)"""
    monkeypatch.setattr(compare_cores, "ROOT", tmp_path)
    built = []
    monkeypatch.setattr(compare_cores, "build_core", lambda *arguments: built.append(arguments))
    (tmp_path / "target" / "release").mkdir(parents=True)
    reference = fake_core(tmp_path / "target" / "release" / compare_cores.executable_name(), "cat\n")
    with pytest.raises(SystemExit):
        compare_cores.main(["--old", str(reference), "--no-tests"])
    assert "--old is the core the build writes to" in capsys.readouterr().err
    assert built == []


def test_written_file_replaces_the_old_one_without_following_links(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    target = tmp_path / "board.json"
    target.write_text("old", encoding="utf-8")
    victim = tmp_path / "victim"
    victim.write_text("untouched", encoding="utf-8")
    # The name the temporary file had earlier: a link there is not followed.
    (tmp_path / "board.json.part").symlink_to(victim)
    compare_cores.write_atomically(target, "new")
    assert target.read_text(encoding="utf-8") == "new"
    assert victim.read_text(encoding="utf-8") == "untouched"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["board.json", "board.json.part", "victim"]
