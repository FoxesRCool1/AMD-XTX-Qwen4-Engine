//! Lifetime of a server started by the bare terminal command.
use super::*;
use std::io::{ErrorKind, Read};
use std::net::Ipv4Addr;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

pub(super) struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            // SAFETY: this is our unreaped child. Its pid cannot be reused.
            unsafe { libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM) };
            for _ in 0..100 {
                if !matches!(self.0.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

async fn listening(port: u16) -> Result<bool> {
    match timeout(
        Duration::from_secs(2),
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)),
    )
    .await?
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => Ok(false),
        Err(e) => Err(e.into()),
    }
}

async fn validate(port: u16) -> Result<()> {
    // Use the harness's normal identity and capability checks before entering
    // raw mode. An unrelated listener must never receive a conversation.
    let engine = Backend::http_adapter(port, Some(backend::Format::Engine));
    timeout(Duration::from_secs(5), engine.config())
        .await
        .with_context(|| format!("127.0.0.1:{port} did not answer the engine check"))?
        .with_context(|| format!("127.0.0.1:{port} is not a compatible Crimson server"))?;
    Ok(())
}

pub(super) async fn connect(port: u16) -> Result<Option<Server>> {
    tokio::select! {
        _=signals::stop()=>bail!("engine startup cancelled"),
        result=timeout(Duration::from_secs(60),start(port))=>{
            result.context("engine startup timed out. Run crimson server to see diagnostics")?
        }
    }
}

async fn start(port: u16) -> Result<Option<Server>> {
    if listening(port).await? {
        validate(port).await?;
        return Ok(None);
    }
    let path = std::env::current_exe()?.with_file_name("crimson-server");
    eprintln!("Crimson · Starting local engine on 127.0.0.1:{port} …");
    let mut command = Command::new(&path);
    command
        .args([
            "--offline",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0);
    #[cfg(target_os = "linux")]
    {
        let parent = std::process::id();
        // SAFETY: only async-signal-safe system calls between fork and exec.
        // Also release the engine if the terminal process is killed abruptly.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(ErrorKind::Interrupted.into());
                }
                Ok(())
            });
        }
    }
    let mut server = Server(command.spawn().with_context(|| {
        format!(
            "cannot start {}. Install crimson-server beside crimson",
            path.display()
        )
    })?);
    let mut pipe = server
        .0
        .stderr
        .take()
        .context("missing engine diagnostics")?;
    // Drain throughout the session to avoid blocking the worker. Keep just
    // enough to explain a failed start. Never write prompts or logs to disk.
    let diagnostics = std::thread::Builder::new().spawn(move || {
        let mut buf = [0; 4096];
        let mut tail = Vec::new();
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            tail.drain(..tail.len().saturating_sub(8192));
        }
        tail
    })?;
    loop {
        if let Some(status) = server.0.try_wait()? {
            // Another launch may have won the bind race.
            if listening(port).await? {
                validate(port).await?;
                return Ok(None);
            }
            let tail = diagnostics.join().unwrap_or_default();
            let detail = ui::clean(&String::from_utf8_lossy(&tail));
            bail!(
                "local engine exited ({status}). Check crimson server --print-config.\n{}",
                detail.trim()
            );
        }
        if listening(port).await? {
            validate(port).await?;
            return Ok(Some(server));
        }
        sleep(Duration::from_millis(80)).await;
    }
}
