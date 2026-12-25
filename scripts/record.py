#!/usr/bin/env python3
"""Records the chat example for the README, as asciicasts.

    cargo build --release --example chat --features markdown,highlight
    scripts/record.py OUT_DIR [SCENE...]
    agg OUT_DIR/long.cast docs/media/long.gif

A scene is a list of what to type and when, so the recordings can be made again
when the example looks different. agg: https://github.com/asciinema/agg
"""

import codecs
import fcntl
import json
import os
import pty
import select
import struct
import sys
import tempfile
import termios
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CHAT = os.path.join(ROOT, "target/release/examples/chat")
COLUMNS, ROWS = 88, 26
QUESTION = "why does a line of 汉字 wrap too late?"

ENTER, ESC = "\r", "\x1b"
CTRL_D, CTRL_F, CTRL_O = "\x04", "\x06", "\x0f"
CTRL_END = "\x1b[1;5F"
UP = "\x1b[A"
WHEEL_UP = "\x1b[<64;40;10M"

SYNC_ON, SYNC_OFF = "\x1b[?2026h", "\x1b[?2026l"


def typed(text, pause=0.045):
    return [(pause, char) for char in text]


def say(text):
    """Changes the caption, which stays until the next one."""
    return [(0, ("caption", text))]


# Each step: how long to wait, then what to send.
SCENES = {
    # The whole screen, with a long conversation before it.
    "long": (
        [CHAT, "--fullscreen", "--history", "100000"],
        [
            *say("a conversation of 100,000 entries"),
            (1.2, ""),
            *typed(QUESTION),
            (0.4, ENTER),
            (3.4, "2"),
            (2.6, ("caption", "scroll up while it answers: what you read stays put")),
            *[(0.09, WHEEL_UP)] * 9,
            (3.6, ("caption", "ctrl+f searches all of it")),
            (0.2, CTRL_F),
            (0.5, ""),
            *typed("cursor row", 0.07),
            (1.4, UP),
            (0.7, UP),
            (0.7, UP),
            (1.4, ("caption", "esc, and ctrl+end for the latest")),
            (0.1, ESC),
            (0.8, CTRL_END),
            (2.0, ""),
        ],
    ),
    # Below the shell's prompt, with what is finished in the scrollback.
    "inline": (
        ["bash", "--norc", "--noprofile"],
        [
            *say("inline: it starts below your prompt"),
            (0.8, ""),
            *typed("chat", 0.08),
            (0.3, ENTER),
            (1.0, ""),
            *typed(QUESTION),
            (0.4, ENTER),
            (2.6, ("caption", "a command waits for your answer")),
            (0.8, ENTER),
            (0.6, ("caption", "what is finished goes to the terminal's scrollback")),
            (6.0, ("caption", "ctrl+o: the same conversation on the whole screen")),
            (0.2, CTRL_O),
            (0.8, WHEEL_UP),
            *[(0.07, WHEEL_UP)] * 11,
            (1.4, ("caption", "ctrl+o: and back")),
            (0.2, CTRL_O),
            (1.4, ("caption", "after the app has ended, the conversation is still there")),
            (0.2, CTRL_D),
            (2.4, ""),
        ],
    ),
}


class Cast:
    """An asciicast with a line below the app that says what happens."""

    def __init__(self, path):
        self.file = open(path, "w", encoding="utf-8")
        size = {"version": 2, "width": COLUMNS, "height": ROWS + 2}
        self.file.write(json.dumps(size) + "\n")
        self.start = None
        self.caption = ""
        self.held = ""
        self.decode = codecs.getincrementaldecoder("utf-8")().decode
        # The app scrolls only the rows it knows of.
        self.region = f"\x1b[1;{ROWS}r\x1b[H"

    def output(self, data):
        """Takes output, and holds it back until the frame is whole."""
        self.held += self.decode(data)
        if self.held.rfind(SYNC_ON) <= self.held.rfind(SYNC_OFF):
            self.write(self.held)
            self.held = ""

    def say(self, text):
        self.caption = text
        self.write("")

    def write(self, text):
        now = time.monotonic()
        if self.start is None:
            self.start = now
        line = f"\x1b7\x1b[0m\x1b[{ROWS + 2};1H\x1b[2K\x1b[1;35m  ▸ \x1b[0;35m{self.caption}\x1b[0m\x1b8"
        event = [round(now - self.start, 4), "o", self.region + text + line]
        self.region = ""
        self.file.write(json.dumps(event, ensure_ascii=False) + "\n")


def record(command, steps, path):
    with tempfile.TemporaryDirectory() as bin_dir:
        os.symlink(CHAT, os.path.join(bin_dir, "chat"))
        pid, terminal = pty.fork()
        if pid == 0:
            os.environ.update(TERM="xterm-256color", COLORTERM="truecolor", PS1="$ ")
            os.environ["PATH"] = bin_dir + ":" + os.environ["PATH"]
            for name in ("TMUX", "KITTY_WINDOW_ID", "NO_COLOR"):
                os.environ.pop(name, None)
            time.sleep(0.2)  # until the size is set
            os.execvp(command[0], command)
        size = struct.pack("HHHH", ROWS, COLUMNS, 0, 0)
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, size)
        cast = Cast(path)
        read_until(terminal, cast, time.monotonic() + 1.0, stop_early=True)
        due = time.monotonic()
        for pause, action in steps:
            due += pause
            read_until(terminal, cast, due)
            if isinstance(action, tuple):
                cast.say(action[1])
            else:
                os.write(terminal, action.encode())
        os.close(terminal)
        os.waitpid(pid, 0)
        cast.file.close()


def read_until(terminal, cast, due, stop_early=False):
    """Records until `due`, or with `stop_early` until there is something."""
    while (left := due - time.monotonic()) > 0:
        ready, _, _ = select.select([terminal], [], [], left)
        if ready:
            cast.output(os.read(terminal, 65536))
            if stop_early:
                return


def main():
    out, *names = sys.argv[1:]
    os.makedirs(out, exist_ok=True)
    for name in names or SCENES:
        command, steps = SCENES[name]
        record(command, steps, os.path.join(out, name + ".cast"))


if __name__ == "__main__":
    main()
