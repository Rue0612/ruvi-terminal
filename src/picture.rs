//! A picture of a screen as the user would see it: their own Alacritty shows
//! it on a display that only exists in memory.
//!
//! The harness starts this program with [`PICTURE`] in a sandbox for that
//! alone, which has the look of the user's terminal and not the project (its
//! decision 0120). What comes in is hostile, so it goes through [`Screen`]
//! again, and Alacritty only gets what that read.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::termios::{OptionalActions, tcgetattr, tcgetwinsize, tcsetattr};

use crate::base64;
use crate::frame::{Area, Frame, find};
use crate::screen::Screen;
use crate::tool::SIZE;

/// First argument when the harness wants a picture.
pub const PICTURE: &str = "--picture";
/// First argument when this program only fills Alacritty's window.
pub const SHOW: &str = "--show";
/// Longest text that is drawn.
const MAX_INPUT: u64 = 1024 * 1024;
/// Width and height of the display: room for a big font.
const DISPLAY: (u32, u32) = (4096, 2304);
/// Longest wait for the window with everything in it.
const WINDOW_LIMIT: Duration = Duration::from_secs(10);
/// A window that stays the same for this long is done drawing.
const STILL: Duration = Duration::from_millis(80);
/// Longest wait for a window of one color only: it may be all there is.
const BLANK_LIMIT: Duration = Duration::from_secs(1);
/// The file with what to show.
const TO_SHOW: &str = "screen";
/// The file that says how big the window is, once all is there.
const AREA: &str = "area";
/// The file with what Alacritty complains about.
const COMPLAINTS: &str = "complaints";
/// Time between two looks.
const LOOK_AGAIN: Duration = Duration::from_millis(10);
/// Asks the terminal where the cursor is. The answer comes once it read
/// everything before.
const ASK: &[u8] = b"\x1b[6n";
/// How that answer ends.
const ANSWER_END: u8 = b'R';

/// What Alacritty needs besides the user's settings: the size of the agent's
/// terminal, nothing around the text, and the look of a window in use.
const SETTINGS: &[&str] = &[
    "window.position={x=0,y=0}",
    "window.padding={x=0,y=0}",
    "window.dynamic_padding=false",
    "window.decorations='None'",
    "window.startup_mode='Windowed'",
    "window.opacity=1.0",
    "cursor.unfocused_hollow=false",
    "cursor.style.blinking='Never'",
];

/// A program that ends when this is dropped.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Draws what `input` has and writes it to `output`, a PNG in base64.
/// `launcher` is this program.
///
/// # Errors
/// What went wrong, for the agent and the user.
pub fn draw(
    launcher: &Path,
    input: impl io::Read,
    mut output: impl io::Write,
) -> Result<(), String> {
    let mut text = Vec::new();
    let read = input.take(MAX_INPUT).read_to_end(&mut text);
    read.map_err(|err| format!("nothing to draw: {err}"))?;
    let mut screen = Screen::new(SIZE);
    screen.feed(&text);
    let dir = std::env::temp_dir();
    let broken = |err: io::Error| format!("can't draw: {err}");
    fs::write(dir.join(TO_SHOW), screen.redraw()).map_err(broken)?;
    // One from before would stand for a window that isn't there.
    if let Err(err) = fs::remove_file(dir.join(AREA))
        && err.kind() != io::ErrorKind::NotFound
    {
        return Err(broken(err));
    }

    let (_display, name) = open_display(&dir)?;
    let mut window = open_window(launcher, &dir, &name)?;
    let area = wait_for_window(&mut window, &dir)?;
    let frame = wait_for_picture(&dir, area)?;
    check_running(&mut window, &dir)?;
    let png = to_png(&frame)?;
    writeln!(output, "{}", base64::encode(&png)).map_err(broken)
}

