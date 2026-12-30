//! Pictures from the real programs. Skipped where they aren't installed,
//! unless `RUVI_REQUIRE_ALL_TESTS` is set, as in CI.

use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::{env, fs};

const PROGRAMS: [&str; 3] = ["Xvfb", "alacritty", "ffmpeg"];
const COLS: usize = 100;
const ROWS: usize = 28;
/// What would spoil a picture, had the user set it.
const SETTINGS: &str = "\
    no_such_setting = true\n\
    [window]\n\
    padding = { x = 30, y = 30 }\n\
    position = { x = 50, y = 50 }\n\
    opacity = 0.5\n\
    startup_mode = 'Maximized'\n\
    [cursor.style]\n\
    shape = 'Block'\n\
    blinking = 'Always'\n\
    [colors.primary]\n\
    background = '#102030'\n\
    foreground = '#d0d0d0'\n\
    [colors.cursor]\n\
    cursor = '#00ff00'\n\
    [colors.normal]\n\
    blue = '#4060ff'\n";

fn is_there(program: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// Whether the test can run. Says why not.
fn can_draw() -> bool {
    let missing = PROGRAMS.iter().find(|program| !is_there(program));
    let Some(missing) = missing else { return true };
    assert!(
        env::var_os("RUVI_REQUIRE_ALL_TESTS").is_none(),
        "{missing} is missing"
    );
    eprintln!("skipped: {missing} is missing");
    false
}

/// A home with settings, and a directory for files, which go away at the end.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let name = format!("{name}-{}", std::process::id());
        let home = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
        let settings = home.0.join(".config/alacritty");
        fs::create_dir_all(&settings).unwrap();
        fs::create_dir_all(home.0.join("tmp")).unwrap();
        fs::write(settings.join("alacritty.toml"), SETTINGS).unwrap();
        home
    }

    fn draw(&self, text: &str, path: Option<&Path>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ruvi-terminal"));
        command
            .arg("--picture")
            .env("HOME", &self.0)
            .env("TMPDIR", self.0.join("tmp"))
            .env_remove("XDG_CONFIG_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = path {
            command.env("PATH", path);
        }
        let mut child = command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        drop(input);
        child.wait_with_output().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The colors of a PNG in base64, three bytes for each pixel, and its width.
fn pixels(png: &[u8]) -> (Vec<u8>, usize) {
    let mut decode = Command::new("base64")
        .args(["-d"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    decode.stdin.take().unwrap().write_all(png).unwrap();
    let mut raw = Vec::new();
    decode.stdout.take().unwrap().read_to_end(&mut raw).unwrap();
    decode.wait().unwrap();
    // The width is the first number of the first part.
    let width = u32::from_be_bytes(raw[16..20].try_into().unwrap());
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "png_pipe", "-i", "pipe:0"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    ffmpeg.stdin.take().unwrap().write_all(&raw).unwrap();
    let mut pixels = Vec::new();
    let mut output = ffmpeg.stdout.take().unwrap();
    output.read_to_end(&mut pixels).unwrap();
    ffmpeg.wait().unwrap();
    (pixels, width as usize)
}

#[test]
fn it_looks_as_the_user_set_it() {
    if !can_draw() {
        return;
    }
    let home = Home::new("look");
    let text = "\x1b[1;1H\x1b[44m  \x1b[48;2;200;10;20m  \x1b[0m\x1b[28;100H\x1b[?25h";
    let drawn = home.draw(text, None);
    let why = String::from_utf8_lossy(&drawn.stderr);
    assert!(drawn.status.success(), "{why}");
    let (pixels, width) = pixels(&drawn.stdout);
    let height = pixels.len() / 3 / width;
    assert_eq!((width % COLS, height % ROWS), (0, 0), "{width}x{height}");
    let (cell_width, cell_height) = (width / COLS, height / ROWS);
    let color = |row: usize, col: usize| {
        let (x, y) = (
            col * cell_width + cell_width / 2,
            row * cell_height + cell_height / 2,
        );
        let start = (y * width + x) * 3;
        <[u8; 3]>::try_from(&pixels[start..start + 3]).unwrap()
    };
    assert_eq!(color(0, 0), [0x40, 0x60, 0xff], "the user's blue");
    assert_eq!(color(0, 3), [200, 10, 20], "the program's red");
    assert_eq!(color(5, 5), [0x10, 0x20, 0x30], "the user's background");
    assert_eq!(color(27, 99), [0, 0xff, 0], "the user's cursor");
}

/// Files of an earlier picture don't stand for a window that never came.
#[test]
fn a_terminal_that_ends_is_no_picture() {
    if !can_draw() {
        return;
    }
    let home = Home::new("ends");
    fs::write(home.0.join("tmp/area"), "80 28").unwrap();
    let broken = home.0.join("alacritty");
    fs::write(&broken, "#!/bin/sh\necho 'no display' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o755)).unwrap();
    let mut path = home.0.clone().into_os_string();
    path.push(":");
    path.push(env::var_os("PATH").unwrap());
    let drawn = home.draw("x", Some(Path::new(&path)));
    assert!(!drawn.status.success());
    let why = String::from_utf8_lossy(&drawn.stderr);
    assert!(why.ends_with("showed anything: no display\n"), "{why}");
}

#[test]
fn an_empty_screen_is_a_picture_too() {
    if !can_draw() {
        return;
    }
    let drawn = Home::new("empty").draw("\x1b[?25l", None);
    let why = String::from_utf8_lossy(&drawn.stderr);
    assert!(drawn.status.success(), "{why}");
    let (pixels, _) = pixels(&drawn.stdout);
    let (pixels, _) = pixels.as_chunks::<3>();
    assert!(pixels.iter().all(|pixel| *pixel == [0x10, 0x20, 0x30]));
}

#[test]
fn a_missing_program_is_named() {
    let home = Home::new("missing");
    let drawn = home.draw("x", Some(&home.0));
    assert!(!drawn.status.success());
    assert_eq!(drawn.stdout, [] as [u8; 0]);
    let why = String::from_utf8_lossy(&drawn.stderr);
    assert!(why.starts_with("the user has to install `Xvfb`"), "{why}");
}
