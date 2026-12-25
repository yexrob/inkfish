You are a picky reader of terminal-library READMEs: a Rust developer who has seen
hundreds of demo GIFs and closes a page after five seconds if a demo is dull,
unreadable or proves nothing. Judge two recordings meant for the README of
`inkfish`, a Rust framework for terminal apps whose content streams in and grows
long (coding agents, chats, log viewers). Nobody has told you what is good or bad
about them, and I want to know what you see, not what I might like to hear.

Material (read-only; do not edit, publish or commit anything):

- `<scratchpad>/rec/long.gif` and its frames, two per second, in
  `<scratchpad>/rec/frames-long/NNN.png`. It should show that a very long
  conversation stays usable while an answer is still being written.
- `<scratchpad>/rec/inline.gif` and its frames in
  `<scratchpad>/rec/frames-inline/NNN.png`. It should show that the app lives in
  the normal terminal, below the prompt, and leaves its conversation there.
- `<repo>/README.md`, for the claims they have to support. They would go in after
  the first paragraphs, shown at about 830 pixels wide, playing in a loop
  without sound.
- `<repo>/scripts/record.py`, which holds the scenes: what is typed and when.
  The purple line at the bottom is a caption the script adds; it is not part of
  the app. The rest is the real output of `examples/chat`.

Look at the frames in order, not just a few of them (you may tile several into
one contact sheet with ffmpeg, writing only below `<scratchpad>/critic/`). Then
answer:

1. After one loop, without the README, what would you say each recording has
   shown? Does it prove its claim, or does one have to take its word for it?
2. What is the worst thing in each: a moment that is confusing, too fast to
   read, dead time, a jump, ugly or broken drawing, a caption that is late,
   wrong or badly put? Give the frame number.
3. Does anything in them look like a bug of the library, whether or not it is
   one? Say what you see and where.
4. Are both needed? If only one could be at the top, which, and why?
5. The three changes that would help most, in order. Each must be possible by
   changing the scenes in `record.py` or the scripted content in
   `examples/chat/script.rs`.

Be concrete and brief: at most 500 words. Say what you could not judge.
