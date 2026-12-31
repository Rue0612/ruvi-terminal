//! What an agent can do: open a program, press keys, see the screen as text or
//! as a picture, close it.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::built;
use crate::keys::bytes_of;
use crate::mcp::Answer;
use crate::program::{Pause, Program, Size};
use crate::screen::Screen;

/// The size of every terminal.
pub const SIZE: Size = Size {
    cols: 100,
    rows: 28,
};
/// A program that says nothing for this long is done drawing.
const QUIET: Duration = Duration::from_millis(300);
/// Longest wait for the first picture of a program.
const OPEN_LIMIT: Duration = Duration::from_secs(20);
/// Longest wait for a program that never is quiet.
const BUSY_LIMIT: Duration = Duration::from_secs(5);
/// Longest wait for a text. The harness gives a call 2 minutes.
const TEXT_LIMIT: Duration = Duration::from_secs(30);
/// Longest wait for the rest of the picture once the text is there.
const REST_LIMIT: Duration = Duration::from_secs(1);
/// Longest wait for how a program ended, once its terminal is closed.
const END_LIMIT: Duration = Duration::from_secs(1);

/// Said with a picture.
const PICTURE_TEXT: &str = "The screen as the user sees it.";
/// Longest list of where the background differs. A plain screen needs a third.
const MAX_BACKGROUNDS_LEN: usize = 400;

/// The programs of one agent. Only one is open at a time.
#[derive(Debug)]
pub struct Tool {
    /// This program, which starts the others in their terminals.
    launcher: PathBuf,
    /// Where the project's programs are.
    target_dir: Option<PathBuf>,
    open: Option<Session>,
}

/// An open program and its screen.
#[derive(Debug)]
struct Session {
    program: Program,
    screen: Screen,
    /// The rows that the agent knows.
    seen: Vec<String>,
    /// Where the background differs, as the agent knows it.
    seen_backgrounds: Vec<String>,
}

/// How a wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    Done,
    /// The text to wait for, or the first picture, didn't come.
    Missing,
    /// The screen still changes.
    Busy,
    Ended,
}

/// How much of the screen the agent gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Show {
    Whole,
    Changes,
}

impl Tool {
    #[must_use]
    pub const fn new(launcher: PathBuf, target_dir: Option<PathBuf>) -> Self {
        Self {
            launcher,
            target_dir,
            open: None,
        }
    }

    /// Does what `arguments` ask, and gives what the agent gets.
    ///
    /// # Errors
    /// What is wrong with the call, for the agent.
    pub fn call(&mut self, arguments: &Value) -> Result<Answer, String> {
        let action = text(arguments, "action")?.unwrap_or_default();
        let takes: &[&str] = match action {
            "open" => &["program", "args", "wait_for"],
            "keys" => &["keys", "wait_for"],
            "screen" | "picture" => &["wait_for"],
            "close" => &[],
            _ => return Err("`action` is open, keys, screen, picture or close".to_owned()),
        };
        let given = arguments.as_object().into_iter().flat_map(|all| all.keys());
        for name in given {
            if name != "action" && !takes.contains(&name.as_str()) {
                return Err(format!("{action} takes no `{name}`"));
            }
        }
        let wait_for = text(arguments, "wait_for")?.filter(|text| !text.is_empty());
        let mut picture = None;
        let text = match action {
            "open" => self.open(arguments, wait_for),
            "keys" => self.keys(arguments, wait_for),
            "screen" => Ok(self.session()?.look(wait_for)),
            "picture" => {
                let session = self.session()?;
                let wait = session.wait(wait_for, false);
                picture = Some(session.screen.redraw());
                Ok((session.head(wait, wait_for) + PICTURE_TEXT, wait))
            }
            _ => {
                self.session()?;
                self.open = None;
                return Ok(Answer {
                    text: "Closed.".to_owned(),
                    picture,
                });
            }
        }
        .map(|(answer, wait)| {
            if wait == Wait::Ended {
                self.open = None;
            }
            answer
        })?;
        Ok(Answer { text, picture })
    }

