//! Cancellable child operations owned by a native plugin, including output pumps.
use crate::plugin_lifecycle::Lease;
use std::io::{self, BufRead, BufReader, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn kill_tree(child: &mut Child) {
    kill_pid(child.id());
    let _ = child.kill();
}

pub fn output(command: Command, lease: &Lease, timeout: Option<Duration>) -> io::Result<Output> {
    run(command, lease, timeout, None)
}

pub fn stream(
    command: Command,
    lease: &Lease,
    log: impl Fn(&str, &str) + Send + Sync + 'static,
) -> io::Result<Output> {
    run(command, lease, None, Some(Arc::new(log)))
}

type Observer = Arc<dyn Fn(&str, &str) + Send + Sync>;
fn run(
    mut command: Command,
    lease: &Lease,
    timeout: Option<Duration>,
    observer: Option<Observer>,
) -> io::Result<Output> {
    if lease.cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Plugin stopped"));
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let pipe = |stream: Box<dyn Read + Send>, owned: Lease, kind: &'static str| {
        let observer = observer.clone();
        std::thread::spawn(move || {
            let _owned = owned;
            let mut bytes = Vec::new();
            let mut reader = BufReader::new(stream);
            loop {
                let mut line = Vec::new();
                if reader.read_until(b'\n', &mut line)? == 0 {
                    break;
                }
                if let Some(log) = &observer {
                    log(kind, String::from_utf8_lossy(&line).trim_end());
                }
                bytes.extend(line);
            }
            Ok::<_, io::Error>(bytes)
        })
    };
    let out = pipe(Box::new(stdout), lease.fork(), "stdout");
    let err = pipe(Box::new(stderr), lease.fork(), "stderr");
    let began = Instant::now();
    let status = loop {
        if lease.cancelled() {
            kill_tree(&mut child);
            let _ = child.wait();
            break Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Plugin stopped; operation cancelled",
            ));
        }
        if timeout.is_some_and(|limit| began.elapsed() >= limit) {
            kill_tree(&mut child);
            let _ = child.wait();
            break Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Operation timed out and was cancelled",
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => {
                kill_tree(&mut child);
                let _ = child.wait();
                break Err(error);
            }
        }
        lease.wait_cancelled(Duration::from_millis(40));
    };
    let stdout = out
        .join()
        .map_err(|_| io::Error::other("Output reader stopped"))?;
    let stderr = err
        .join()
        .map_err(|_| io::Error::other("Error reader stopped"))?;
    Ok(Output {
        status: status?,
        stdout: stdout?,
        stderr: stderr?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_lifecycle::Registry;
    use std::sync::Arc;
    #[test]
    fn disabling_a_plugin_kills_its_child_and_waits_for_output_readers() {
        let registry = Arc::new(Registry::new([("test.process".into(), true)]));
        let lease = registry.enter("test.process").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            #[cfg(windows)]
            let mut command = Command::new("ping");
            #[cfg(windows)]
            command.args(["-n", "30", "127.0.0.1"]);
            #[cfg(not(windows))]
            let mut command = Command::new("sleep");
            #[cfg(not(windows))]
            command.arg("30");
            let result = output(command, &lease, None).unwrap_err().kind();
            drop(lease);
            tx.send(result).unwrap();
        });
        // Wait until the child was actually spawned and both output readers
        // own leases, so this cannot pass by cancelling before process creation.
        let deadline = Instant::now() + Duration::from_secs(5);
        while registry.snapshot("test.process").unwrap().active < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let spawned = registry.snapshot("test.process").unwrap().active >= 3;
        registry.close("test.process").unwrap();
        assert!(
            spawned,
            "child and output readers must start before cancellation"
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            io::ErrorKind::Interrupted
        );
        worker.join().unwrap();
        assert_eq!(registry.snapshot("test.process").unwrap().status, "stopped");
        assert_eq!(registry.snapshot("test.process").unwrap().active, 0);
    }
}
