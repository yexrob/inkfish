//! What the assistant says and does.

use unicode_segmentation::UnicodeSegmentation;

use crate::chat::Entry;

pub enum Event {
    Say(String),
    /// Asks whether it may run a command.
    Ask(String),
    Run(String),
    Output(String),
    Edit {
        file: &'static str,
        patch: &'static str,
    },
}

const PLAN: &str = "\
The upload never gives up because of `send`: it starts a *new* count whenever \
the error changes. Two more things are wrong there.

1. `sleep` doubles its pause without a limit, so the tenth one lasts over \
   **four minutes**.
2. A busy server says how long to wait, and nobody reads it.

I'll run the tests first to have a baseline.
";

const EDIT: &str = "\
@@ -1,3 +1,6 @@
 use std::time::Duration;
 use crate::upload::{Answer, Upload};
 
+const RETRIES: u32 = 8;
+const LONGEST: Duration = Duration::from_secs(30);
+
@@ -12,10 +15,13 @@
 fn send(upload: &mut Upload) -> Answer {
     let mut attempt = 0;
     loop {
-        if let Ok(answer) = upload.send() {
-            return answer;
-        }
-        std::thread::sleep(Duration::from_millis(500 << attempt));
-        attempt = if upload.has_new_error() { 0 } else { attempt + 1 };
+        match upload.send() {
+            Answer::Busy { wait } if attempt < RETRIES => {
+                let pause = Duration::from_millis(500 << attempt);
+                std::thread::sleep(wait.unwrap_or(pause).min(LONGEST));
+                attempt += 1;
+            }
+            answer => return answer,
+        }
     }
 }
";

const FIX: &str = "\
## What changed

An upload now gives up after eight retries, and no pause is longer than half a \
minute. This used to run forever:

```rust
#[test]
fn gives_up() {
    let mut upload = Upload::to(busy_server());
    assert!(matches!(send(&mut upload), Answer::Busy { .. }));
    assert_eq!(upload.attempts(), 9); // the first and eight more
}
```

| Pause | Before | After |
|---|---|---|
| 1st | 0.5 s | 0.5 s |
| 8th | 64 s | 30 s |
| with `Retry-After: 5` | ignored | 5 s |

> A server that says how long to wait is believed, up to the same limit.

- [x] The count only goes up
- [x] The pause has a limit
- [ ] An upload still starts over from its first byte

The header is described in \
[RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#field.retry-after). For the \
notes in 中文：上传最多重试 8 次，两次之间最多等 30 秒；服务器返回 Retry-After \
时以它为准，不再自己计算。
";

const SHORT: &str = "\
Yes. In fullscreen, select text with the mouse and it is copied as it was \
written: a line that wraps on the screen is **one** line on the clipboard.

Try `ctrl+o` in the middle of an answer to move it to the other screen.
";

/// What was asked and answered before.
const EARLIER: [(&str, &str); 4] = [
    (
        "where is the cache?",
        "\
In `~/.cache/app`, unless `APP_CACHE` says otherwise. Every entry is a file \
named after its key:

```rust
let path = cache_dir()?.join(format!(\"{:016x}\", hash(key)));
```

Nothing cleans it up yet.
",
    ),
    (
        "which tests are slow?",
        "\
Three of them take most of the time:

| Test | Seconds |
|---|---|
| `sync::resumes` | 4.1 |
| `sync::conflict` | 2.7 |
| `index::rebuild` | 1.9 |

The first two wait for a **real** clock.
",
    ),
    (
        "日志为什么会重复？",
        "\
因为有两个订阅者都写到 stderr：`main` 里装了一个，测试的辅助函数又装了一个。\
去掉后一个就好，*不用*改日志级别。
",
    ),
    (
        "can we share the config?",
        "\
Yes, without the token:

1. Put the shared part in `app.toml` and commit it.
2. Leave the token in the environment, which wins over the file.

> Files from before the change are still read.
",
    ),
];

const TESTS: &str = "cargo test --workspace";
const TEST_COUNT: usize = 240;

/// What happens in a turn, each step after a pause in milliseconds.
pub fn answer(turn: usize) -> Vec<(u64, Event)> {
    if turn % 2 == 1 {
        return say(SHORT);
    }
    let mut events = say(PLAN);
    events.push((300, Event::Ask(TESTS.into())));
    events.push((100, Event::Run(TESTS.into())));
    let names = ["resumes", "gives_up", "keeps_order", "reads_header"];
    events.extend((0..TEST_COUNT).map(|n| {
        let name = names[n % names.len()];
        let row = format!("test upload::case_{n:03}_{name} ... ok");
        (12, Event::Output(row))
    }));
    let result = format!("\ntest result: ok. {TEST_COUNT} passed; 0 failed");
    events.push((200, Event::Output(result)));
    let edit = Event::Edit {
        file: "src/retry.rs",
        patch: EDIT,
    };
    events.push((600, edit));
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

/// An earlier conversation of `entries` entries.
pub fn history(entries: usize) -> Vec<Entry> {
    let turns = EARLIER.iter().cycle().zip(1..);
    let turn = |((question, answer), n): (&(&str, &str), usize)| {
        let question = format!("Question {n}: {question}");
        [Entry::User(question), Entry::Answer((*answer).into())]
    };
    turns.flat_map(turn).take(entries).collect()
}
