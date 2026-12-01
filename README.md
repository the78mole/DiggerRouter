# DiggerRouter

[![Build](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/the78mole/DiggerRouter?label=release)](https://github.com/the78mole/DiggerRouter/releases/latest)
[![GitHub Pages](https://img.shields.io/github/deployments/the78mole/DiggerRouter/github-pages?label=pages)](https://the78mole.github.io/DiggerRouter/)
[![KiCad PCM](https://img.shields.io/badge/KiCad%20PCM-repository.json-314CB0)](https://the78mole.github.io/DiggerRouter/pcm/repository.json)
[![KiCad](https://img.shields.io/badge/KiCad-9%20%7C%2010-314CB0)](https://www.kicad.org/)
[![License: MIT](https://img.shields.io/github/license/the78mole/DiggerRouter)](LICENSE)
[![Renovate](https://img.shields.io/badge/renovate-enabled-brightgreen.svg)](https://renovatebot.com)
[![Sourcery](https://img.shields.io/badge/Sourcery-Reviews-FF7A00)](https://sourcery.ai)

Ein Plugin für KiCad, das PCB-Routing direkt in KiCad anbietet: für das im
Schaltplan ausgewählte Signal, für eine Auswahl von Signalen oder für alle
Signale.

Das Plugin besteht aus einem Python-Teil, der über die IPC-API von KiCad
(`kicad-python`) mit dem PCB-Editor spricht, und einem Routing-Kern in Rust.

Das Projekt steht am Anfang. Das Plugin lässt sich installieren, routet aber
noch nicht. Die einzige Aktion zeigt die Versionen und prüft, ob der
Routing-Kern auf der Plattform startet.

## Installation in KiCad

DiggerRouter hat ein eigenes Repository für den Plugin-Manager von KiCad:

```text
https://the78mole.github.io/DiggerRouter/pcm/repository.json
```

1. In KiCad den **Plugin- und Inhaltsmanager** öffnen.
2. **Verwalten...** wählen und die Adresse oben als neues Repository
   eintragen.
3. Das Repository "DiggerRouter KiCad repository" in der Auswahlliste wählen.
4. **DiggerRouter** installieren und die Änderungen anwenden.

Der Plugin-Manager meldet danach neue Versionen von selbst. Das Plugin braucht
die IPC-API: In den Einstellungen von KiCad unter **Plugins** die Option
**KiCad-API aktivieren** einschalten. Beim ersten Start legt KiCad eine
Python-Umgebung für das Plugin an und installiert `kicad-python`. Der Knopf in
der Werkzeugleiste des PCB-Editors erscheint erst danach.

Das Paket enthält den Routing-Kern für Linux (x86_64, aarch64), Windows
(x86_64) und macOS (Intel und Apple Silicon). Das Plugin wählt beim Start das
passende Programm.

## Aufbau

| Verzeichnis | Inhalt |
| --- | --- |
| [`plugin`](plugin) | Python-Plugin für die IPC-API, wird im Paket zu `plugins/` |
| [`core`](core) | Routing-Kern in Rust, das Programm `digger-core` |
| [`pcm`](pcm) | Metadaten und Icon für den Plugin-Manager |
| [`tools/build_pcm.py`](tools/build_pcm.py) | Baut Paket, `packages.json` und `repository.json` |
| [`tests`](tests) | Tests für Paketierung und Auswahl des Kerns |
| [`req`](req) | Anforderungen |

## Versionen und Releases

Jeder Push auf `main` ergibt eine neue Version. Der Workflow
[`Build`](.github/workflows/build.yml) berechnet sie mit
[`paulhatch/semantic-version`](https://github.com/PaulHatch/semantic-version)
aus den Commit-Nachrichten seit dem letzten Tag:

| Commit-Nachricht | Wirkung | Beispiel |
| --- | --- | --- |
| enthält `!:` oder `BREAKING CHANGE:` | erste Stelle | 1.4.2 wird 2.0.0 |
| enthält `feat:` oder `feat(bereich):` | mittlere Stelle | 1.4.2 wird 1.5.0 |
| alles andere | letzte Stelle | 1.4.2 wird 1.4.3 |

Der Workflow setzt den Tag `v<version>`, legt ein Release an und veröffentlicht
GitHub Pages neu:

- **Release:** `DiggerRouter-<version>-pcm.zip` (Paket für den Plugin-Manager),
  `pcm-version.json` (Adresse, Größe und SHA-256 des Pakets) und
  `DiggerRouter-Anforderungen-v<version>.html`.
- **GitHub Pages:** die Anforderungen im Wurzelverzeichnis und das
  PCM-Repository unter `/pcm/` (`repository.json`, `packages.json`,
  `resources.zip`). `packages.json` listet die letzten 20 Versionen. Die Liste
  entsteht aus den `pcm-version.json` der Releases.

Bei einem Pull Request baut der Workflow alles und prüft die Dateien gegen die
Schemas von KiCad, veröffentlicht aber nichts. Das Paket hängt als Artefakt
`pcm-paket` am Lauf.

## Lokal bauen

```sh
pip install -r requirements-dev.txt
pytest tests
cargo test

# Kern für die eigene Plattform bauen und paketieren (hier Linux x86_64)
cargo build --release
mkdir -p dist/core/linux-x86_64
cp target/release/digger-core dist/core/linux-x86_64/
python tools/build_pcm.py package --version 0.0.0 --core-dir dist/core --allow-missing-platforms
```

Das ZIP in `dist` lässt sich im Plugin-Manager mit **Aus ZIP-Datei
installieren...** einspielen. Für die Entwicklung ohne Paket zeigt die
Umgebungsvariable `DIGGERROUTER_CORE` auf einen selbst gebauten Kern.

## Anforderungen

Die Anforderungen stehen als StrictDoc-Dokumente in [`req/sdoc`](req/sdoc).
[`req/README.md`](req/README.md) beschreibt den Export und das Ändern im
Browser. Der aktuelle Stand von `main` ist unter
<https://the78mole.github.io/DiggerRouter/> veröffentlicht.

## Lizenz

DiggerRouter steht unter der [MIT-Lizenz](LICENSE). Freerouting steht unter
der GPLv3. Die Anforderungen an den Routing-Kern sind aus dem Verhalten von
Freerouting abgeleitet, Code von Freerouting darf aber nicht in dieses
Repository übernommen werden.
