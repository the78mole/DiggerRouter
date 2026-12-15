# Requirements

**English** | [Deutsch](README_de.md)

The requirements for DiggerRouter are [StrictDoc](https://github.com/the78mole/strictdoc)
documents in `req/sdoc`.

| File | Content | UIDs |
| --- | --- | --- |
| `01_user_requirements.sdoc` | What the user wants to achieve | `UR-` |
| `02_architecture.sdoc` | Structure of the plugin, supported KiCad versions | `ARCH-` |
| `03_pcb_editor.sdoc` | Buttons in the PCB editor | `PCB-` |
| `04_signal_list.sdoc` | Signal list window | `SIG-` |
| `05_routing.sdoc` | Routing, ripping up, connection state, layers, intervention level, undo and cancel | `RTE-` |
| `06_proposals.sdoc` | Proposals without a topic document, not confirmed yet (currently empty) | `VOR-` |
| `07_routing_core.sdoc` | Behaviour of the routing core in detail, derived from Freerouting | `RK-` |
| `09_deployment.sdoc` | Package and repository for the plugin manager, project site on GitHub Pages | `BER-` |
| `grammar.sgra` | Shared grammar of all documents | |

The UID prefixes come from the German names of the documents (`VOR-` for
"Vorschläge", `RK-` for "Routing-Kern", `BER-` for "Bereitstellung"). They
stay as they are, because code and tests refer to them.

Every system requirement refers with a `Parent` relation to the user
requirement it follows from.

The field `STATUS` shows the state of a requirement: `Proposed`, `Agreed`,
`Implemented` or `Verified`. `Implemented` means that the code on `main`
fulfils the whole statement, `Verified` that an automated test proves it.
Every pull request updates the status of the requirements it affects (see
[CONTRIBUTING.md](../CONTRIBUTING.md#requirements)). The field `MILESTONE`
has the value `Base` if a requirement belongs to the first scope, and `Later`
if it deliberately comes later. `KiCad 11` marks requirements that need an
interface that only exists from KiCad 11 on. Every requirement carries the
value explicitly so that the choice statistics count it. The field `ORIGIN`
names the source from which a requirement is derived. A confirmed proposal
from `06_proposals.sdoc` moves into the document of its topic with a new UID.

## Languages

English is the primary language of the requirements. Every requirement keeps
its German version in a `COMMENT` that starts with `[DE]`: the title in the
first line, then the statement, then `Begründung:` (rationale), `Herkunft:`
(origin) and `Kommentar:` (comment) where they exist. Text nodes keep their
German version the same way. Other comments, for example notes that start
with `[Claude]` or review notes, are separate `COMMENT` fields in English.

If you change the English text of a requirement, update its `[DE]` comment in
the same pull request.

## Generating HTML

StrictDoc comes from the fork `the78mole/strictdoc`. `req/requirements.txt`
pins the commit of the branch `integration/all-features`. The branch combines
`STATIC_EDITING`, the single-file export and `CHOICE_STATISTICS_SCREEN`. The
commands run in the root directory of the repository. The configuration
`strictdoc_config.py` is located there.

```sh
pip install -r req/requirements.txt
strictdoc export . --output-dir output
```

After that the export is in `output/html/index.html`.

## Publication

The workflow `Build` publishes the export in two places:

- **GitHub Pages:** every push to `main` publishes the HTML export at
  <https://the78mole.github.io/DiggerRouter/anforderungen/>. The
  [overview page](https://the78mole.github.io/DiggerRouter/) in front of it
  shows the state of implementation and the share of requirements with a
  reference in the code.
- **Release:** every push to `main` results in a release. It gets the file
  `DiggerRouter-Anforderungen-<tag>.html`. It contains the whole export in
  one file. It loads Mermaid, MathJax and PlantUML from the CDN.

For a pull request the export is attached to the run as the artifact
`anforderungen-html`.

The file for a release is created locally like this:

```sh
strictdoc export . --output-dir output --formats html-single --html-single-libraries cdn
```

After that it is in `output/html-single/DiggerRouter.html`.

## Editing requirements in the browser

The feature `STATIC_EDITING` is switched on. Readers of the HTML export edit
requirements directly in the browser, without a server:

1. Click the edit button of a node in the document, change fields and save.
2. Enter your name at the bottom right and choose "Export changes as JSON".
3. Upload the JSON file on GitHub into the folder `changes/` ("Add file",
   "Upload files") and create a new branch `changes/<name>` while doing so.

The workflow `StrictDoc` applies the file to the SDoc files, deletes it from
the branch and opens a pull request. The pull request names the result per
node. On a conflict the affected node stays unchanged. The workflow `Build`
does not start for this pull request by itself. It can be started for the
branch under "Actions", "Build", "Run workflow".

The workflow needs the setting "Allow GitHub Actions to create and approve
pull requests" under "Settings", "Actions", "General".

Locally it works like this:

```sh
strictdoc apply-changes . strictdoc-changes-<name>-<time>.json --dry-run
strictdoc apply-changes . strictdoc-changes-<name>-<time>.json
```

All nodes have a MID in the source file and can therefore be edited. New
nodes get their MID with `strictdoc format .`.

The documents do not use `[DOCUMENT_FROM_FILE]`. The static editor cannot
edit nodes from included documents.

## Creating a new requirement

1. Write the requirement with the next free UID into the matching document,
   in English, with a `[DE]` comment for the German version.
2. Run `strictdoc format .`. The command adds the MID.
3. Run `strictdoc export . --output-dir output`. The command aborts on
   unknown UIDs in relations and links.
