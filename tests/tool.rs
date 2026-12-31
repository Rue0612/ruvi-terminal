//! The actions of an agent, on real programs that a project built.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ruvi_terminal::tool::Tool;
use serde_json::{Value, json};

/// A target directory with programs in it, which goes away at the end.
struct Project {
    target: PathBuf,
}

impl Project {
    /// `name` and the process keep tests that run together apart.
    fn new(name: &str, programs: &[(&str, &str)]) -> Self {
        let target =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(target.join("debug")).unwrap();
        let project = Self { target };
        for (name, script) in programs {
            project.build(&format!("debug/{name}"), script);
        }
        project
    }

    fn build(&self, path: &str, script: &str) {
        let path = self.target.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn tool(&self) -> Tool {
        let launcher = env!("CARGO_BIN_EXE_ruvi-terminal").into();
        Tool::new(launcher, Some(self.target.clone()))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.target);
    }
}

fn said(tool: &mut Tool, arguments: &Value) -> String {
    tool.call(arguments).unwrap().text
}

#[test]
fn an_agent_opens_presses_sees_and_closes() {
    let ask = "printf 'top\\n\\nname? '; read -r name; echo hi $name; read -r end";
    let project = Project::new("walk", &[("ask", ask)]);
    let mut tool = project.tool();
    let screen = said(&mut tool, &json!({"action": "open", "program": "ask"}));
    assert_eq!(screen, "1|top\n3|name?\nCursor: row 3, column 7");
    let keys = json!({"action": "keys", "keys": "Rue<CR>", "wait_for": "hi Rue"});
    let changes = said(&mut tool, &keys);
    assert_eq!(changes, "3|name? Rue\n4|hi Rue\nCursor: row 5, column 1");
    let screen = said(&mut tool, &json!({"action": "screen"}));
    assert_eq!(
        screen,
        "1|top\n3|name? Rue\n4|hi Rue\nCursor: row 5, column 1"
    );
    assert_eq!(said(&mut tool, &json!({"action": "close"})), "Closed.");
    assert!(tool.call(&json!({"action": "screen"})).is_err());
}

/// Often the only sign of what is selected.
#[test]
fn a_change_of_background_alone_is_told() {
    let menu = "printf '\\033[7mone\\033[0m\\r\\ntwo'; read -r x; \
                printf '\\033[Hone\\r\\n\\033[7mtwo\\033[0m'; read -r end";
    let project = Project::new("menu", &[("menu", menu)]);
    let mut tool = project.tool();
    let screen = said(&mut tool, &json!({"action": "open", "program": "menu"}));
    assert!(screen.contains("\nBackground: inverse 1:1-3\n"), "{screen}");
    let changes = said(&mut tool, &json!({"action": "keys", "keys": "<CR>"}));
    assert!(
        changes.contains("\nBackground: inverse 2:1-3\n"),
        "{changes}"
    );
}

#[test]
fn a_picture_is_asked_for_with_what_the_screen_shows() {
    let title = "printf '\\033]0;title\\007\\033[31mred'; read -r end";
    let project = Project::new("picture", &[("red", title)]);
    let mut tool = project.tool();
    let picture = json!({"action": "picture"});
    assert!(tool.call(&picture).is_err());
    said(&mut tool, &json!({"action": "open", "program": "red"}));
    let answer = tool.call(&picture).unwrap();
    assert_eq!(answer.text, "The screen as the user sees it.");
    let to_draw = answer.picture.unwrap();
    assert!(to_draw.contains("\u{1b}[0;31mred"), "{to_draw:?}");
    assert!(!to_draw.contains("title"));
}

#[test]
fn arguments_reach_the_program_as_they_are() {
    let project = Project::new("args", &[("say", "printf '[%s]' \"$@\"; read -r end")]);
    let open = json!({"action": "open", "program": "say", "args": ["a b", "$HOME", "--inside"]});
    let screen = said(&mut project.tool(), &open);
    assert!(screen.starts_with("1|[a b][$HOME][--inside]\n"), "{screen}");
}

#[test]
fn a_text_that_comes_late_is_waited_for() {
    let slow = "echo start; read -r x; echo working; sleep 1; echo finished; sleep 60";
    let project = Project::new("late", &[("slow", slow)]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "slow"}));
    let keys = json!({"action": "keys", "keys": "<CR>", "wait_for": "finished"});
    assert!(said(&mut tool, &keys).contains("|finished\n"));
}

/// The old text goes away and the same one comes back later.
#[test]
fn a_text_that_was_there_before_is_not_enough() {
    let again = "printf ready; read -r x; printf '\\033[2J\\033[Hbusy'; sleep 1; \
                 printf '\\033[2J\\033[Hready again'; sleep 60";
    let project = Project::new("again", &[("again", again)]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "again"}));
    let keys = json!({"action": "keys", "keys": "<CR>", "wait_for": "ready"});
    assert!(said(&mut tool, &keys).starts_with("1|ready again\n"));
}