/// Shows the file `screen` of `dir` in the terminal that this runs in, and
/// writes how big the window is once all is there. Stays until it is killed.
///
/// # Errors
/// The terminal or a file doesn't work.
pub fn show(dir: &Path) -> io::Result<()> {
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut raw = tcgetattr(&input)?;
    raw.make_raw();
    tcsetattr(&input, OptionalActions::Now, &raw)?;
    output.write_all(&fs::read(dir.join(TO_SHOW))?)?;
    output.write_all(ASK)?;
    output.flush()?;
    let mut answer = Vec::new();
    input.read_until(ANSWER_END, &mut answer)?;
    let size = tcgetwinsize(&input)?;
    // In one step, so nobody reads half of it.
    let part = dir.join("area.part");
    let numbers = [size.ws_col, size.ws_row, size.ws_xpixel, size.ws_ypixel];
    fs::write(&part, numbers.map(|number| number.to_string()).join(" "))?;
    fs::rename(part, dir.join(AREA))?;
    loop {
        std::thread::park();
    }
}

fn open_display(dir: &Path) -> Result<(Running, String), String> {
    let (width, height) = DISPLAY;
    let mut command = Command::new("Xvfb");
    // It says its number on standard output once it is ready.
    command
        .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0"])
        .arg(format!("{width}x{height}x24"))
        .arg("-fbdir")
        .arg(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut display = start(&mut command, "Xvfb", "the hidden display")?;
    let mut number = String::new();
    let output = display.0.stdout.take().map(BufReader::new);
    let read = output.map(|mut output| output.read_line(&mut number));
    match (read, number.trim().parse::<u32>()) {
        (Some(Ok(_)), Ok(number)) => Ok((display, format!(":{number}"))),
        _ => Err("Xvfb, the hidden display, didn't start".to_owned()),
    }
}

fn open_window(launcher: &Path, dir: &Path, display: &str) -> Result<Running, String> {
    let complaints = fs::File::create(dir.join(COMPLAINTS));
    let complaints = complaints.map_err(|err| format!("can't draw: {err}"))?;
    let mut options: Vec<OsString> = SETTINGS.iter().map(OsString::from).collect();
    options.push(
        format!(
            "window.dimensions={{columns={},lines={}}}",
            SIZE.cols, SIZE.rows
        )
        .into(),
    );
    let mut command = Command::new("alacritty");
    // Its warnings, such as an old setting, would take rows of the window.
    command.arg("-qq");
    for option in options {
        command.arg("-o").arg(option);
    }
    command
        .arg("-e")
        .args([launcher.as_os_str(), SHOW.as_ref(), dir.as_os_str()])
        .env("DISPLAY", display)
        .env_remove("WAYLAND_DISPLAY")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .env("WINIT_X11_SCALE_FACTOR", "1")
        .env("XDG_CACHE_HOME", dir)
        .stdout(Stdio::null())
        .stderr(complaints);
    start(&mut command, "alacritty", "the terminal")
}

fn start(command: &mut Command, name: &str, what: &str) -> Result<Running, String> {
    let child = command.spawn();
    child.map(Running).map_err(|err| missing(name, what, &err))
}

fn missing(name: &str, what: &str, err: &io::Error) -> String {
    if err.kind() == io::ErrorKind::NotFound {
        format!("the user has to install `{name}`, {what}, with the system's package manager")
    } else {
        format!("`{name}` can't start: {err}")
    }
}

/// Waits until the window has everything, and gives the part of the display
/// that it covers.
fn wait_for_window(window: &mut Running, dir: &Path) -> Result<Area, String> {
    let until = Instant::now() + WINDOW_LIMIT;
    loop {
        if let Ok(size) = fs::read_to_string(dir.join(AREA)) {
            return area_of(&size);
        }
        check_running(window, dir)?;
        if Instant::now() >= until {
            return Err("alacritty shows nothing".to_owned());
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// Reads what [`show`] wrote: columns, rows, width and height.
fn area_of(size: &str) -> Result<Area, String> {
    let numbers: Result<Vec<usize>, _> = size.split(' ').map(str::parse).collect();
    match numbers.as_deref() {
        Ok(&[cols, rows, width, height])
            if (cols, rows) == (SIZE.cols.into(), SIZE.rows.into()) =>
        {
            Ok(Area { width, height })
        }
        _ => Err(format!(
            "alacritty opened a window of another size: `{size}`"
        )),
    }
}

/// Refuses a picture without its window.
fn check_running(window: &mut Running, dir: &Path) -> Result<(), String> {
    if matches!(window.0.try_wait(), Ok(None)) {
        return Ok(());
    }
    let said = fs::read(dir.join(COMPLAINTS)).unwrap_or_default();
    Err(why_it_ended(&String::from_utf8_lossy(&said)))
}

/// Alacritty's last words are why it ended.
fn why_it_ended(said: &str) -> String {
    let ended = "alacritty ended before it showed anything";
    // A crash ends with a note for developers.
    let mut lines = said.lines().map(str::trim).rev();
    let last = lines.find(|line| !line.is_empty() && !line.starts_with("note:"));
    last.map_or_else(|| ended.to_owned(), |last| format!("{ended}: {last}"))
}

/// Reads the display until the window is done drawing.
fn wait_for_picture(dir: &Path, area: Area) -> Result<Frame, String> {
    let file: PathBuf = dir.join("Xvfb_screen0");
    let look = || {
        let screen = fs::read(&file).map_err(|err| format!("the display can't be read: {err}"))?;
        find(&screen, area)
    };
    let started = Instant::now();
    let mut frame = look()?;
    let mut since = Instant::now();
    loop {
        let is_whole = !frame.is_blank() || started.elapsed() >= BLANK_LIMIT;
        if since.elapsed() >= STILL && is_whole {
            return Ok(frame);
        }
        if started.elapsed() >= WINDOW_LIMIT {
            return Err("the window never rests".to_owned());
        }
        std::thread::sleep(LOOK_AGAIN);
        let now = look()?;
        if now != frame {
            (frame, since) = (now, Instant::now());
        }
    }
}

fn to_png(frame: &Frame) -> Result<Vec<u8>, String> {
    let size = format!("{}x{}", frame.area.width, frame.area.height);
    let mut command = Command::new("ffmpeg");
    command
        .args(["-v", "error", "-f", "rawvideo", "-pixel_format", "bgr0"])
        .args(["-video_size", &size, "-i", "pipe:0"])
        .args(["-frames:v", "1", "-pix_fmt", "rgb24"])
        .args(["-c:v", "png", "-f", "image2pipe", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut ffmpeg = start(&mut command, "ffmpeg", "which writes the picture")?;
    let failed = |err: io::Error| format!("ffmpeg can't write the picture: {err}");
    let (input, output) = (ffmpeg.0.stdin.take(), ffmpeg.0.stdout.take());
    let (Some(mut input), Some(mut output)) = (input, output) else {
        return Err("ffmpeg has no pipes".to_owned());
    };
    let mut png = Vec::new();
    // It writes only after it read all, so one can follow the other.
    input.write_all(&frame.pixels).map_err(failed)?;
    drop(input);
    output.read_to_end(&mut png).map_err(failed)?;
    let ended = ffmpeg.0.wait().map_err(failed)?;
    if ended.success() && !png.is_empty() {
        Ok(png)
    } else {
        Err("ffmpeg wrote no picture".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{area_of, why_it_ended};

    #[test]
    fn a_window_of_another_size_is_refused() {
        let area = area_of("100 28 900 504").unwrap();
        assert_eq!((area.width, area.height), (900, 504));
        for wrong in ["100 26 900 468", "100 28 900", ""] {
            area_of(wrong).unwrap_err();
        }
    }

    #[test]
    fn the_last_words_of_the_terminal_say_why_it_ended() {
        let ended = "alacritty ended before it showed anything";
        assert_eq!(why_it_ended("\n"), ended);
        let why = why_it_ended("[warn] old setting\nError: no display\nnote: more\n\n");
        assert_eq!(why, format!("{ended}: Error: no display"));
    }
}
