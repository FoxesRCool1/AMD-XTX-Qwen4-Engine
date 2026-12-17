//! Output that cannot be written must not end a program in the middle of its work.
//!
//! The macros of the standard library panic when the disk behind a log file is full or the reader of a pipe
//! has gone. In the server that ended the engine thread, and with it all inference until a restart.
//! A crate takes these instead and keeps its calls as they are:
//!
//! ```ignore
//! #[cfg(not(test))] // unit tests keep the captured output of the standard library
//! #[macro_use(eprintln)]
//! extern crate stdio;
//! ```

/// For logs and messages. A line that cannot be written is left out.
#[macro_export]
macro_rules! eprintln {
    ($($text:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr(), $($text)*);
    }};
}

/// For the result of a command that only reads. See [`written`].
#[macro_export]
macro_rules! println {
    ($($text:tt)*) => {{
        use ::std::io::Write as _;
        $crate::written(::std::writeln!(::std::io::stdout(), $($text)*))
    }};
}

/// Ends the program with exit code 2 if its output is lost. A reader that has gone, as in `| head`, needs no
/// message.
pub fn written(result: std::io::Result<()>) {
    if let Err(e) = result {
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            eprintln!("cannot write the output: {e}");
        }
        std::process::exit(2)
    }
}