#[test]
fn a_program_that_never_rests_is_shown_anyway() {
    let spin = "i=0; while :; do i=$((i+1)); printf '\\rspin %s' $i; sleep 0.05; done";
    let project = Project::new("busy", &[("spin", spin)]);
    let open = json!({"action": "open", "program": "spin", "wait_for": "spin 3"});
    let start = Instant::now();
    let screen = said(&mut project.tool(), &open);
    assert!(
        screen.starts_with("The screen still changes.\n1|spin "),
        "{screen}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_end_of_a_program_is_told_once() {
    let project = Project::new("end", &[("bye", "echo bye; read -r x; exit 3")]);
    let mut tool = project.tool();
    let open = json!({"action": "open", "program": "bye"});
    said(&mut tool, &open);
    let end = said(&mut tool, &json!({"action": "keys", "keys": "<CR>"}));
    assert_eq!(
        end,
        "The program ended with code 3. Its last screen:\n1|bye"
    );
    let after = tool.call(&json!({"action": "keys", "keys": "x"}));
    assert_eq!(after.unwrap_err(), "no program is open; open one first");
}

/// It ends between two calls, so the keys have nowhere to go.
#[test]
fn keys_after_the_end_say_that_it_ended() {
    let project = Project::new("gone", &[("gone", "echo bye; sleep 1")]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "gone"}));
    std::thread::sleep(Duration::from_millis(1500));
    let end = said(&mut tool, &json!({"action": "keys", "keys": "x"}));
    assert!(end.starts_with("The program ended with code 0."), "{end}");
}

#[test]
fn a_program_that_reads_no_keys_is_told() {
    let deaf = "stty raw -echo; echo deaf; sleep 60";
    let project = Project::new("deaf", &[("deaf", deaf)]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "deaf"}));
    let keys = json!({"action": "keys", "keys": "a".repeat(4096)});
    // The system keeps some keys for the program: 64 KiB on Linux.
    let is_told = (0..40)
        .any(|_| said(&mut tool, &keys).starts_with("The program didn't get all keys yet.\n"));
    assert!(is_told);
}

/// Bytes that come together after `Esc` mean `Alt`, so a program must be able
/// to read `Esc` alone.
#[test]
fn escape_reaches_the_program_before_the_next_key() {
    let read = "stty raw -echo; echo; dd bs=64 count=1 2>/dev/null | wc -c; sleep 60";
    let project = Project::new("escape", &[("read", read)]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "read"}));
    let changes = said(
        &mut tool,
        &json!({"action": "keys", "keys": "a<Esc>:w<CR>"}),
    );
    assert!(changes.starts_with("2|2\n"), "{changes}");
}

/// Its pauses take longer than a screen needs to count as quiet.
#[test]
fn an_answer_waits_until_all_keys_are_sent() {
    let project = Project::new("many", &[("cat", "stty raw -echo; echo ready; cat")]);
    let mut tool = project.tool();
    said(&mut tool, &json!({"action": "open", "program": "cat"}));
    let keys = format!("{}end", "<Esc>".repeat(5));
    let changes = said(&mut tool, &json!({"action": "keys", "keys": keys}));
    assert!(changes.contains("nd\n"), "{changes}");
}

#[test]
fn the_newest_build_is_opened() {
    let project = Project::new("newest", &[("app", "echo old; sleep 60")]);
    project.build("release/app", "echo new; sleep 60");
    let old = fs::File::open(project.target.join("debug/app")).unwrap();
    old.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    let open = json!({"action": "open", "program": "app"});
    assert!(said(&mut project.tool(), &open).starts_with("1|new\n"));
}

#[test]
fn only_programs_of_the_project_are_opened() {
    let project = Project::new("names", &[("app", "true"), ("app.d", "true")]);
    fs::write(project.target.join("debug/notes"), "text").unwrap();
    symlink("/no/such", project.target.join("debug/broken")).unwrap();
    let mut tool = project.tool();
    let mut refused = |program| {
        let open = json!({"action": "open", "program": program});
        tool.call(&open).unwrap_err()
    };
    for name in ["vim", "notes", "broken"] {
        assert!(refused(name).ends_with("open one of these: app"), "{name}");
    }
    for name in ["", "..", "/bin/sh", "../debug/app"] {
        assert!(refused(name).starts_with("`program` is the name"), "{name}");
    }
}

#[test]
fn a_wrong_call_says_what_is_wrong() {
    let project = Project::new("wrong", &[]);
    let mut tool = project.tool();
    let cases = [
        (
            json!({}),
            "`action` is open, keys, screen, picture or close",
        ),
        (json!({"action": "open"}), "open needs `program`"),
        (
            json!({"action": "open", "program": 1}),
            "`program` must be a text",
        ),
        (
            json!({"action": "open", "program": "a", "args": [1]}),
            "`args` must be a list of texts",
        ),
        (
            json!({"action": "open", "program": "a", "keys": "x"}),
            "open takes no `keys`",
        ),
        (
            json!({"action": "close"}),
            "no program is open; open one first",
        ),
    ];
    for (call, message) in cases {
        assert_eq!(tool.call(&call).unwrap_err(), message);
    }
}
