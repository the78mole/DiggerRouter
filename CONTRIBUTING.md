# Contributing to DiggerRouter

**English** | [Deutsch](CONTRIBUTING_de.md)

Thank you for your interest! Bug reports, feature requests and pull requests
are welcome.

## Before you start

- Read the [requirements](https://the78mole.github.io/DiggerRouter/anforderungen/).
  They describe what DiggerRouter is supposed to do. The field `MILESTONE`
  shows what belongs to the first scope (`Base`), what deliberately comes
  later (`Later`) and what only becomes possible with KiCad 11 (`KiCad 11`).
  Maybe your idea is already planned there.
- For anything beyond a small fix, first open an
  [issue](https://github.com/the78mole/DiggerRouter/issues) or a
  [discussion](https://github.com/the78mole/DiggerRouter/discussions). That
  way we agree on the direction before you invest time.
- Keep every pull request to one result that can be reviewed in one piece.
  Split routing core, user interface, requirements and infrastructure into a
  short series of pull requests if they do not belong together.
- The primary language of the project is English: requirements,
  documentation, commit messages, pull requests and new comments in the code.
  Identifiers in the code are English. The documents also exist in German
  (`*_de.md`), see [Languages](#languages). Issues and pull requests in
  German are fine.

## Languages

- **Documents.** The English file is the reference (`README.md`,
  `CONTRIBUTING.md`, `SECURITY.md`, `req/README.md`). The German version is
  next to it with the suffix `_de`. Both link to each other in their first
  lines. If you change one, change the other in the same pull request. If you
  cannot write German, say so in the pull request and a maintainer adds it.
- **Requirements.** Title, statement, rationale and comments are English.
  Every requirement has one comment that starts with `[DE]` and holds the
  German version: the title in the first line, then the statement, then
  `Begründung:`, `Herkunft:` and `Kommentar:` where they exist. If you change
  the English text, update the `[DE]` comment too.
- **Code.** Comments, docstrings, error messages of the routing core and of
  the tools, and the names and messages in the workflows are English. The
  names of the existing Python tests and some test data (names of nets and
  rules) are German. Leave them as they are unless you touch the code anyway,
  and write new ones in English.
- **Texts of the user interface.** Write the text in English in the code and
  pass it through `tr` from `plugin/diggerrouter/i18n.py`, with values as
  named placeholders: `tr("Routing {count} nets …", count=3)`. Use `N_` for
  texts in constants and `tr` where they are shown. Add the German text to
  `plugin/diggerrouter/locale_de.py` under the English text as its key.
  `tests/test_i18n.py` fails if a translation is missing, is left over or has
  other placeholders. Most older tests compare German texts, so
  `tests/conftest.py` switches the tests to German.

## Branches and pull requests

- Branch off from current `main`, not from a release tag.
- If a pull request builds on another one, name the order and open the
  second one only when the first is merged. Several pull requests that
  contain the same unmerged commits cannot be reviewed individually.
- Pull requests are merged by squash. The title of the pull request thereby
  becomes the commit message on `main`, and the workflow computes the next
  version from it (see
  [Versions and releases](README.md#versions-and-releases)). The title
  therefore follows Conventional Commits, for example
  `feat: exclude layers from routing` or
  `fix(core): prevent a via in a pad of the same net`. `feat:` raises the
  middle digit, `!:` the first, everything else the last.
- Every merge to `main` goes into a release without a further step, and the
  plugin manager of KiCad offers it to the users. If several merges follow
  closely, they can end up in one shared release. `main` therefore always
  has to be usable.
- For a pull request from a fork, leave **Allow edits by maintainers**
  switched on.

## Development environment

You need Rust (stable) and Python 3.

```sh
pip install -r requirements-dev.txt
cargo test
cargo build
pytest tests
```

The Python tests of the protocol start the built core, which is why
`cargo build` comes before `pytest`. The tests of the window need wxPython.
On Linux it comes from the distribution and runs with its Python, here for
Debian, Ubuntu and Mint:

```sh
sudo apt-get install --no-install-recommends python3-wxgtk4.0 python3-pytest xvfb
xvfb-run -a /usr/bin/python3 -m pytest tests/test_signal_window.py
```

The tests in `tests/test_kicad_python.py` check what the plugin hands to the
IPC API. They need kicad-python and are skipped without it:

```sh
pip install "$(grep '^kicad-python==' plugin/requirements.txt)"
pytest tests/test_kicad_python.py
```

For work on the requirements:

```sh
pip install -r req/requirements.txt
strictdoc export . --output-dir output
```

The [README](README.md) describes the layout of the repository, the protocol
between plugin and core and how you build a package for the plugin manager.
For development without a package, the environment variable
`DIGGERROUTER_CORE` points to a self-built core.

## Architecture that changes keep to

- **The routing core does not know KiCad.** It reads a JSON request from
  standard input and answers with JSON. Everything that talks to the IPC API
  belongs in the Python plugin.
- **The core computes in nanometres with exact integer geometry.** No
  floating-point numbers for decisions about clearances or connections.
- **The board model is a library of its own.** [`board`](board) describes the
  board and answers questions about it: data model, geometry, connectivity,
  routing state. It must not depend on the core and holds no routing or
  placement logic. Other tools build on it, so every public part needs a
  description (the build fails without one), and a change to its interface
  is a change for them too. It has a version of its own: a pull request that
  changes `board/src` raises `version` in `board/Cargo.toml` (the workflow
  fails otherwise). See [`board/README.md`](board/README.md).
- **The protocol is an interface.** A change to
  [`core/src/protocol.rs`](core/src/protocol.rs) or
  [`board/src/model.rs`](board/src/model.rs) needs the matching change in the
  plugin and in the tests in the same pull request.
- **Logic without a user interface stays without a user interface.**
  Sorting, filter and texts of the signal list are in `signal_list.py` and
  can be tested without wxPython. The window itself uses wxPython like KiCad.
- **Every action is one undo step in KiCad.**

## Requirements

The requirements are StrictDoc documents in [`req/sdoc`](req/sdoc),
[`req/README.md`](req/README.md) describes structure, export and editing in
the browser.

- Name in the pull request the UIDs of the requirements that it implements
  or touches (for example `RK-030`, `SIG-004`).
- **Maintain the `STATUS` of the affected requirements in the same pull
  request.** Otherwise the
  [statistics](https://the78mole.github.io/DiggerRouter/anforderungen/choice_statistics.html)
  show a state that does not match the code.
  - `Implemented`: after the merge, the code on `main` fulfils the whole
    statement. If only a part is fulfilled, the requirement stays `Agreed`,
    and the pull request names what is missing.
  - `Verified`: an automated test in the repository proves the statement.
    Name the test in the pull request.
  - If a change no longer fulfils a requirement, the status goes back to
    `Agreed`.
- **Link code and tests to the requirements**, with a `@relation` marker of
  StrictDoc in a comment. A UID only in the running text of a comment is not
  enough: only the marker makes the place appear at the requirement in the
  export (row `RELATIONS (File)`) and vice versa.
  - Function, method, test, in Rust also struct, field and variant: in the
    doc comment (`///`) or docstring
    `@relation(RK-030, SIG-004, scope=function)`.
  - Python class: in the docstring `@relation(SIG-015, scope=class)`.
  - Whole file: in the header comment (`//!`) or in the docstring of the
    module `@relation(RTE-040, scope=file)`.
  - Single constant or single attribute in Python: as the last comment line
    before it `# @relation(RK-002, scope=line)`. The line starts with `# `,
    not with `#:`, otherwise StrictDoc does not recognise the marker.
  - `scope=line` only applies to the one line after the marker. If several
    lines belong to it (multi-line value, several constants or methods),
    bracket them with `# @relation(RK-091, scope=range_start)` before and
    `# @relation(RK-091, scope=range_end)` after.
  - Several UIDs are separated by comma and space in one marker. Write out
    ranges such as "RTE-020 to RTE-023".
  - A test refers to the requirement that it proves.
- Behaviour that no requirement covers needs a requirement first. New
  requirements start with the status `Proposed`. If you are unsure which
  document it belongs to, take `06_proposals.sdoc`.
- Do not change the statement of an agreed requirement in passing. Propose
  the new wording in the pull request and give your reasons.
- After changes to the requirements or to the markers, run
  `strictdoc format .` and `strictdoc export . --output-dir output`. The
  export aborts on unknown UIDs, also on those in a `@relation` marker.

## Testing with KiCad

Testing happens mainly with KiCad 10. KiCad 9 should keep working as long as
that costs little additional code.

- In the preferences of KiCad under **Plugins**, switch on the option
  **Enable KiCad API**.
- The demo boards of KiCad are the yardstick, above all `pic_programmer`.
  After routing, the DRC of KiCad must not report a clearance error for the
  new tracks.
- [`tools/compare_connectivity.py`](tools/compare_connectivity.py) compares
  the routing state of the core with a running KiCad instance. Run it when
  you change something in the connectivity check.
- [`tools/compare_cores.py`](tools/compare_cores.py) compares the answers of
  two versions of the core byte by byte, without KiCad:
  `python tools/compare_cores.py --base origin/main`. Run it when you
  restructure the core and the routing result must not change.
- **A pull request that changes the routing result shows a screenshot of the
  newly routed `pic_programmer` in its description.** Clear the board, route
  it anew and put the picture into `docs/`.
- Test data for everything that reads a board should come from real output
  of KiCad. Hand-written test data misses what KiCad actually delivers.

You do not need every operating system and every KiCad version. Name in the
pull request what you tested with and what you could not test.

## Checklist for the pull request

These are the commands that the workflow runs too. If they pass locally, the
workflow should be green:

- `cargo test --locked` passes, including the example in the documentation
  of `digger-board`
- `cargo build --locked` and then `pytest tests` pass
- for changes to the window:
  `xvfb-run -a /usr/bin/python3 -m pytest tests/test_signal_window.py`
- for changes to the requirements or to `@relation` markers:
  `strictdoc export . --output-dir output`

The workflow does not check these yet, they are expected nevertheless:

- `cargo fmt --all -- --check` is clean
- `cargo clippy --workspace --locked --all-targets -- -D warnings` is clean

In addition:

- New behaviour and new error cases have tests.
- The README is updated if the behaviour changes for users, in both
  languages.
- The diff only contains the work of this pull request: no build output
  (`target/`, `dist/`, `output/`), no personal settings, no tidying up in
  passing.
- You do not change the version number by hand. It is created during the
  build.

First pull request from a fork? The workflow may then wait for an approval.
That is a GitHub setting for new contributors and not a mistake of yours.

## License of contributions

DiggerRouter is licensed under the [MIT License](LICENSE), and contributions
are licensed under it as well ("inbound = outbound"). There is no contributor
license agreement (CLA). The copyright of your contribution stays with you.

With a contribution you confirm that you are allowed to submit it under the
MIT License. **Do not take over code from Freerouting** (GPLv3) or from any
other source whose license does not fit the MIT License. The requirements for
the routing core are derived from the behaviour of Freerouting. Rebuilding
the behaviour is fine, translating or copying the code is not.

## Security vulnerabilities

Do not report security vulnerabilities as a public issue, but as described in
[SECURITY.md](SECURITY.md).
