I’ll anchor the review to Task(s) 5 and the diff, then trace each documented behavior through the reference implementations and tests.

The review bundle appears release-only: the implementation is represented through `ref/` and the diff; I’m checking whether the release test and documentation accurately mirror those reference implementations.

VERDÍC: FAIL
sha: fcf7f5a04fd3a35a867eb624565b7db41dfe71ea

## Blockers

- `src/tests/cli_test.rs:176-200`: `release_docs_cover_restart_and_provider_deadline` searches for tokens across the entire guide; it never locates or asserts `§12.9`. Renaming or deleting the `§12.9` header is not detected while existing tokens elsewhere remain. It also cannot distinguish guide §12.9 content from unrelated prose.

## Should fix

- Add a guide-section assertion that slices from `### 12.9.` and verifies the complete `§12.9` claims, rather than only looping substring tokens across four documents.

## Nits

- None.

## Could not verify

- CRLF byte encoding of `CHANGELOG.md` and Windows/WSL runtime gates, because the review bundle provides file reads/diff but no shell or execution tools.


## CEO follow-up (2026-12-10)

Blocker fixed in 1d2b04b: the test now slices the CHANGELOG `## [0.11.3]` section and guide `### 12.9. agm 0.11.3`; renaming the heading or moving the content out of the section fails the test (checked by mutation). agy verify-0.11.3: PASS.
