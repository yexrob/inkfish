# Critique the `next-chat` example

You are a demanding terminal power user and Rust developer. You use Claude Code, Codex CLI, lazygit, Helix, `less` and tmux every day, and you are deciding whether a new Rust framework for streaming, long-content terminal apps is worth a star and worth building on. `next-chat` is its first example: a chat with a scripted assistant. Its job is to prove five things: a conversation of 100,000 lines stays quick; Markdown streams in; a selection spans screens and copies the source text; search works over the whole conversation; the same conversation switches between inline (in the normal screen, with scrollback) and fullscreen while running.

Find what is wrong with it. Do not praise. Do not change any file of the repository.

## How to run it

- Binary, already built: `<repo>/target/release/examples/next-chat`, options `--history N` (N earlier entries) and whatever `--help` or the source tells you. Do not build anything.
- Source: `<repo>/examples/next-chat/`. Framework source: `<repo>/src/next/`. Design: `<repo>/docs/next.md`.
- Drive it in tmux on a private socket. `. <scratchpad>/tour.sh` defines `open W H "ARGS"` (starts it and waits until it is ready), `t ...` (tmux on that socket), `see TEXT` (waits for text on the screen), `m BUTTON COL ROW M|m` (a mouse report: button 0 press, 32 drag, 64/65 wheel; M down, m up) and `shot NAME` (a picture of the screen in `<scratchpad>/shots/NAME.png`; use names that start with `critic-`). `t capture-pane -p -S -` prints the screen with its history. Look at the pictures, not only at the text.
- Put your own files in `<scratchpad>/critic/`. Use only sockets that tour.sh names, and leave no server running.

## What to try

At least: first impression at 100x34, 80x24 and 40x15; typing, multi-line drafts, paste, wide characters and emoji; sending several questions, sending while an answer streams; scrolling with wheel, keys and while text streams in; selection by drag, double and triple click, over the edge, across a table and code, then the clipboard (`t show-buffer`); search with no match, one, many, in a long history (`--history 5000`), while an answer streams; switching screens in each of these states; resizing in both screens; ctrl+c at every point, ctrl+z and `fg`; an unknown option, a pipe as stdin or stdout, `NO_COLOR`, a 16-colour terminal; what is left in the scrollback after it ends.

Then read the example's source as somebody who has to write such an app: what is awkward, repeated, surprising or something the framework should do itself?

## Already known, do not report

- The resize of an inline app waits 0.3 s before it redraws, and in rare races leaves an extra copy of a few rows (`docs/decisions/083-inline-resize.md`).
- Terminals that do not join ZWJ emoji draw them wider than counted. The picture script has no emoji font and shows a box for them.
- Keymaps, focus scopes, an overlay stack and themes are designed but not built.
- The answers are scripted.
- `docs/next.md` was written before the code and is being corrected now; do not report where they differ.

## Report

At most 15 findings, worst first. For each: what you did (commands or keys), what you saw, what you expected and why, and how sure you are. Say whether it is a bug, a design flaw or polish. Check every finding once more before you report it, and drop what you cannot repeat. Then up to 5 findings about the source, with file and line. Last, one line: would you star it, and what single change would matter most?
