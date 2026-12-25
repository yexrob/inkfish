//! Runs the next core on the process's terminal.

use std::io;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::process::{ProcessTerminal, Registration};
use super::{Message, environment};
use crate::ColorLevel;
use crate::next::app::{App, Next};
use crate::next::{Element, Options};
use crate::runtime::ExitResult;
use crate::terminal::Terminal;

enum End {
    Exit,
    Signal,
}

/// Shows `root` in the terminal until the app exits, blocking this thread.
///
/// It exits through [`crate::AppHandle`], or on a Ctrl+C no component
/// handles. Ctrl+Z stops the process as in any other program. A panic
/// unwinds through this function after the terminal is restored.
///
/// Fails when standard input or output is not a terminal.
pub fn run(root: impl Into<Element>, options: Options) -> ExitResult {
    let (sender, receiver) = mpsc::channel();
    let sender = Arc::new(sender);
    let mut terminal = ProcessTerminal::new(sender.clone());
    if !(terminal.is_tty() && terminal.stdin_is_tty()) {
        let error = io::Error::new(io::ErrorKind::Unsupported, "not a terminal");
        return Err(error.into());
    }
    let env = |key: &str| std::env::var_os(key).map(|value| value.to_string_lossy().into_owned());
    let level = color_level(env);
    terminal.tmux = env("TMUX").is_some();
    terminal.graphics_allowed = environment::graphics_allowed(env);
    let mut registration = terminal.register(sender.clone());
    let mut app = App::new(root.into(), Box::new(terminal), level, options);
    app.queue().set_wake(sender);

    registration.enter_loop();
    let end = drive(&mut app, &mut registration, &receiver);
    registration.leave_loop();
    // A Stop that raced the end of the loop still waits for its answer.
    receiver.try_iter().for_each(drop);
    let result = app.finish();
    drop(registration);
    match end {
        End::Exit => result,
        // The last registration to go ends the process with the signal; other
        // apps may still be cleaning up.
        End::Signal => loop {
            std::thread::park();
        },
    }
}

/// See <https://no-color.org>.
fn color_level(env: impl Fn(&str) -> Option<String>) -> ColorLevel {
    let is_refused = env("NO_COLOR").is_some_and(|value| !value.is_empty());
    if is_refused && env("FORCE_COLOR").is_none() {
        ColorLevel::None
    } else {
        environment::color_level(true, cfg!(windows), env)
    }
}

fn drive(
    app: &mut App,
    registration: &mut Registration,
    receiver: &mpsc::Receiver<Message>,
) -> End {
    let start = Instant::now();
    let mut input_ended = false;
    let mut waiting = Vec::new();
    loop {
        for message in std::mem::take(&mut waiting)
            .into_iter()
            .chain(receiver.try_iter())
        {
            match message {
                Message::Wake => {}
                Message::Input(bytes) => app.input(&bytes, start.elapsed()),
                Message::Resize => app.resized(start.elapsed()),
                Message::Signal => return End::Signal,
                #[cfg(unix)]
                Message::Stop(ack) => {
                    app.suspend();
                    drop(ack);
                }
                #[cfg(unix)]
                Message::Continue => app.resume(),
                Message::InputStarted => input_ended = false,
                Message::InputEnded => input_ended = true,
            }
        }
        let next = app.step(start.elapsed());
        if app.has_failed() {
            return End::Exit;
        }
        if let Some(callback) = app.take_suspension() {
            registration.leave_loop();
            // The process may be about to stop; let it before `callback` blocks.
            for message in receiver.try_iter() {
                match message {
                    #[cfg(unix)]
                    Message::Stop(ack) => drop(ack),
                    message => waiting.push(message),
                }
            }
            callback();
            registration.rejoin_loop();
            app.resume();
            continue;
        }
        let message = match next {
            Next::Exit => return End::Exit,
            // Nothing can wake the app any more.
            Next::Wait if input_ended && app.queue().is_idle() => return End::Exit,
            Next::Wait => receiver.recv().ok(),
            Next::At(due) => {
                let pause = due.saturating_sub(start.elapsed());
                if pause == Duration::ZERO {
                    continue;
                }
                receiver.recv_timeout(pause).ok()
            }
        };
        waiting.extend(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_yields_only_to_force_color() {
        let level = |set: &[(&str, &str)]| {
            color_level(|key| {
                let value = set.iter().find(|(name, _)| *name == key)?.1;
                Some(value.to_owned())
            })
        };
        let terminal = ("COLORTERM", "truecolor");
        assert_eq!(level(&[terminal, ("NO_COLOR", "1")]), ColorLevel::None);
        assert_ne!(level(&[terminal, ("NO_COLOR", "")]), ColorLevel::None);
        let forced = [terminal, ("NO_COLOR", "1"), ("FORCE_COLOR", "3")];
        assert_eq!(level(&forced), ColorLevel::TrueColor);
    }
}