    fn open(
        &mut self,
        arguments: &Value,
        wait_for: Option<&str>,
    ) -> Result<(String, Wait), String> {
        let name = text(arguments, "program")?.ok_or("open needs `program`")?;
        let args = texts(arguments, "args")?;
        let target_dir = self.target_dir.as_deref();
        let target_dir = target_dir.ok_or("CARGO_TARGET_DIR isn't set, so nothing is built")?;
        let path = built::find(target_dir, name)?;
        // The one before ends first, so both never use the same files.
        self.open = None;
        let program = Program::open(&self.launcher, OsStr::new(&path), &args, SIZE)
            .map_err(|err| format!("`{name}` can't be opened: {err}"))?;
        let session = self.open.insert(Session {
            program,
            screen: Screen::new(SIZE),
            seen: Vec::new(),
            seen_backgrounds: Vec::new(),
        });
        let wait = session.wait(wait_for, true);
        Ok((session.answer(wait, wait_for, Show::Whole), wait))
    }

    fn keys(
        &mut self,
        arguments: &Value,
        wait_for: Option<&str>,
    ) -> Result<(String, Wait), String> {
        let keys = text(arguments, "keys")?.ok_or("keys needs `keys`")?;
        let session = self.session()?;
        // What the program said since the last call may change how keys are sent.
        if session.catch_up() == Pause::Ended {
            let wait = Wait::Ended;
            return Ok((session.answer(wait, None, Show::Whole), wait));
        }
        let bytes = bytes_of(keys, session.screen.app_cursor())?;
        if !session.program.send(bytes) {
            return Err("the program reads no keys, so these were not sent".to_owned());
        }
        let wait = session.wait(wait_for, false);
        Ok((session.answer(wait, wait_for, Show::Changes), wait))
    }

    fn session(&mut self) -> Result<&mut Session, String> {
        let none = "no program is open; open one first";
        self.open.as_mut().ok_or_else(|| none.to_owned())
    }
}

impl Session {
    fn look(&mut self, wait_for: Option<&str>) -> (String, Wait) {
        let wait = self.wait(wait_for, false);
        (self.answer(wait, wait_for, Show::Whole), wait)
    }

    /// Follows what the program said until now.
    fn catch_up(&mut self) -> Pause {
        let screen = &mut self.screen;
        self.program.read(Duration::ZERO, BUSY_LIMIT, |bytes| {
            (false, screen.feed(bytes))
        })
    }

