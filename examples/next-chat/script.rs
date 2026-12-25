//! What the assistant says and does.

use unicode_segmentation::UnicodeSegmentation;

use crate::app::Entry;
use crate::markdown;

pub enum Event {
    Say(String),
    Run(String),
    Output(String),
}

const PLAN: &str = "\
The failure comes from `resize`: it keeps the *old* column count for rows that \
were already wrapped. Two things are wrong there.

1. `reflow` counts a wide character as one column, so a row of 汉字 is judged \
   to fit when it does not.
2. The cursor row is taken **before** the rows above it are counted again.

I'll run the tests first to have a baseline.
";

const FIX: &str = "\
## What changed

The width now comes from the grapheme, not from the character count:

```rust
fn rows(line: &str, columns: usize) -> usize {
    let mut rows = 1;
    let mut x = 0;
    for grapheme in line.graphemes(true) {
        let width = text_width(grapheme);
        if x + width > columns {
            rows += 1;
            x = 0;
        }
        x += width;
    }
    rows
}
```

| Case | Before | After |
|---|---|---|
| `你好世界` in 6 columns | 1 row | 2 rows |
| `hello` in 6 columns | 1 row | 1 row |
| empty line | 1 row | 1 row |

> A wide character that does not fit in the last column moves down whole, so \
the column stays blank.

- [x] Wide characters wrap where the terminal wraps them
- [x] The cursor row is counted after the rows above it
- [ ] Tabs still count as one column

The rules are in [UAX #11](https://www.unicode.org/reports/tr11/). 中文与 English \
混排时，断点优先落在空格上；没有空格的长句在字与字之间断开，标点不会出现在行首。
";

const SHORT: &str = "\
Yes. In fullscreen, select text with the mouse and it is copied as it was \
written: a line that wraps on the screen is **one** line on the clipboard.

Try `ctrl+o` in the middle of an answer to move it to the other screen.
";

/// What happens in a turn, each step after a pause in milliseconds.
pub fn answer(turn: usize) -> Vec<(u64, Event)> {
    if turn % 2 == 1 {
        return say(SHORT);
    }
    let mut events = say(PLAN);
    events.push((300, Event::Run("cargo test --workspace".into())));
    let names = ["wraps_words", "keeps_marks", "cuts_wide_text", "resize"];
    events.extend((0..60).map(|n| {
        let name = names[n % names.len()];
        let row = format!("test layout::case_{n:02}_{name} ... ok");
        (15, Event::Output(row))
    }));
    let result = "\ntest result: ok. 60 passed; 0 failed";
    events.push((200, Event::Output(result.into())));
    events.extend(say(FIX));
    events
}

/// A few characters at a time, as a model sends them.
fn say(text: &str) -> Vec<(u64, Event)> {
    let graphemes: Vec<&str> = text.graphemes(true).collect();
    graphemes
        .chunks(4)
        .map(|chunk| (12, Event::Say(chunk.concat())))
        .collect()
}

/// An earlier conversation of at least `entries` entries.
pub fn history(entries: usize) -> Vec<Entry> {
    let mut history = Vec::new();
    for turn in 0.. {
        if history.len() >= entries {
            break;
        }
        history.push(Entry::User(format!("Question {}", turn + 1)));
        for text in [PLAN, FIX, SHORT] {
            let mut rest = text;
            while let Some(at) = markdown::next_block(rest) {
                history.push(Entry::Answer(rest[..at].to_owned()));
                rest = &rest[at..];
            }
            history.push(Entry::Answer(rest.to_owned()));
        }
    }
    history
}
