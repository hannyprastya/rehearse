//! Starting a program that outlives the one that started it: Rehearse's own
//! session host, left running by `rehearse session start`.

use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Keeps this process's standard input, output and error to itself: a program
/// it starts gets them only where it is handed them (Rust's `Stdio::inherit`
/// gives the child copies of its own), never as stray handles.
///
/// On Windows a process's standard handles are inheritable whenever its
/// caller passed them in as pipes, and every program it starts inherits every
/// inheritable handle. One that leaves a server behind (adb, finding none
/// running) would then hold this process's output open for as long as the
/// server runs, and whoever reads that output to its end (a shell's `| grep`,
/// a test's `.output()`, a CI step) would wait for it. Called first thing by
/// the `rehearse` binary. Nothing to do elsewhere: a child's standard streams
/// are its own, and Rust opens every other descriptor close-on-exec.
pub fn keep_standard_handles() {
    #[cfg(windows)]
    windows::keep_standard_handles();
}

/// Starts `program` in the background, its input empty and its output into
/// `log`, in a process group of its own, and out of the caller's job where
/// Windows allows it, so closing the caller's shell doesn't end it.
///
/// On Windows a new process inherits every handle its parent has marked
/// inheritable, and a process's own standard handles are inheritable
/// whenever its caller passed them in as pipes. A host that inherited them
/// would hold its caller's output pipe open for as long as it runs, and
/// whoever reads that pipe to its end (a shell's `| grep`, a test's
/// `.output()`) would wait for the session to end. So this process's own
/// standard handles are made not inheritable first.
pub fn spawn_detached(program: &Path, args: &[String], cwd: &Path, log: &File) -> std::io::Result<Child> {
    let make = || -> std::io::Result<Command> {
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log.try_clone()?);
        Ok(cmd)
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        windows::keep_standard_handles();
        let mut cmd = make()?;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        match cmd.spawn() {
            Ok(c) => Ok(c),
            // The caller's job forbids leaving it: stay in it.
            Err(_) => {
                let mut cmd = make()?;
                cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
                cmd.spawn()
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its standard streams are replaced in the child, and Rust opens every
        // other descriptor close-on-exec, so nothing of the caller's is held.
        let mut cmd = make()?;
        cmd.process_group(0);
        cmd.spawn()
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::os::windows::io::AsRawHandle;

    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: *mut core::ffi::c_void, mask: u32, flags: u32) -> i32;
    }

    /// Marks this process's standard input, output and error as not
    /// inheritable, so no process it starts from now on holds them.
    pub(super) fn keep_standard_handles() {
        let handles =
            [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
        for h in handles {
            if h.is_null() {
                continue;
            }
            // SAFETY: `h` is one of this process's own standard handles, taken
            // from the standard library, which keeps it open for the process's
            // life. SetHandleInformation only changes its inherit flag; a
            // handle that is not valid (a console that has gone) makes the call
            // fail, which is ignored: there is then nothing to inherit.
            unsafe {
                SetHandleInformation(h.cast(), HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}
