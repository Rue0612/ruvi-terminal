//! What the screen of a program shows. The only file that knows the library
//! that follows a terminal's escape sequences.

use std::fmt::{self, Write as _};
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::COUNT;
use alacritty_terminal::term::{Config, MIN_COLUMNS, MIN_SCREEN_LINES, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, CursorStyle, NamedColor, Processor, Rgb};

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
/// The styles of a cell and the numbers that turn them on (SGR).
const STYLES: [(Flags, &str); 11] = [
    (Flags::BOLD, "1"),
    (Flags::DIM, "2"),
    (Flags::ITALIC, "3"),
    (Flags::UNDERLINE, "4"),
    (Flags::DOUBLE_UNDERLINE, "4:2"),
    (Flags::UNDERCURL, "4:3"),
    (Flags::DOTTED_UNDERLINE, "4:4"),
    (Flags::DASHED_UNDERLINE, "4:5"),
    (Flags::INVERSE, "7"),
    (Flags::HIDDEN, "8"),
    (Flags::STRIKEOUT, "9"),
];
/// Where a color goes: the numbers (SGR) of the first of the 8 colors with a
/// name, of the first of the 8 bright ones, and of any other color.
const TEXT_COLOR: [usize; 3] = [30, 90, 38];
const BACK_COLOR: [usize; 3] = [40, 100, 48];
/// The color of an underline never has a name.
const LINE_COLOR: [usize; 3] = [58, 58, 58];
const BRIGHT: usize = NamedColor::BrightBlack as usize;
/// The color after the last bright one.
const NAMED: usize = 2 * BRIGHT;
/// Colors that a program can change by number.
const NUMBERED_COLORS: usize = 256;
/// The cursor of a program that chose none. None can choose this one.
const NO_CURSOR_STYLE: CursorStyle = CursorStyle {
    shape: CursorShape::HollowBlock,
    blinking: false,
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
            default_cursor_style: NO_CURSOR_STYLE,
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

    /// Where the background isn't the usual one, such as a selected row, by
    /// color: `#1e1e2e 3:1-20 5-7:4-9` is row 3, columns 1 to 20, and rows 5
    /// to 7, columns 4 to 9.
    #[must_use]
    pub fn backgrounds(&self) -> Vec<String> {
        let mut found: Vec<(Back, Vec<Place>)> = Vec::new();
        for row in 0..usize::from(self.size.rows) {
            let cells = &self.term.grid()[Line(i32::try_from(row).unwrap_or_default())][..];
            let mut col = 0;
            for run in cells.chunk_by(|a, b| back_of(a) == back_of(b)) {
                let cols = (col, col + run.len());
                col = cols.1;
                let back = back_of(&run[0]);
                let index = found.iter().position(|(other, _)| *other == back);
                let index = index.unwrap_or_else(|| {
                    found.push((back, Vec::new()));
                    found.len() - 1
                });
                let places = &mut found[index].1;
                let above = places
                    .iter_mut()
                    .find(|place| place.rows.1 == row && place.cols == cols);
                match above {
                    Some(place) => place.rows.1 += 1,
                    None => places.push(Place {
                        rows: (row, row + 1),
                        cols,
                    }),
                }
            }
        }
        // The usual one is where most of the screen is.
        let size = |places: &[Place]| places.iter().map(Place::cells).sum::<usize>();
        let usual = found.iter().max_by_key(|(_, places)| size(places));
        let usual = usual.map(|(back, _)| *back);
        found.retain(|(back, _)| Some(*back) != usual);
        let line = |(back, places): (Back, Vec<Place>)| {
            places
                .iter()
                .fold(name_of(back), |line, place| format!("{line} {place}"))
        };
        found.into_iter().map(line).collect()
    }

    /// What makes an empty terminal of the same size show the same: only text,
    /// colors, styles and the cursor, and nothing else that the program said.
    /// Colors and a cursor that it left to the user stay the user's.
    #[must_use]
    pub fn redraw(&self) -> String {
        // The cursor is hidden and rows don't wrap while it is drawn.
        let mut out = String::from("\x1b[?25l\x1b[?7l");
        self.redraw_palette(&mut out);
        let mut look = String::new();
        for row in 0..self.size.rows {
            let _ = write!(out, "\x1b[{};1H", row + 1);
            let cells = &self.term.grid()[Line(i32::from(row))];
            for col in 0..usize::from(self.size.cols) {
                let cell = &cells[Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let next = look_of(cell);
                if next != look {
                    out.push_str(&next);
                    look = next;
                }
                out.push(if cell.c == '\t' { ' ' } else { cell.c });
                out.extend(cell.zerowidth().unwrap_or_default());
            }
        }
        out.push_str("\x1b[0m\x1b[?7h");
        out.push_str(match self.term.cursor_style().shape {
            CursorShape::Block => "\x1b[2 q",
            CursorShape::Underline => "\x1b[4 q",
            CursorShape::Beam => "\x1b[6 q",
            // The user's own.
            _ => "",
        });
        if let Some((row, col)) = self.cursor() {
            let _ = write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1);
        }
        out
    }

    /// The colors that the program changed in its terminal.
    fn redraw_palette(&self, out: &mut String) {
        for index in 0..COUNT {
            let Some(Rgb { r, g, b }) = self.term.colors()[index] else {
                continue;
            };
            let target = if index < NUMBERED_COLORS {
                format!("4;{index}")
            } else if index == NamedColor::Foreground as usize {
                "10".to_owned()
            } else if index == NamedColor::Background as usize {
                "11".to_owned()
            } else if index == NamedColor::Cursor as usize {
                "12".to_owned()
            } else {
                continue;
            };
            let _ = write!(out, "\x1b]{target};#{r:02x}{g:02x}{b:02x}\x07");
        }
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
                    let own = self.term.colors()[index];
                    if let Some(color) = own.or_else(|| default_color(index)) {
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

/// The background of a cell, and whether it is swapped with the text's color.
type Back = (Color, bool);

/// Rows and columns, each from the first to before the last, from 0.
struct Place {
    rows: (usize, usize),
    cols: (usize, usize),
}

impl Place {
    const fn cells(&self) -> usize {
        (self.rows.1 - self.rows.0) * (self.cols.1 - self.cols.0)
    }
}

/// As the agent counts, from 1.
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.rows.0 + 1)?;
        if self.rows.1 > self.rows.0 + 1 {
            write!(f, "-{}", self.rows.1)?;
        }
        write!(f, ":{}-{}", self.cols.0 + 1, self.cols.1)
    }
}

