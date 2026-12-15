# Sicherheit

[English](SECURITY.md) | **Deutsch**

## Unterstützte Versionen

Sicherheitskorrekturen gibt es für die jeweils neueste Version. Der
Plugin-Manager von KiCad bietet sie von selbst an.

## Eine Sicherheitslücke melden

Bitte melde Sicherheitslücken nicht als öffentliches Issue. Nutze die private
Meldung von GitHub: im Repository unter **Security** den Knopf
[**Report a vulnerability**](https://github.com/the78mole/DiggerRouter/security/advisories/new).

Hilfreich sind die Version von DiggerRouter und KiCad, das Betriebssystem und
eine Beschreibung, wie sich das Problem auslösen lässt, am besten mit einer
Beispielplatine.

DiggerRouter ist ein Freizeitprojekt. Eine Antwort kommt so schnell wie
möglich, eine feste Frist gibt es nicht.

## Was dazugehört

DiggerRouter läuft lokal neben KiCad und öffnet keine Netzwerkverbindungen.
Relevant sind vor allem:

- eine präparierte Platine oder Anfrage, die den Routing-Kern `digger-core`
  oder das Plugin zu mehr bringt als zu einem Absturz, etwa zum Ausführen von
  fremdem Code oder zum Schreiben außerhalb der Platine,
- Probleme im Paket für den Plugin-Manager oder in dessen Veröffentlichung
  (PCM-Repository, Releases, Workflow).

Fehler in KiCad selbst oder in `kicad-python` gehören zu den jeweiligen
Projekten.
