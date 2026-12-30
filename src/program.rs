//! A program that runs in a terminal of its own.

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, ioctl_tiocsctty, kill_process_group, setsid, waitid,
};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use rustix::termios::{Winsize, tcsetwinsize};

/// First argument of this program when it only starts another in a terminal.
pub const INSIDE: &str = "--inside";
/// Bytes read at once. Small, so that a few bytes that ask for much work are
/// followed by a look at the clock.
const READ_LEN: usize = 1024;
/// Reads that wait to be used. The program waits when there are more.
const MAX_WAITING: usize = 64;
/// Texts that wait until the program reads what came before them.
const MAX_UNREAD: usize = 16;

/// Time that a program gets to read one part of the keys before the next. Longer
/// than Vim waits for the rest of a key (100 ms).
const PART_PAUSE: Duration = Duration::from_millis(120);
/// Time between two looks at whether the program ended.
const LOOK_AGAIN: Duration = Duration::from_millis(5);

/// Columns and rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// Why reading stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    /// The reader has what it wanted.
    Found,
    /// The program said nothing for the quiet time.
    Quiet,
    /// The program was still busy at the limit.
    Limit,
    /// The program ended.
    Ended,
}

/// An open program. It ends when this is dropped, with all of its group. What
/// left the group on its own ends with the harness's sandbox.
#[derive(Debug)]
pub struct Program {
    child: Child,
    input: SyncSender<Vec<Vec<u8>>>,
    unread: Arc<AtomicUsize>,
    output: Receiver<Vec<u8>>,
}

impl Program {
    /// Starts `program` in a new terminal. `launcher` is this program, which
    /// takes the terminal in the new process and then becomes `program`.
    ///
    /// # Errors
    /// The terminal can't be opened, or this program can't start.
    pub fn open(launcher: &Path, program: &OsStr, args: &[String], size: Size) -> io::Result<Self> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let terminal = openpt(flags)?;
        grantpt(&terminal)?;
        unlockpt(&terminal)?;
        let name = ptsname(&terminal, Vec::new())?;
        tcsetwinsize(
            &terminal,
            Winsize {
                ws_row: size.rows,
                ws_col: size.cols,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        )?;
        let child = Command::new(launcher)
            .arg(INSIDE)
            .arg(OsString::from(name.to_string_lossy().into_owned()))
            .arg(program)
            .args(args)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            // Without it many programs write text beyond ASCII as codes.
            .env("LANG", "C.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let terminal = File::from(terminal);
        let output = read_all(terminal.try_clone()?);
        let unread = Arc::default();
        Ok(Self {
            child,
            input: write_all(terminal, Arc::clone(&unread)),
            unread,
            output,
        })
    }

    /// Sends `parts` as if they were typed, with a pause between them, and
    /// without waiting until the program reads them. `false` when too much
    /// waits already.
    #[must_use]
    pub fn send(&self, parts: Vec<Vec<u8>>) -> bool {
        if parts.iter().all(Vec::is_empty) {
            return true;
        }
        self.unread.fetch_add(1, Ordering::SeqCst);
        let sent = self.input.try_send(parts).is_ok();
        if !sent {
            self.unread.fetch_sub(1, Ordering::SeqCst);
        }
        sent
    }

    /// Whether keys are still on their way: the pauses take time, or the
    /// terminal is full of what the program doesn't read.
    #[must_use]
    pub fn is_sending(&self) -> bool {
        self.unread.load(Ordering::SeqCst) > 0
    }

    /// Passes what the program writes to `read`, until that says it has
    /// enough, or nothing comes for `quiet`, or `limit` is over. What `read`
    /// returns as an answer goes back to the program.
    pub fn read(
        &self,
        quiet: Duration,
        limit: Duration,
        mut read: impl FnMut(&[u8]) -> (bool, Vec<u8>),
    ) -> Pause {
        let until = Instant::now() + limit;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Pause::Limit;
            }
            match self.output.recv_timeout(quiet.min(left)) {
                Ok(bytes) => {
                    let (found, answer) = read(&bytes);
                    // One that ended or reads nothing needs no answer.
                    let _ = self.send(vec![answer]);
                    if found {
                        return Pause::Found;
                    }
                }
                Err(RecvTimeoutError::Timeout) if quiet <= left => return Pause::Quiet,
                Err(RecvTimeoutError::Timeout) => return Pause::Limit,
                Err(RecvTimeoutError::Disconnected) => return Pause::Ended,
            }
        }
    }

    /// How the program ended, once its terminal is closed. `None` when a
    /// signal ended it, or when it left its terminal and still runs after
    /// `limit`.
    #[must_use]
    pub fn exit_code(&self, limit: Duration) -> Option<i32> {
        let pid = self.pid()?;
        let until = Instant::now() + limit;
        // Only looks: until `Drop` collects the program, no other can get its
        // number, so the group that `Drop` ends is still this one.
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        loop {
            if let Some(status) = waitid(WaitId::Pid(pid), look).ok()? {
                return status.exit_status();
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    }

    fn pid(&self) -> Option<Pid> {
        i32::try_from(self.child.id()).ok().and_then(Pid::from_raw)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // The child leads its own group from its first moments on. Before
        // that only the child itself is there to end.
        if let Some(group) = self.pid() {
            let _ = kill_process_group(group, Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads `terminal` in a thread of its own, until nobody holds the program's
/// side.
fn read_all(mut terminal: File) -> Receiver<Vec<u8>> {
    let (sender, output) = sync_channel(MAX_WAITING);
    std::thread::spawn(move || {
        let mut buffer = [0; READ_LEN];
        loop {
            match terminal.read(&mut buffer) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                // A terminal that nobody holds reads as an error.
                Ok(0) | Err(_) => break,
                Ok(len) => {
                    if sender.send(buffer[..len].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    output
}

/// Writes to `terminal` in a thread of its own: a program that reads nothing
/// holds that thread and nobody else.
fn write_all(mut terminal: File, unread: Arc<AtomicUsize>) -> SyncSender<Vec<Vec<u8>>> {
    let (input, texts) = sync_channel::<Vec<Vec<u8>>>(MAX_UNREAD);
    std::thread::spawn(move || {
        for parts in texts {
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    std::thread::sleep(PART_PAUSE);
                }
                if terminal.write_all(part).is_err() {
                    return;
                }
            }
            unread.fetch_sub(1, Ordering::SeqCst);
        }
    });
    input
}

/// Takes the terminal at `args[0]` and becomes the program after it. Returns
/// only when that fails.
#[must_use]
pub fn become_program(args: &[OsString]) -> io::Error {
    let [terminal, program, args @ ..] = args else {
        return io::Error::other("needs a terminal and a program");
    };
    match take_terminal(terminal) {
        Ok(()) => Command::new(program).args(args).exec(),
        Err(err) => err,
    }
}

fn take_terminal(path: &OsStr) -> io::Result<()> {
    setsid()?;
    let terminal = OpenOptions::new().read(true).write(true).open(path)?;
    ioctl_tiocsctty(&terminal)?;
    dup2_stdin(&terminal)?;
    dup2_stdout(&terminal)?;
    dup2_stderr(&terminal)?;
    Ok(())
}
