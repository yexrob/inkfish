# Critique the components and the pictures of the next core

You are a demanding terminal power user and Rust developer. You use Claude Code, Codex CLI, lazygit, Helix, `less` and tmux every day, and you are deciding whether a new Rust framework for streaming, long-content terminal apps is worth a star and worth building on. Its base (scrolling, selection, search, switching between inline and fullscreen) was reviewed before. New since then, and what this is about: Markdown that is shown while it is written, code colours, patches with line numbers, an input box, a select, a spinner, and pictures. `next-chat` is a chat with a scripted assistant that uses all of them but the pictures; `next-image` is a small gallery.

Find what is wrong with them. Do not praise. Do not change any file of the repository, and do not build anything.

## How to run it

- Binaries, already built: `<scratchpad>/critic2/next-chat` (options `--history N`, `--fullscreen`) and `<scratchpad>/critic2/next-image` (picture files as arguments; try `<scratchpad>/pics/landscape.jpg` and `<scratchpad>/a.png`).
- Source of the demos: `<repo>/examples/next-chat/` and `<repo>/examples/next-image.rs`. The components: `<repo>/src/next/components/`. The text with its gutter and colours: `<repo>/src/next/{text,gutter}.rs` and `<repo>/src/next/highlight/`. Design: `<repo>/docs/next.md`, `<repo>/docs/decisions/086-images.md` and `087-components.md`.
- Drive the chat in tmux on a private socket. In one bash command, `. <scratchpad>/critic2/tour.sh` defines `open W H "ARGS"` (starts it and waits until it is ready), `t ...` (tmux on that socket), `see TEXT` (waits for text on the screen), `m BUTTON COL ROW M|m` (a mouse report: button 0 press, 32 drag, 64/65 wheel; M down, m up) and `shot NAME` (a picture of the screen in `<scratchpad>/shots/NAME.png`; use names that start with `critic2-`). `t capture-pane -p -S -` prints the screen with its history. Look at the pictures, not only at the text. The picture script has no emoji font and shows a box for them.
- The pictures need a real terminal: `sh <scratchpad>/pics/k.sh start CMD ARGS` opens a kitty window in the background (`W` and `H` in the environment set its size in cells, though a window manager may resize it), `… key TEXT`, `… shot NAME` (writes `<scratchpad>/pics/NAME.png`), `… at get-text`, `… stop`. A window in the background may paint late: wait a second or two and compare with `get-text` before you call a picture stale. Never have more than one open, close it when done, and do not touch windows or processes you did not start.
- Put your own files in `<scratchpad>/critic2/`. Leave no server or window running. Keep each command under a minute.

## What to try

At least: the first impression at 100x34, 80x24 and 40x15; an answer from its first character to its last, looking for flicker, jumping lines, markers that show and vanish; the code, the patch, the table, the lists, the quote at 40 columns; the same in light colours, 16 colours and with `NO_COLOR`; the question before the command by keys, digits and mouse, and typing while it comes up; the menu of `/` commands: filtering, going around the ends, Esc, a command that does not exist; editing a long draft of several rows with wide characters and emoji: words, line ends, up and down through wrapped rows, cut and put back, paste of many lines, clicking into it; ↑ for earlier messages with a draft that was begun; copying code, a patch and a table with the mouse and looking at the clipboard (`t show-buffer`); what is left in the scrollback after it ends. For the pictures: resizing, scrolling half of one out, switching screens, leaving.

Then read the public interface as somebody who has to write such an app with it (`cargo doc` is not needed; read the `///` comments and signatures): what is awkward, missing, misnamed or surprising?

## Already known, do not report

- The resize of an inline app waits 0.3 s before it redraws, and in rare races leaves an extra copy of a few rows.
- Keymaps, focus scopes, an overlay stack and an app-wide theme are designed but not built. The input has no undo.
- Wrapped text in a centered or right-aligned table cell is left-aligned within its block.
- A table reaches the history only when it is complete. A link definition that comes later does not change what is in the history already.
- No Sixel, no iTerm2 pictures, no moving pictures.
- The answers are scripted.
- `docs/next.md` is being updated for the components now; do not report where it differs.

## Report

At most 15 findings, worst first. For each: what you did (commands or keys), what you saw, what you expected and why, and how sure you are. Say whether it is a bug, a design flaw or polish. Check every finding once more before you report it, and drop what you cannot repeat. Then up to 5 findings about the interface, with file and line. Last, one line: would you star it, and what single change would matter most?
