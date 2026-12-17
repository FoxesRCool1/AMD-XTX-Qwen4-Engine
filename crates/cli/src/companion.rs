//! Only launch a named companion installed next to this executable. Never search PATH.
use std::process::Command;

pub fn run() {
    let mut args = std::env::args_os().skip(1);
    let mut command = args.next();
    let offline = command.as_deref() == Some("--offline".as_ref());
    if offline {
        command = args.next();
    }
    let binary = match command.as_deref().and_then(|s| s.to_str()) {
        Some("server") => "crimson-server",
        Some("bench-env") if !offline => "bench-env",
        Some("bench-endpoint") if !offline => "bench-endpoint",
        _ => return,
    };
    let mut path = std::env::current_exe().unwrap_or_else(|e| super::fail(&e.to_string()));
    path.set_file_name(format!("{binary}{}", std::env::consts::EXE_SUFFIX));
    let mut child = Command::new(&path);
    if offline {
        child.arg("--offline");
    }
    child.args(args);
    #[cfg(unix)]
    let error = std::os::unix::process::CommandExt::exec(&mut child);
    #[cfg(not(unix))]
    let error = match child.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    };
    super::fail(&format!(
        "cannot start {}: {error}. Install {binary} beside crimson.",
        path.display()
    ));
}