    /// Follows the program until it is quiet and `text` is on its screen.
    /// `is_new` waits for its first picture too.
    fn wait(&mut self, text: Option<&str>, is_new: bool) -> Wait {
        let limit = match text {
            Some(_) => TEXT_LIMIT,
            None if is_new => OPEN_LIMIT,
            None => BUSY_LIMIT,
        };
        let mut until = Instant::now() + limit;
        let mut has_spoken = !is_new;
        // Quiet while keys are still on their way.
        let mut is_resting = false;
        // A text that was there before counts only if it stays.
        let mut was_missing = text.is_some_and(|text| !self.screen.contains(text));
        let mut has_come = text.is_none();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let screen = &mut self.screen;
            let pause = self.program.read(QUIET, left, |bytes| {
                has_spoken = true;
                is_resting = false;
                let answer = screen.feed(bytes);
                let is_there = text.is_none_or(|text| screen.contains(text));
                was_missing |= !is_there;
                (!has_come && was_missing && is_there, answer)
            });
            match pause {
                Pause::Found => {
                    has_come = true;
                    until = until.min(Instant::now() + REST_LIMIT);
                }
                Pause::Quiet => {
                    is_resting = true;
                    // It may hold back a picture that it never ends.
                    let answer = self.screen.settle();
                    let _ = self.program.send(vec![answer]);
                    let is_there = has_come || text.is_some_and(|text| self.screen.contains(text));
                    if has_spoken && is_there && !self.program.is_sending() {
                        return Wait::Done;
                    }
                }
                Pause::Limit => {
                    let is_there = has_come || text.is_some_and(|text| self.screen.contains(text));
                    let is_done = has_spoken && is_there;
                    return match (is_done, is_resting) {
                        (false, _) => Wait::Missing,
                        (true, false) => Wait::Busy,
                        (true, true) => Wait::Done,
                    };
                }
                Pause::Ended => {
                    self.screen.settle();
                    return Wait::Ended;
                }
            }
        }
    }

    /// What the agent has to know before it sees the screen.
    fn head(&mut self, wait: Wait, wait_for: Option<&str>) -> String {
        let mut answer = String::new();
        match (wait, wait_for) {
            (Wait::Ended, _) => {
                let code = self.program.exit_code(END_LIMIT);
                let code = code.map_or(String::new(), |code| format!(" with code {code}"));
                let _ = writeln!(answer, "The program ended{code}. Its last screen:");
            }
            (Wait::Missing, Some(text)) => {
                let secs = TEXT_LIMIT.as_secs();
                let _ = writeln!(answer, "`{text}` didn't show up in {secs} seconds.");
            }
            (Wait::Missing, None) => answer.push_str("The program shows nothing yet.\n"),
            (Wait::Busy, _) => answer.push_str("The screen still changes.\n"),
            (Wait::Done, _) => {}
        }
        if wait != Wait::Ended && self.program.is_sending() {
            answer.push_str("The program didn't get all keys yet.\n");
        }
        answer
    }

    /// The screen as the agent reads it, after what it has to know.
    fn answer(&mut self, wait: Wait, wait_for: Option<&str>, show: Show) -> String {
        let mut answer = self.head(wait, wait_for);
        let rows = self.screen.rows();
        let whole = show == Show::Whole || wait == Wait::Ended;
        let mut is_empty = true;
        for (number, row) in rows.iter().enumerate() {
            let is_shown = if whole {
                !row.is_empty()
            } else {
                self.seen.get(number) != Some(row)
            };
            if is_shown {
                is_empty = false;
                let _ = writeln!(answer, "{}|{row}", number + 1);
            }
        }
        if is_empty {
            answer.push_str(if whole {
                "The screen is empty.\n"
            } else {
                "No row changed.\n"
            });
        }
        self.seen = rows;
        let backgrounds = self.screen.backgrounds();
        if whole || backgrounds != self.seen_backgrounds {
            answer.push_str(&backgrounds_line(&backgrounds));
        }
        self.seen_backgrounds = backgrounds;
        if wait != Wait::Ended {
            let _ = match self.screen.cursor() {
                Some((row, col)) => write!(answer, "Cursor: row {}, column {}", row + 1, col + 1),
                None => write!(answer, "Cursor: hidden"),
            };
        }
        answer.truncate(answer.trim_end().len());
        answer
    }
}

/// The line that says where the background differs, or nothing.
fn backgrounds_line(backgrounds: &[String]) -> String {
    if backgrounds.is_empty() {
        return String::new();
    }
    let all = backgrounds.join(", ");
    // It is all ASCII.
    match all.get(..MAX_BACKGROUNDS_LEN) {
        Some(start) => format!("Background: {start}… and more\n"),
        None => format!("Background: {all}\n"),
    }
}

fn text<'a>(arguments: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(format!("`{name}` must be a text")),
    }
}

fn texts(arguments: &Value, name: &str) -> Result<Vec<String>, String> {
    let wrong = || format!("`{name}` must be a list of texts");
    let list = match arguments.get(name) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(wrong()),
    };
    let texts = list.iter().map(|item| item.as_str().map(str::to_owned));
    texts.collect::<Option<_>>().ok_or_else(wrong)
}
