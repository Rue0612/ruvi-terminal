//! Programs in a real terminal, opened by the real launcher.

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use ruvi_terminal::program::{Pause, Program, Size};

const SIZE: Size = Size {
    cols: 100,
    rows: 28,
};
const QUIET: Duration = Duration::from_secs(5);
const LIMIT: Duration = Duration::from_secs(20);

fn sh(script: &str) -> Program {
    let launcher = Path::new(env!("CARGO_BIN_EXE_ruvi-terminal"));
    let args = ["-c".to_owned(), script.to_owned()];
    Program::open(launcher, OsStr::new("sh"), &args, SIZE).unwrap()
}

/// Reads until `text` was seen, and answers nothing.
fn wait_for(program: &Program, text: &str) -> (Pause, String) {
    let mut seen = String::new();
    let pause = program.read(QUIET, LIMIT, |bytes| {
        seen.push_str(&String::from_utf8_lossy(bytes));
        (seen.contains(text), Vec::new())
    });
    (pause, seen)
}

fn is_running(pid: &str) -> bool {
    // An ended process may stay in the list until its new parent looks.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

fn wait_for_end(pid: &str) {
    let until = Instant::now() + LIMIT;
    while is_running(pid) {
        assert!(Instant::now() < until, "{pid} is still there");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_program_has_a_terminal_of_the_size_and_gets_keys() {
    let program = sh("stty size; : </dev/tty && read -r x && echo got $x; exit 3");
    let (pause, seen) = wait_for(&program, "28 100");
    assert_eq!(pause, Pause::Found, "{seen}");
    assert!(program.send(vec![b"key\r".to_vec()]));
    assert_eq!(wait_for(&program, "got key").0, Pause::Found);
    assert_eq!(wait_for(&program, "never").0, Pause::Ended);
    assert_eq!(program.exit_code(LIMIT), Some(3));
}

#[test]
fn an_answer_goes_back_to_the_program() {
    let program = sh("stty raw -echo; printf ask; head -c 3; sleep 60");
    let mut seen = String::new();
    let pause = program.read(QUIET, LIMIT, |bytes| {
        seen.push_str(&String::from_utf8_lossy(bytes));
        let asked = seen == "ask";
        (
            seen == "askyes",
            if asked { b"yes".to_vec() } else { Vec::new() },
        )
    });
    assert_eq!((pause, seen.as_str()), (Pause::Found, "askyes"));
}

#[test]
fn reading_stops_when_it_is_quiet_or_never_is() {
    let short = Duration::from_millis(300);
    let program = sh("echo hi; sleep 60");
    assert_eq!(
        program.read(short, LIMIT, |_| (false, vec![])),
        Pause::Quiet
    );
    let program = sh("while :; do echo hi; done");
    assert_eq!(
        program.read(QUIET, short, |_| (false, vec![])),
        Pause::Limit
    );
}

#[test]
fn closing_ends_the_program_and_what_it_started() {
    let program = sh("trap '' HUP TERM; sleep 60 & echo pid $! end; wait");
    let (_, seen) = wait_for(&program, "end");
    let pid = seen.split_whitespace().nth(1).unwrap().to_owned();
    drop(program);
    wait_for_end(&pid);
}

#[test]
fn a_program_that_only_left_its_terminal_is_not_waited_for() {
    let program = sh("exec sleep 60 </dev/null >/dev/null 2>&1");
    assert_eq!(wait_for(&program, "never").0, Pause::Ended);
    let start = Instant::now();
    assert_eq!(program.exit_code(Duration::from_millis(100)), None);
    assert!(start.elapsed() < LIMIT);
}

/// Its number must stay taken, or `Drop` could end a group of someone else.
#[test]
fn asking_how_it_ended_keeps_its_group_to_end() {
    let program = sh(
        "trap '' HUP TERM; (exec sleep 60 </dev/null >/dev/null 2>&1) & \
        echo pid $! end; exit 3",
    );
    let (_, seen) = wait_for(&program, "end");
    let pid = seen.split_whitespace().nth(1).unwrap().to_owned();
    assert_eq!(program.exit_code(LIMIT), Some(3));
    assert_eq!(program.exit_code(LIMIT), Some(3));
    assert!(is_running(&pid));
    drop(program);
    wait_for_end(&pid);
}

#[test]
fn a_program_that_reads_nothing_holds_nobody_up() {
    let program = sh("stty raw -echo; echo ready; sleep 60");
    wait_for(&program, "ready");
    let start = Instant::now();
    assert!(program.send(vec![b"a".to_vec()]));
    while program.send(vec![vec![b'a'; 4096]]) {}
    assert!(program.is_sending());
    drop(program);
    assert!(start.elapsed() < LIMIT);
}

#[test]
fn a_program_that_is_not_there_says_so() {
    let launcher = Path::new(env!("CARGO_BIN_EXE_ruvi-terminal"));
    let program = Program::open(launcher, OsStr::new("/no/such"), &[], SIZE).unwrap();
    let (pause, seen) = wait_for(&program, "No such file");
    assert_eq!(pause, Pause::Found, "{seen}");
}
