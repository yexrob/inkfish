You are fixing one text-wrapping defect in the Rust library ink-rs (a port of Ink), in its local checkout <repo> (branch main, version 0.1.7). Work in that directory. The library's owner, asked whether the defects found in their libraries should be fixed, answered 「一直推进 直到你觉得可以了。 遇到不合理的地方直接改」 on 2026-11-29; the request comes from Claude, the main agent of the bingo project that uses ink-rs.

Read first, and follow them exactly: CLAUDE.md, AGENTS.md, docs/decisions/README.md (rule 4: before writing code, add a record to docs/decisions/ in the format of that README, next number after 076, state 实施中, and copy THIS brief verbatim into docs/decisions/briefs/ with local paths replaced by <repo>, <scratchpad>, ~; fill in the record's 结果 and 提交 when the work lands). Records are written in Chinese like the existing ones.

The defect: with `TextWrap::Wrap`, when a row is filled exactly to the box width and the next word moves to a new row, the space that separated the two words is written at the start of the new row. Seen in bingo's TUI:

```
README.md has not been read in this session; Read it
 before changing it
```
(a box 52 columns wide; the first row is exactly 52 columns) and

```
Final paragraph: https://example.com/a/bare/url and a very long line that keeps going and going
 so that it wraps at the right edge of the terminal and we can check alignment of the
continuation with the bullet.
```
(a box 95 columns wide). Rows that are not exactly full break without the leading space. The suspect is `wrap_line` in src/text/wrap.rs.

What to do:
1. Reproduce it with a test in the library (a text whose first row is exactly the width).
2. Find the cause. Ink calls wrap-ansi with `{trim: false, hard: true}`, and wrap-ansi with `trim: false` starts a new row before adding the separating space when the row is full — so this may be Ink's own behaviour that the port reproduces faithfully. Establish which it is (read the port's source and its notes in docs/, e.g. docs/ink-tests.md and docs/design.md; the Ink sources may be referenced there) and write the finding in the record.
3. Fix: a break between two words consumes the one space that separated them; the continuation row starts with the word. Keep everything else as it is: leading spaces of the text's own first row, runs of several spaces inside a row, spaces after a hard newline, hard-wrapped long words, the `Truncate*` modes, styled spans (the space may sit in its own styled span) and wide characters. If this departs from Ink's behaviour, say so plainly in the record (背景/决策/备选与取舍) and wherever the repo lists its departures from Ink, and keep the change in one commit that is easy to revert.
4. Tests: the exact-fit case, a row one column short of full, two spaces at the break, a styled space at the break, CJK/wide text at the break. No test-only code paths in the library (CLAUDE.md rule 2). No unsafe.
5. Run the repo's own checks as its docs/scripts define them (at least cargo fmt --check, cargo clippy --all-targets -- -D warnings, cargo test --all-targets, for the feature sets the repo's scripts use) and report the exit codes. Put any temporary files in <scratchpad> (prefix ink-), not /tmp.

Rules for commits: small Conventional Commits on the local main branch, staging your own files by path (other agents may share the tree). Do NOT push, do NOT publish to crates.io, do NOT bump the version or write a release record — releasing is the owner's decision. Do not touch other repositories.

Report: the cause (port bug or Ink behaviour), the fix, the commits (hashes and messages), the checks' results, the record's file name, and anything you decided differently from this brief with the reason.