fn back_of(cell: &Cell) -> Back {
    let is_inverse = cell.flags.contains(Flags::INVERSE);
    (if is_inverse { cell.fg } else { cell.bg }, is_inverse)
}

fn name_of((color, is_inverse): Back) -> String {
    match color {
        Color::Spec(Rgb { r, g, b }) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(index) => format!("color {index}"),
        Color::Named(name) if (name as usize) < NAMED => format!("color {}", name as usize),
        Color::Named(_) if is_inverse => "inverse".to_owned(),
        Color::Named(_) => "default".to_owned(),
    }
}

/// What gives the next text the look of `cell`.
fn look_of(cell: &Cell) -> String {
    let mut look = String::from("\x1b[0");
    for (flag, number) in STYLES {
        if cell.flags.contains(flag) {
            let _ = write!(look, ";{number}");
        }
    }
    let line = cell.underline_color().map(|color| (LINE_COLOR, color));
    let colors = [(TEXT_COLOR, cell.fg), (BACK_COLOR, cell.bg)];
    for ([normal, bright, other], color) in colors.into_iter().chain(line) {
        let _ = match color {
            Color::Spec(Rgb { r, g, b }) => write!(look, ";{other}:2::{r}:{g}:{b}"),
            Color::Indexed(index) => write!(look, ";{other}:5:{index}"),
            Color::Named(name) => match name as usize {
                index @ 0..BRIGHT => write!(look, ";{}", normal + index),
                index @ BRIGHT..NAMED => write!(look, ";{}", bright + index - BRIGHT),
                // The user's own color of the text or behind it.
                _ => continue,
            },
        };
    }
    look.push('m');
    look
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
    fn a_redraw_shows_the_same_and_says_nothing_else() {
        let mut first = screen();
        first.feed(
            "\x1b]0;title\x07\x1b]52;c;aGk=\x07\x1b]4;1;#040506\x07\x1b]11;#010203\x07\
             a\x1b[1;3;31;48;5;21mb\x1b[0;2;7mc\x1b[0;4:3;58:2::1:2:3;94md 漢e\u{301}\
             \x1b[4;18Hend\x1b[0;8m\x1b[2;3Hx\x1b[6 q"
                .as_bytes(),
        );
        let redraw = first.redraw();
        for hostile in ["title", "]52", "]0;"] {
            assert!(!redraw.contains(hostile), "{redraw:?}");
        }
        let mut second = screen();
        assert_eq!(second.feed(redraw.as_bytes()), b"");
        assert_eq!(second.redraw(), redraw);
        assert!(redraw.contains("\x1b[6 q"));
        assert!(!screen().redraw().contains(" q"));
        assert_eq!(second.rows(), first.rows());
        assert_eq!(second.cursor(), first.cursor());
        for row in 0..4 {
            let cells = |screen: &Screen| screen.term.grid()[Line(row)][..].to_vec();
            assert_eq!(cells(&first), cells(&second));
        }
        first.feed(b"\x1b[?25l");
        assert!(!first.redraw().contains("\x1b[?25h"));
    }

    #[test]
    fn it_says_where_the_background_differs() {
        let mut screen = screen();
        assert_eq!(screen.backgrounds(), [""; 0]);
        screen.feed(b"\x1b[7mmenu\x1b[0m\x1b[2;3H\x1b[48;2;30;30;46mab\x1b[44mc\x1b[3;1H\x1b[48;2;30;30;46md");
        let places = ["inverse 1:1-4", "#1e1e2e 2:3-4 3:1-1", "color 4 2:5-5"];
        assert_eq!(screen.backgrounds(), places);
        screen.feed(b"\x1b[0m\x1b[2J\x1b[41m\x1b[1;2Hab\x1b[2;2Hab\x1b[3;2Hab");
        assert_eq!(screen.backgrounds(), ["color 1 1-3:2-3"]);
    }

    #[test]
    fn a_program_gets_back_the_color_it_chose() {
        let mut screen = screen();
        let answer = screen.feed(b"\x1b]11;#010203\x07\x1b]11;?\x07");
        assert!(answer.starts_with(b"\x1b]11;rgb:0101/0202/0303"));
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
