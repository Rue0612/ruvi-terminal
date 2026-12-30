//! What the screen of a program shows. The only file that knows the library
//! that follows a terminal's escape sequences.

use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, MIN_COLUMNS, MIN_SCREEN_LINES, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{NamedColor, Processor, Rgb};

use crate::program::Size;

/// The library asks for these. Two columns hold one wide character.
#[expect(clippy::cast_possible_truncation, reason = "they are 2 and 1")]
const MIN_COLS: u16 = MIN_COLUMNS as u16;
#[expect(clippy::cast_possible_truncation, reason = "they are 2 and 1")]
const MIN_ROWS: u16 = MIN_SCREEN_LINES as u16;
/// Colors of a dark terminal, for programs that ask before they choose theirs.
const FOREGROUND: Rgb = Rgb {
    r: 0xd8,
    g: 0xd8,
    b: 0xd8,
};
const BACKGROUND: Rgb = Rgb {
    r: 0x18,
    g: 0x18,
    b: 0x18,
};
/// Pixels of a cell, for programs that ask.
const CELL: (u16, u16) = (8, 17);

/// The screen of one program.
pub struct Screen {
    term: Term<Asked>,
    parser: Processor,
    questions: Receiver<Event>,
    size: Size,
}

/// Passes on what the program asks of its terminal.
struct Asked(Sender<Event>);

impl EventListener for Asked {
    fn send_event(&self, event: Event) {
        // The receiver lives as long as the screen.
        let _ = self.0.send(event);
    }
}

impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Screen").finish_non_exhaustive()
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

impl Screen {
    /// An empty screen, never smaller than the library can hold.
    #[must_use]
    pub fn new(size: Size) -> Self {
        let size = Size {
            cols: size.cols.max(MIN_COLS),
            rows: size.rows.max(MIN_ROWS),
        };
        let config = Config {
            scrolling_history: 0,
            // The program gets no clipboard, not even one to fill.
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let (sender, questions) = channel();
        Self {
            term: Term::new(config, &size, Asked(sender)),
            parser: Processor::new(),
            questions,
            size,
        }
    }

    /// Follows `bytes` of the program, and returns what a terminal answers.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, bytes);
        self.answers()
    }

    /// Shows what the program holds back until its picture is whole. For when
    /// it is quiet, so a picture that it never ends is seen too.
    pub fn settle(&mut self) -> Vec<u8> {
        self.parser.stop_sync(&mut self.term);
        self.answers()
    }

    /// Whether the program holds back a picture that isn't whole.
    #[must_use]
    pub fn is_drawing(&self) -> bool {
        self.parser.sync_bytes_count() > 0
    }

    /// The text of each row, without the spaces at its end.
    #[must_use]
    pub fn rows(&self) -> Vec<String> {
        (0..self.size.rows).map(|row| self.row(row)).collect()
    }

    /// Whether a row has `text`.
    #[must_use]
    pub fn contains(&self, text: &str) -> bool {
        (0..self.size.rows).any(|row| self.row(row).contains(text))
    }

    fn row(&self, row: u16) -> String {
        let cells = &self.term.grid()[Line(i32::from(row))];
        let mut text = String::new();
        for col in 0..usize::from(self.size.cols) {
            let cell = &cells[Column(col)];
            let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if cell.flags.intersects(spacers) {
                continue;
            }
            let hidden = cell.flags.contains(Flags::HIDDEN) || cell.c == '\t';
            text.push(if hidden { ' ' } else { cell.c });
            text.extend(cell.zerowidth().unwrap_or_default());
        }
        text.truncate(text.trim_end().len());
        text
    }

    /// Row and column of the cursor, from 0, unless the program hides it.
    #[must_use]
    pub fn cursor(&self) -> Option<(usize, usize)> {
        let point = self.term.grid().cursor.point;
        let row = usize::try_from(point.line.0).ok()?;
        let shown = self.term.mode().contains(TermMode::SHOW_CURSOR);
        shown.then_some((row, point.column.0))
    }

    /// Whether the program asked for the other form of the arrow keys.
    #[must_use]
    pub fn app_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    fn answers(&self) -> Vec<u8> {
        let mut answers = String::new();
        for question in self.questions.try_iter() {
            match question {
                Event::PtyWrite(text) => answers.push_str(&text),
                Event::ColorRequest(index, form) => {
                    if let Some(color) = default_color(index) {
                        answers.push_str(&form(color));
                    }
                }
                Event::TextAreaSizeRequest(form) => answers.push_str(&form(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_width: CELL.0,
                    cell_height: CELL.1,
                })),
                // Titles, bells and the clipboard change nothing on screen.
                _ => {}
            }
        }
        answers.into_bytes()
    }
}

fn default_color(index: usize) -> Option<Rgb> {
    if index == NamedColor::Background as usize {
        Some(BACKGROUND)
    } else if index == NamedColor::Foreground as usize || index == NamedColor::Cursor as usize {
        Some(FOREGROUND)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen::new(Size { cols: 20, rows: 4 })
    }

    #[test]
    fn it_follows_the_programs_orders() {
        let mut screen = screen();
        screen.feed("first\x1b[3;5H\x1b[34mwide 漢 e\u{301}\x1b[1;1HF".as_bytes());
        assert_eq!(screen.rows(), ["First", "", "    wide 漢 e\u{301}", ""]);
        assert_eq!(screen.cursor(), Some((0, 1)));
        screen.feed(b"\x1b[?25l\x1b[?1h");
        assert_eq!(screen.cursor(), None);
        assert!(screen.app_cursor());
    }

    #[test]
    fn it_answers_as_a_terminal_does() {
        let mut screen = screen();
        assert_eq!(screen.feed(b"ab\x1b[6n"), b"\x1b[1;3R");
        assert!(screen.feed(b"\x1b[c").starts_with(b"\x1b[?"));
        let background = screen.feed(b"\x1b]11;?\x07");
        assert!(background.starts_with(b"\x1b]11;rgb:1818"));
        assert_eq!(screen.rows()[0], "ab");
    }

    #[test]
    fn the_program_gets_no_clipboard() {
        let mut screen = screen();
        assert_eq!(screen.feed(b"\x1b]52;c;?\x07\x1b]52;c;aGk=\x07"), b"");
    }

    #[test]
    fn a_half_picture_is_held_back_until_it_is_quiet() {
        let mut screen = screen();
        screen.feed(b"old\x1b[?2026h\x1b[1;1Hnew");
        assert_eq!(screen.rows()[0], "old");
        assert!(screen.is_drawing());
        screen.settle();
        assert_eq!(screen.rows()[0], "new");
        assert!(!screen.is_drawing());
    }

    #[test]
    fn a_screen_is_never_smaller_than_the_library_allows() {
        let mut screen = Screen::new(Size { cols: 1, rows: 0 });
        screen.feed("漢字\x1b[9999;9999H漢\x1b[65535b".as_bytes());
        assert_eq!(screen.rows().len(), 1);
    }
}
