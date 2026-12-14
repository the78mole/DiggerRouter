"""Tests für den Vergleich zweier Kerne (tools/compare_cores.py)."""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import compare_cores  # noqa: E402

pytestmark = pytest.mark.skipif(os.name == "nt", reason="braucht Shell-Skripte als Kerne")


def fake_core(path: Path, script: str) -> Path:
    """Ein Kern als Shell-Skript: ``$1`` ist ``run``, die Anfrage kommt von der Standardeingabe."""
    # Wie der echte Kern: ohne das Kommando ``run`` keine Antwort.
    guard = '[ "$1" = run ] || { echo "Aufruf: run" >&2; exit 2; }\n'
    path.write_text("#!/bin/sh\n" + guard + script, encoding="utf-8")
    path.chmod(0o755)
    return path


def request(folder: Path, name: str, **fields) -> Path:
    folder.mkdir(exist_ok=True)
    path = folder / name
    path.write_text(json.dumps({"schema": 1, "command": "route", **fields}), encoding="utf-8")
    return path


def test_gleiche_kerne_gleiche_antworten(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    same = fake_core(tmp_path / "b", "cat\n")
    requests = [request(tmp_path / "r", f"{i}.json", nets=[str(i)]) for i in range(5)]
    result = compare_cores.compare(echo, same, requests, jobs=3)
    assert (result.same, result.different, result.skipped) == (5, [], [])


def test_unterschied_in_einer_antwort_wird_genannt(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    # Antwortet auf die Anfrage mit dem Netz X ein Zeichen anders.
    other = fake_core(tmp_path / "b", "sed 's/\"X\"/\"Y\"/'\n")
    plain = request(tmp_path / "r", "1.json", nets=["A"])
    hit = request(tmp_path / "r", "2.json", nets=["X"])
    result = compare_cores.compare(echo, other, [plain, hit], jobs=2)
    assert (result.same, result.different) == (1, [hit])


def test_meldungen_und_rueckgabewert_zaehlen_mit(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    plain = fake_core(tmp_path / "a", "cat\n")
    chatty = fake_core(tmp_path / "b", "echo '{\"event\":\"progress\"}'\ncat\n")
    failing = fake_core(tmp_path / "c", "cat\nexit 1\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(plain, chatty, requests).different == requests
    assert compare_cores.compare(plain, failing, requests).different == requests


def test_fehlerausgabe_zaehlt_mit(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    plain = fake_core(tmp_path / "a", "cat\n")
    warning = fake_core(tmp_path / "b", "echo Hinweis >&2\ncat\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(plain, warning, requests).different == requests
    assert compare_cores.compare(warning, warning, requests).different == []


def test_kern_ohne_das_kommando_run_antwortet_nicht(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    core = fake_core(tmp_path / "a", "cat\n")
    path = request(tmp_path / "r", "1.json", nets=["A"])
    out, err, code = compare_cores.answer(core, path, None).split(b"\0")
    assert (json.loads(out)["nets"], err, code) == (["A"], b"", b"0")


def test_anfragen_mit_zeitlimit_bleiben_aussen_vor(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    other = fake_core(tmp_path / "b", "echo anders\n")
    timed = request(tmp_path / "r", "1.json", options={"time_limit_ms": 5000})
    # Ein Zeitlimit von 0 endet immer sofort: Das hängt nicht von der Uhr ab.
    zero = request(tmp_path / "r", "2.json", options={"time_limit_ms": 0})
    broken = tmp_path / "r" / "3.json"
    broken.write_text("kein JSON", encoding="utf-8")
    result = compare_cores.compare(echo, other, [timed, zero, broken])
    assert result.skipped == [timed]
    assert result.different == [zero, broken]


def test_kern_der_haengt_gilt_als_unterschied(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    stuck = fake_core(tmp_path / "b", "exec sleep 30\n")
    requests = [request(tmp_path / "r", "1.json", nets=["A"])]
    assert compare_cores.compare(echo, stuck, requests, timeout=0.5).different == requests
    # Hängen beide, ist nichts verglichen: Auch das gilt nicht als gleich.
    result = compare_cores.compare(stuck, stuck, requests, timeout=0.5)
    assert (result.same, result.different) == (0, requests)


def test_anfragen_aus_mehreren_ordnern(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    first = request(tmp_path / "x", "b.json")
    second = request(tmp_path / "y", "a.json")
    (tmp_path / "x" / "notiz.txt").write_text("", encoding="utf-8")
    assert compare_cores.collect([tmp_path / "x", tmp_path / "y"]) == [first, second]


def test_aufruf_braucht_genau_einen_vergleich(capsys):
    """@relation(ARCH-014, scope=function)"""
    with pytest.raises(SystemExit):
        compare_cores.main([])
    with pytest.raises(SystemExit):
        compare_cores.main(["--base", "main", "--old", "kern"])
    assert "genau eines" in capsys.readouterr().err


def test_aufruf_mit_fertigen_kernen(tmp_path, capsys):
    """@relation(ARCH-014, scope=function)"""
    echo = fake_core(tmp_path / "a", "cat\n")
    other = fake_core(tmp_path / "b", "sed 's/\"X\"/\"Y\"/'\n")
    request(tmp_path / "r", "1.json", nets=["A"])
    common = ["--old", str(echo), "--no-tests", "--requests", str(tmp_path / "r")]
    assert compare_cores.main([*common, "--new", str(echo)]) == 0
    assert "1 von 1 Antworten gleich." in capsys.readouterr().out
    hit = request(tmp_path / "r", "2.json", nets=["X"])
    assert compare_cores.main([*common, "--new", str(other)]) == 1
    out = capsys.readouterr().out
    assert f"UNTERSCHIED: {hit}" in out and "1 von 2 Antworten gleich." in out
    assert compare_cores.main(["--old", str(echo), "--new", str(echo), "--no-tests"]) == 2


def test_nur_cargo_und_git_werden_gestartet(tmp_path, monkeypatch):
    """@relation(ARCH-014, scope=function)"""
    assert compare_cores.PROGRAMS == ("cargo", "git")
    with pytest.raises(ValueError):
        compare_cores.program("sh")
    with pytest.raises(ValueError):
        compare_cores.run("rm", ["-rf", str(tmp_path)], tmp_path)
    # Der Pfad kommt einmal aus PATH und ist dann fest und vollständig.
    fake_core(tmp_path / "git", "cat\n")
    monkeypatch.setenv("PATH", str(tmp_path))
    assert compare_cores.program("git") == str(tmp_path / "git")
    # Eine Verknüpfung bleibt stehen: cargo ist oft eine auf rustup.
    (tmp_path / "cargo").symlink_to(tmp_path / "git")
    assert compare_cores.program("cargo") == str(tmp_path / "cargo")
    (tmp_path / "cargo").unlink()
    with pytest.raises(SystemExit, match="cargo ist nicht installiert"):
        compare_cores.program("cargo")


@pytest.mark.parametrize("ref", ["", "-h", "--upload-pack=touch x", "--output=x", "gibt-es-nicht", "HEAD:README.md"])
def test_stand_fuer_base_muss_ein_commit_sein(ref):
    """@relation(ARCH-014, scope=function)"""
    with pytest.raises(SystemExit, match="kein Stand in git"):
        compare_cores.resolve_commit(ref)
    if ref:
        with pytest.raises(SystemExit, match="kein Stand in git"):
            compare_cores.main([f"--base={ref}", "--no-tests"])


def test_stand_fuer_base_wird_zur_id_des_commits():
    """@relation(ARCH-014, scope=function)"""
    commit = compare_cores.resolve_commit("HEAD")
    assert compare_cores.COMMIT_ID.fullmatch(commit)
    assert compare_cores.resolve_commit(commit) == commit


def test_fertiger_kern_muss_eine_ausfuehrbare_datei_sein(tmp_path):
    """@relation(ARCH-014, scope=function)"""
    core = fake_core(tmp_path / "a", "cat\n")
    assert compare_cores.core_path(Path(os.path.relpath(core))) == core.resolve()
    plain = tmp_path / "text"
    plain.write_text("kein Programm", encoding="utf-8")
    for wrong in (tmp_path / "fehlt", tmp_path, plain):
        with pytest.raises(SystemExit, match="kein ausführbarer Kern"):
            compare_cores.core_path(wrong)
    with pytest.raises(SystemExit, match="kein ausführbarer Kern"):
        compare_cores.main(["--old", str(plain), "--new", str(core), "--no-tests"])
