// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 2026 evan authors
//! The `evan` binary: read a command line, run it, write two streams, set an exit code.
//!
//! All the work is in [`evan_cli`], which returns strings rather than printing them so that a
//! test can read the same report a person does. What is left here is the four things a binary
//! has to do that a library cannot: ask the operating system for arguments, choose a status,
//! and notice when standard output is a closed pipe instead of a terminal.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let outcome = evan_cli::run(&words);
    // Written by hand rather than with `println!` because a report to a pipe can fail -
    // `evan dump big.eva | head` is a normal thing to do, and the panic a `println!` raises
    // when `head` hangs up is a bug report against this program.
    let written = write_all(&mut std::io::stdout(), &outcome.out)
        .and_then(|()| write_all(&mut std::io::stderr(), &outcome.err));
    if written.is_err() && outcome.code == evan_cli::Code::Ok {
        return ExitCode::from(3);
    }
    ExitCode::from(u8::try_from(outcome.code.value()).unwrap_or(3))
}

/// Writes a whole report, or says that the stream stopped taking it.
fn write_all(stream: &mut impl Write, text: &str) -> std::io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    stream.write_all(text.as_bytes())?;
    stream.flush()
}
