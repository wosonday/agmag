# Phase 3 Task 3

Implemented skill URI validation, catalog-key lookup, canonical path containment checks, and bounded UTF-8 reads with extension-based MIME types. Added the JSON index, metadata-only resource listing, and ordered CSV name resolution.

Added ten tests covering URI forms and traversal, resource text and MIME types, missing resources, metadata, size and UTF-8 limits, Unix symlink escape, directory rejection, and CSV resolution. The test-first run failed on the missing APIs. Windows passed all 24 skills tests. An isolated offline WSL build of the same module and test file passed all 25, including the symlink test.

`cargo fmt` and offline Clippy passed. The sandboxed offline suite passed 843 tests with five process-termination or watchdog tests filtered under the no-kill instruction. Existing LF endings were verified.
