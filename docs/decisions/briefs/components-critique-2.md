# Critique the components, second round

You are a demanding terminal power user and Rust developer. You use Claude Code, Codex CLI, lazygit, Helix, `less` and tmux every day, and you are deciding whether a new Rust framework for streaming, long-content terminal apps is worth a star and worth building on. `chat` is a chat with a scripted assistant that shows Markdown while it is written, code colours, patches with line numbers, an input box, a select and a spinner. `pictures` is a small gallery.

A first round found problems, and they were worked on. You are the last reader before the release. Judge what is there with fresh eyes; you are not told what was found before, so that it does not steer you.

Find what is wrong. Do not praise. Do not change any file of the repository, and do not build or run anything with cargo: other work goes on in it.

## How to run it

- Binaries, already built: `<scratchpad>/round2/chat` (options `--history N`, `--fullscreen`) and `<scratchpad>/round2/pictures` (picture files as arguments; try `<scratchpad>/pics/landscape.jpg` and `<scratchpad>/a.png`).
- Source of the demos: `<repo>/examples/chat/` and `<repo>/examples/pictures.rs`. The components: `<repo>/src/components/`. The text with its gutter and colours: `<repo>/src/{text,gutter}.rs` and `<repo>/src/highlight/`. Design: `<repo>/docs/design.md`.
- Drive the chat in tmux on a private socket. In one bash command, `. <scratchpad>/round2/tour.sh` defines `open W H "ARGS"` (starts it and waits until it is ready), `t ...` (tmux on that socket), `see TEXT` (waits for text on the screen), `m BUTTON COL ROW M|m` (a mouse report: button 0 press, 32 drag, 64/65 wheel; M down, m up) and `shot NAME` (a picture of the screen in `<scratchpad>/shots/NAME.png`; use names that start with `round2-`). `t capture-pane -p -S -` prints the screen with its history. Look at the pictures, not only at the text. The picture script has no emoji font and shows a box for them.
- A real terminal: `bash <scratchpad>/pics/k.sh start CMD ARGS` opens a kitty window in the background (`W` and `H` in the environment set its size in cells, though a window manager may resize it), `… key TEXT`, `… shot NAME` (writes `<scratchpad>/pics/NAME.png`), `… at get-text`, `… stop`. A window in the background may paint late: wait a second or two and compare with `get-text` before you call a picture stale. Never have more than one open, close it when done, and do not touch windows or processes you did not start.
- Put your own files in `<scratchpad>/round2/`. Leave no server or window running. Keep each command under a minute.

## What to try

At least: the first impression at 100x34, 80x24 and 40x15; an answer from its first character to its last, looking for flicker, jumping lines, markers that show and vanish; the code, the patch, the table, the lists, the quote at 40 columns; the same in light colours, 16 colours and with `NO_COLOR`; the question before the command by keys, digits and mouse, and typing while it comes up; the menu of `/` commands: filtering, Tab, going around the ends, Esc, a command that does not exist; Ctrl+C with a draft, during an answer, and with neither; editing a long draft of several rows with wide characters and emoji: words, line ends, up and down through wrapped rows, cut and put back, paste of many lines, clicking into it, more rows than fit; ↑ for earlier messages with a draft that was begun; copying code, a patch (added lines, removed lines, both) and a table with the mouse and looking at the clipboard (`t show-buffer`); what is left in the scrollback after it ends. For the pictures: resizing, scrolling half of one out, switching screens, leaving.

Then read the public interface as somebody who has to write such an app with it (read the `///` comments and signatures): what is awkward, missing, misnamed or surprising?

## Already known, do not report

- What `docs/design.md` lists under 「已知限制」, and what it says is not built yet (「还没有」).
- The resize of an inline app waits 0.3 s before it redraws, and in rare races leaves an extra copy of a few rows.
- `README.md` and `Cargo.toml` still describe the old library; they are being rewritten. The crate gets another name.
- The answers are scripted.

## Report

At most 12 findings, worst first. For each: what you did (commands or keys), what you saw, what you expected and why, and how sure you are. Say whether it is a bug, a design flaw or polish. Check every finding once more before you report it, and drop what you cannot repeat. Then up to 5 findings about the interface, with file and line. Last, one line: would you star it, and what single change would matter most?
