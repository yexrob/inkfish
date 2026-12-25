# inkfish

A Rust framework for terminal apps whose content streams in and grows long:
coding agents, chats, log viewers, build and test runners.

Most of what such an app shows is a list that never stops growing, and its last
entry is still being written. inkfish is built around that list. You can scroll,
search, select and copy in it while it grows, and what is finished goes to the
terminal's own scrollback, where it stays after the app has ended.

> **Status:** an early alpha whose API still changes, so ask for the exact
> version: `cargo add inkfish@=0.1.0-alpha.1`. inkfish is the rewrite of
> [ink-rs](https://crates.io/crates/ink-rs), a port of Ink with a different API.

![A search jumps to question 12345 of 50,000. Then a command writes its output while the reader scrolls up in it, and the answer after it is drawn as Markdown while it arrives.](docs/media/long.gif)

This is [`examples/chat`](examples/chat) with a scripted assistant.

## A chat in 50 lines

```rust,no_run
use std::{thread, time::Duration};

use inkfish::{
    AppHandle, Draft, Element, Error, Feed, Handled, Input, List, Options, Scope, Text, View,
    component, run,
};

fn chat(cx: &mut Scope, _: &()) -> Element {
    let messages = cx.use_feed(Vec::<String>::new);
    let draft = cx.use_state(Draft::default);
    let app = cx.use_app();

    View::column()
        .grow()
        .gap(1)
        .child(List::new(messages, |_, message| Text::new(message.as_str())).gap(1))
        .child(Input::new(draft).rows(6).placeholder("Say something"))
        .on_key(move |key| {
            if !key.is("enter") {
                return Handled::No;
            }
            let question = draft.get().text().to_owned();
            draft.set(Draft::default());
            messages.push_sealed(format!("> {question}"));
            answer(app.clone(), messages, question);
            Handled::Yes
        })
        .into()
}

/// Says the same backwards, one word at a time.
fn answer(app: AppHandle, messages: Feed<String>, question: String) {
    let id = messages.push(String::new());
    thread::spawn(move || {
        for word in question.split_whitespace().rev() {
            thread::sleep(Duration::from_millis(100));
            let word = format!("{word} ");
            app.update(move || _ = messages.update(id, |answer| answer.push_str(&word)));
        }
        app.update(move || messages.seal(id));
    });
}

fn main() -> Result<(), Error> {
    run(component(chat, ()), Options::default())?;
    Ok(())
}
```

A component is a function from its props to an `Element`. It keeps state with
hooks and renders again when state it has read changes. Handles such as
`State<T>` and `Feed<T>` are `Copy`, so closures and threads take them along
without cloning.

## What it does

**Long content**

- `Feed` and `List` render and lay out only what is on the screen. A
  conversation of 100,000 lines scrolls and streams like a short one.
- While you read further up, the text in front of you stays where it is, however
  much arrives below.
- An entry that is still being written wraps and highlights only its new part.

**The terminal's scrollback and the whole screen**

- Inline, entries you have sealed go to the scrollback of the terminal, and the
  rest of the interface stays below them.
- Fullscreen shows the whole list, with a scrollbar and the mouse.
- `Screen::set_mode` changes between the two at any time.

![The chat starts below the prompt of a shell. After it has ended, the conversation is still there and the shell goes on below it.](docs/media/inline.gif)

**Text that keeps its source**

- Copying gives the source and not the cells on the screen: no line breaks where
  a line merely wrapped, and no borders or line numbers.
- Selection, search and the scroll position point into the source as well, so
  they survive a resize.

**Components**

- `Input`: a box for one line or several, with the usual keys for moving, cutting
  and putting back, and the cursor where an input method needs it.
- `Select`: a list of choices, which also works as a menu below an `Input`.
- `Spinner`.
- `Markdown`: takes text cut anywhere and does not flicker while a table, a link
  or a block of code is half written.
- Code with highlighting and line numbers, and patches to read and to copy from.
- `Image`: pictures through the kitty graphics protocol where the terminal has
  it, also in the scrollback and in tmux, and half blocks elsewhere.

**Questions that wait for a pause**

- `View::guard` keeps what someone is typing from answering a question that has
  just appeared. The chat example shows how to leave the focus with a draft that
  is not finished.

**Tests**

- `testing::Harness` runs an app on an in-memory terminal and a clock that you
  move. A test feeds it keys and reads the rows.

## Work in the background

`run` takes the main thread. Work goes on in threads or in the tasks of any async
runtime, and reaches the app through `AppHandle::update`, which runs a closure
where state may be changed. There is no feature for an async runtime because none
is needed.

## Cargo features

None is on by default.

| Feature     | Provides                                          |
|-------------|---------------------------------------------------|
| `markdown`  | `Markdown`                                        |
| `highlight` | colors for source code, also in Markdown          |
| `image`     | `Image` from PNG, JPEG, WebP and GIF (first frame) |

Layout is flexbox and grid through [taffy](https://github.com/DioxusLabs/taffy).
The public API has no types of other crates in it.

## Examples

```sh
# Follows the output of a command.
cargo run --example stream -- cargo test

# A scripted coding agent: streamed answers, commands that ask first, patches,
# a menu of commands, search. Starts with 100,000 entries.
cargo run --release --example chat --features markdown,highlight -- --history 100000

# Pictures in the scrollback.
cargo run --release --example pictures --features image -- photo.jpg
```

## What it is not for

- **Output to a pipe.** `run` returns an error when there is no terminal; print
  something plain instead.
- **Dashboards drawn cell by cell.** There is no canvas and there are no charts.
- **Dialogs over dialogs.** A view can cover others, but there is no focus scope,
  no stack of layers and no map of keys to change yet.

[docs/design.md](docs/design.md) explains how it works and lists the known limits
(in Chinese, like the [records of decisions](docs/decisions/README.md)).

## Platforms

Linux, macOS and Windows 10 1809 or later, with Rust 1.88 or later. So far it has
been used by hand in kitty and tmux on macOS; reports about other terminals are
welcome.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this crate by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.

The parser of key presses and its tests are ported from
[Ink](https://github.com/vadimdemedes/ink), which is copyright Vadym Demedes and
Sindre Sorhus and licensed under the MIT license; see [LICENSE-INK](LICENSE-INK).
