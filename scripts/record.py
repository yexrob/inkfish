#!/usr/bin/env python3
"""Records the chat example for the README, as asciicasts.

    cargo build --release --example chat --features markdown,highlight
    scripts/record.py OUT_DIR [SCENE...]
    agg --renderer resvg --text-font-family "JetBrains Mono,Apple Braille" \\
        --font-size 22 --line-height 1.32 --fps-cap 15 \\
        OUT_DIR/long.cast docs/media/long.gif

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
COLUMNS, ROWS = 88, 24
QUESTION = "why do uploads retry forever?"

ENTER, ESC = "\r", "\x1b"
CTRL_D, CTRL_F = "\x04", "\x06"
CTRL_END = "\x1b[1;5F"
DOWN = "\x1b[B"
WHEEL_UP = "\x1b[<64;40;10M"

THEME = {
    "fg": "#d5dae3",
    "bg": "#15181e",
    "palette": ":".join(
        "#2b303a #f2777a #8fd18f #f0c36a #7fb0f5 #c79bf0 #6fd0dc #d5dae3 "
        "#59616f #ff9a9c #a9e5a9 #ffd98a #a3c8ff #dab8ff #97e6ef #ffffff".split()
    ),
}

SYNC_ON, SYNC_OFF = "\x1b[?2026h", "\x1b[?2026l"


def typed(text, pause=0.045):
    return [(pause, char) for char in text]


def say(text, pause=0):
    """Changes the caption, which stays until the next one."""
    return (pause, ("say", text))


def until(text, pause=0):
    """Waits for `text` to be written."""
    return (pause, ("until", text))


# Each step: how long to wait, then what to send.
SCENES = {
    # The whole screen, with a long conversation before it.
    "long": (
        [CHAT, "--fullscreen", "--history", "100000"],
        [
            say("a conversation of 100,000 entries"),
            say("ctrl+f searches all of it", 1.6),
            (0.3, CTRL_F),
            (0.4, ""),
            *typed("Question 12345", 0.07),
            say("ctrl+end: back to the latest", 2.4),
            (0.4, ESC),
            (0.3, CTRL_END),
            say("a new question", 0.9),
            *typed(QUESTION),
            (0.3, ENTER),
            until("Run this command?"),
            say("a command waits for your answer"),
            (1.4, "1"),
            say("scroll up while it runs: what you read stays put", 0.5),
            *[(0.12, WHEEL_UP)] * 5,
            say("ctrl+end: it went on below", 1.7),
            (0.3, CTRL_END),
            until("What changed"),
            say("Markdown is drawn while it is being written", 0.1),
            until("ready"),
            (2.0, ""),
        ],
    ),
    # Below the shell's prompt, where the conversation stays.
    "inline": (
        ["bash", "--norc", "--noprofile"],
        [
            say("inline: the app starts below your prompt"),
            (0, "ls" + ENTER),
            (1.0, ""),
            *typed("chat", 0.08),
            (0.3, ENTER),
            (0.9, ""),
            *typed(QUESTION),
            (0.3, ENTER),
            until("Run this command?"),
            say("a command waits for your answer"),
            (1.2, DOWN),
            (0.3, DOWN),
            (0.6, ENTER),
            say("the app ends, and the conversation stays in the terminal", 1.4),
            (0.4, CTRL_D),
            (1.4, ""),
            *typed("ls examples", 0.07),
            (0.3, ENTER),
            (2.0, ""),
        ],
    ),
}


class Cast:
    """An asciicast with a line below the app that says what happens."""

    def __init__(self, path):
        self.file = open(path, "w", encoding="utf-8")
        header = {"version": 2, "width": COLUMNS, "height": ROWS + 2, "theme": THEME}
        self.file.write(json.dumps(header) + "\n")
        self.start = None
        self.caption = ""
        self.held = ""
        # What was written since the last wait for a text.
        self.unseen = ""
        self.decode = codecs.getincrementaldecoder("utf-8")().decode
        # The app scrolls only the rows it knows of.
        self.region = f"\x1b[1;{ROWS}r\x1b[H"

    def output(self, data):
        """Takes output, and holds it back until the frame is whole."""
        text = self.decode(data)
        self.held += text
        self.unseen += text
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
        bar = f"\x1b[0;97;100m\x1b[2K  {self.caption}"
        line = f"\x1b[{ROWS + 2};1H{bar}\x1b[0m"
        event = [round(now - self.start, 4), "o", f"{self.region}{text}\x1b7{line}\x1b8"]
        self.region = ""
        self.file.write(json.dumps(event, ensure_ascii=False) + "\n")


def record(command, steps, path):
    with tempfile.TemporaryDirectory() as bin_dir:
        os.symlink(CHAT, os.path.join(bin_dir, "chat"))
        pid, terminal = pty.fork()
        if pid == 0:
            os.chdir(ROOT)
            os.environ.update(TERM="xterm-256color", COLORTERM="truecolor", PS1="$ ")
            os.environ["PATH"] = bin_dir + ":" + os.environ["PATH"]
            for name in ("TMUX", "KITTY_WINDOW_ID", "NO_COLOR"):
                os.environ.pop(name, None)
            time.sleep(0.2)  # until the size is set
            os.execvp(command[0], command)
        size = struct.pack("HHHH", ROWS, COLUMNS, 0, 0)
        fcntl.ioctl(terminal, termios.TIOCSWINSZ, size)
        cast = Cast(path)
        read_until(terminal, cast, 1.0, lambda: cast.unseen)
        due = time.monotonic()
        for pause, action in steps:
            due += pause
            read_until(terminal, cast, due - time.monotonic())
            match action:
                case ("say", text):
                    cast.say(text)
                case ("until", text):
                    cast.unseen = ""
                    if not read_until(terminal, cast, 20, lambda: text in cast.unseen):
                        sys.exit(f"{path}: no {text!r} in 20 seconds")
                    due = time.monotonic()
                case keys:
                    os.write(terminal, keys.encode())
        os.close(terminal)
        os.waitpid(pid, 0)
        cast.file.close()


def read_until(terminal, cast, seconds, is_seen=lambda: False):
    """Records for that long, or until something is seen, and says whether it was."""
    due = time.monotonic() + seconds
    while (left := due - time.monotonic()) > 0:
        ready, _, _ = select.select([terminal], [], [], left)
        if ready:
            cast.output(os.read(terminal, 65536))
            if is_seen():
                return True
    return False


def main():
    out, *names = sys.argv[1:]
    os.makedirs(out, exist_ok=True)
    for name in names or SCENES:
        command, steps = SCENES[name]
        record(command, steps, os.path.join(out, name + ".cast"))


if __name__ == "__main__":
    main()
