<!-- Deutsche Fassung der Vorlage. Aufruf: an die Adresse des neuen Pull Requests ?template=de.md anhängen. English: ../pull_request_template.md -->

## Zusammenfassung

<!--
Welches Problem löst dieser Pull Request für den Nutzer? Ein Ergebnis, das
sich in einem Stück prüfen lässt. "Teil von #N" für einen Teilschritt,
"Closes #N" nur, wenn das Issue damit ganz erledigt ist.

Der Titel wird beim Squash-Merge zur Commit-Nachricht und bestimmt die
Version: "feat: ...", "fix: ...", "docs: ..." (siehe CONTRIBUTING_de.md).
-->

Issue: #

## Vorgehen

<!-- Ursache, gewählte Lösung, wichtige Alternativen. -->

## Anforderungen

<!--
UIDs der umgesetzten oder berührten Anforderungen, z. B. RK-030, SIG-004.
"Keine" ist in Ordnung. Zu jeder UID der neue STATUS: Implemented (ganze Aussage
erfüllt), Verified (mit Name des Tests) oder weiter Agreed (mit dem,
was fehlt). Neue Anforderungen beginnen mit Proposed.
-->

## Screenshot

<!--
Pflicht, wenn sich das Routing-Ergebnis ändert: pic_programmer leer räumen,
neu routen, Bild nach docs/ legen und hier einbinden.
Sinnvoll auch bei Änderungen an der Oberfläche. Sonst den Abschnitt löschen.
-->

## Geprüft

<!-- Befehle und Ergebnisse. Nenne, womit du nicht prüfen konntest. -->

- [ ] `cargo test --locked`
- [ ] `cargo build --locked` und `pytest tests`
- [ ] `cargo fmt --all -- --check` und `cargo clippy --workspace --locked --all-targets -- -D warnings`
- [ ] Tests des Fensters (bei Änderungen an der Oberfläche)
- [ ] `strictdoc export . --output-dir output` (bei Änderungen an den Anforderungen oder an `@relation`-Markern)
- [ ] In KiCad geprüft. Version und Betriebssystem:

## Checkliste

- [ ] Der Diff enthält nur die Arbeit dieses Pull Requests, keine Build-Ausgaben und kein Aufräumen nebenbei.
- [ ] Der `STATUS` der betroffenen Anforderungen in `req/sdoc` ist nachgezogen.
- [ ] Neuer Code und neue Tests verweisen mit `@relation(UID, scope=...)` auf ihre Anforderungen (siehe CONTRIBUTING_de.md).
- [ ] Neues Verhalten und neue Fehlerfälle haben Tests.
- [ ] Das README ist angepasst, wenn sich das Verhalten für Nutzer ändert, in beiden Sprachen.
- [ ] Änderungen am Protokoll zwischen Plugin und Kern sind auf beiden Seiten nachgezogen.
- [ ] Kein Code aus Freerouting oder aus anderen Quellen, deren Lizenz nicht zur MIT-Lizenz passt.
