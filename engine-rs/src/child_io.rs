use std::{io, process::Stdio};
use tokio::process::{Child, Command};

pub(crate) fn spawn(command: &mut Command) -> io::Result<Child> {
    // Terminal Ctrl+C belongs to the engine. It terminates and waits for its own
    // direct child; never signal a process found by port or process name.
    #[cfg(unix)]
    command.process_group(0);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
}

pub(crate) async fn reap(slot: &mut Option<Child>) -> io::Result<()> {
    if let Some(child) = slot {
        // Tokio's kill sends SIGKILL and waits, also accepting an already exited
        // child. Keep it in the slot until reaped even if this future is dropped.
        child.kill().await?;
        *slot = None;
    }
    Ok(())
}
