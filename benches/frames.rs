//! How long a frame takes in a long conversation: 200 columns, 50 rows and
//! 100,000 lines of Markdown and command output, as in the chat example.
//!
//! ```sh
//! cargo bench --bench frames --features markdown,highlight
//! ```

#[allow(dead_code)]
#[path = "../examples/chat/assistant.rs"]
mod assistant;
#[allow(dead_code)]
#[path = "../examples/chat/chat.rs"]
mod chat;
#[path = "../examples/chat/composer.rs"]
mod composer;
#[allow(dead_code)]
#[path = "../examples/chat/script.rs"]
mod script;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chat::Entry;
use inkfish::testing::Harness;
use inkfish::{Element, Feed, List, ListHandle, Markdown, Mode, Options, Scope, View, component};

const LINES: usize = 100_000;
/// Fewer than there are screens to scroll through.
const FRAMES: usize = 2_000;

type Handles = (Feed<Entry>, ListHandle);

#[derive(Clone)]
struct Out(Rc<Cell<Option<Handles>>>);

impl PartialEq for Out {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

fn root(cx: &mut Scope, out: &Out) -> Element {
    let feed = cx.use_feed(conversation);
    let list = cx.use_list();
    out.0.set(Some((feed, list)));
    let list = List::new(feed, |_, entry| chat::entry(entry))
        .gap(1)
        .scrollbar(true)
        .handle(list);
    View::column().grow().child(list).into()
}

/// Entries with at least [`LINES`] lines in all.
fn conversation() -> Vec<Entry> {
    let line_count = |entry: &Entry| match entry {
        Entry::User(text) => text.lines().count(),
        Entry::Answer(answer) => answer.source().lines().count(),
        _ => 0,
    };
    let mut entries = Vec::new();
    let mut lines = 0;
    while lines < LINES {
        let earlier = script::history(8);
        lines += earlier.iter().map(line_count).sum::<usize>();
        entries.extend(earlier);
        let output: Vec<String> = (0..30)
            .map(|n| format!("test case_{n:02} ... ok"))
            .collect();
        lines += output.len() + 1;
        entries.push(Entry::Command {
            line: "cargo test".into(),
            output: output.join("\n"),
        });
    }
    entries
}

/// Time this thread ran for. Unlike the time on the wall it leaves out the
/// turns other programs took on a busy machine.
#[cfg(unix)]
fn running() -> Duration {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

#[cfg(not(unix))]
fn running() -> Duration {
    Duration::ZERO
}

/// Times one frame after each call of `act`.
fn measure(name: &str, harness: &mut Harness, mut act: impl FnMut(usize)) {
    let (wall, thread) = (0..FRAMES)
        .map(|frame| {
            let start = (Instant::now(), running());
            act(frame);
            harness.advance(Duration::from_millis(17));
            (start.0.elapsed(), running() - start.1)
        })
        .unzip();
    report(name, "wall", wall);
    if cfg!(unix) {
        report(name, "thread", thread);
    }
}

fn report(name: &str, clock: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |index: usize| times[index].as_secs_f64() * 1e3;
    let (middle, high) = (at(FRAMES / 2), at(FRAMES * 99 / 100));
    let max = at(FRAMES - 1);
    println!("{name:<24} {clock:<6}  p50 {middle:7.3}  p99 {high:7.3}  max {max:7.3} ms");
}

fn main() {
    let out = Out(Rc::default());
    let options = Options {
        mode: Mode::Fullscreen,
        ..Options::default()
    };
    let start = Instant::now();
    let mut harness = Harness::new(200, 50, options, component(root, out.clone()));
    let opening = start.elapsed();
    let (feed, list) = out.0.get().expect("the root rendered");
    println!(
        "{} entries, opened in {:.1} ms",
        feed.len(),
        opening.as_secs_f64() * 1e3
    );

    let up = |_| list.scroll_pages(-1.0);
    measure("scroll a screen up", &mut harness, up);
    let last = harness.rows();
    up(FRAMES);
    harness.advance(Duration::from_millis(17));
    assert_ne!(harness.rows(), last, "every frame scrolled");

    list.to_end();
    harness.advance(Duration::from_millis(17));
    let text = "The width comes from the *grapheme*, not from `chars`. 汉字 take two. ";
    let chars: Vec<char> = text.chars().collect();
    let mut open = feed.push(Entry::Answer(Markdown::new()));
    let write = |frame: usize| {
        // A paragraph of 400 chunks, then the next one.
        if frame % 400 == 399 {
            feed.seal(open);
            open = feed.push(Entry::Answer(Markdown::new()));
        }
        let chunk: String = chars
            .iter()
            .cycle()
            .skip(frame * 4 % chars.len())
            .take(4)
            .collect();
        feed.update(open, |entry| {
            if let Entry::Answer(answer) = entry {
                answer.push(&chunk);
            }
        });
    };
    measure("stream four characters", &mut harness, write);
    assert!(list.info().at_end);
}
