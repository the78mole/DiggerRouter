<!-- Deutsche Fassung: append ?template=de.md to the address of the new pull request (.github/PULL_REQUEST_TEMPLATE/de.md). -->

## Summary

<!--
Which problem does this pull request solve for the user? One result that can
be reviewed in one piece. "Part of #N" for a partial step, "Closes #N" only
if the issue is completely done with it.

The title becomes the commit message on squash merge and determines the
version: "feat: ...", "fix: ...", "docs: ..." (see CONTRIBUTING.md).
-->

Issue: #

## Approach

<!-- Cause, chosen solution, important alternatives. -->

## Requirements

<!--
UIDs of the implemented or touched requirements, e.g. RK-030, SIG-004.
"None" is fine. For every UID the new STATUS: Implemented (whole statement
fulfilled), Verified (with the name of the test) or still Agreed (with what
is missing). New requirements start with Proposed.
-->

## Screenshot

<!--
Mandatory if the routing result changes: clear pic_programmer, route it anew,
put the picture into docs/ and embed it here.
Also useful for changes to the user interface. Otherwise delete the section.
-->

## Tested

<!-- Commands and results. Name what you could not test with. -->

- [ ] `cargo test --locked`
- [ ] `cargo build --locked` and `pytest tests`
- [ ] `cargo fmt --all -- --check` and `cargo clippy --workspace --locked --all-targets -- -D warnings`
- [ ] Tests of the window (for changes to the user interface)
- [ ] `strictdoc export . --output-dir output` (for changes to the requirements or to `@relation` markers)
- [ ] Tested in KiCad. Version and operating system:

## Checklist

- [ ] The diff only contains the work of this pull request, no build output and no tidying up in passing.
- [ ] The `STATUS` of the affected requirements in `req/sdoc` is updated.
- [ ] Changed requirements have an updated `[DE]` comment, changed documents an updated `_de` version.
- [ ] New code and new tests refer to their requirements with `@relation(UID, scope=...)` (see CONTRIBUTING.md).
- [ ] New behaviour and new error cases have tests.
- [ ] The README is updated if the behaviour changes for users.
- [ ] Changes to the protocol between plugin and core are made on both sides.
- [ ] No code from Freerouting or from other sources whose license does not fit the MIT License.
