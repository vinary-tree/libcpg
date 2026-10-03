#![feature(rustc_private)]
//! Fixed, one-file development-profile executable. No arbitrary rustc argv,
//! worker program, resource profile, or destination creation is accepted.

extern crate rustc_driver;

use libcpg_rust_fact_driver::{PublicationOutcome, supervise_publication, worker_main};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static CANCELLED: AtomicBool = AtomicBool::new(false);

extern "C" fn request_cancel(_: libc::c_int) {
    CANCELLED.store(true, Ordering::SeqCst);
}

fn main() {
    let argv: Vec<_> = std::env::args_os().collect();
    let code = match argv.as_slice() {
        [_, mode, source] if mode == OsStr::new("--worker") => worker_main(Path::new(source)),
        [_, mode, source, output] if mode == OsStr::new("--publish") => publish(
            Path::new(source),
            Path::new(output),
            Duration::from_secs(300),
        ),
        [_, mode, source, output, flag, milliseconds]
            if mode == OsStr::new("--publish") && flag == OsStr::new("--timeout-ms") =>
        {
            match milliseconds
                .to_str()
                .and_then(|value| value.parse::<u64>().ok())
            {
                Some(value) if (1..=300_000).contains(&value) => publish(
                    Path::new(source),
                    Path::new(output),
                    Duration::from_millis(value),
                ),
                _ => 2,
            }
        }
        _ => {
            eprintln!(
                "usage: libcpg-rust-fact-driver --publish SOURCE.rs PRIVATE_OUTPUT_DIR [--timeout-ms 1..300000]"
            );
            2
        }
    };
    std::process::exit(code);
}

fn publish(source: &Path, output: &Path, timeout: Duration) -> i32 {
    // SAFETY: request_cancel is an extern C handler that only stores
    // one lock-free atomic flag; no allocation or I/O occurs in it.
    unsafe {
        libc::signal(
            libc::SIGINT,
            request_cancel as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            request_cancel as *const () as libc::sighandler_t,
        );
    }
    match supervise_publication(source, output, &CANCELLED, timeout) {
        PublicationOutcome::Complete(artifact) => {
            println!("COMPLETE path={}", artifact.path().display());
            0
        }
        PublicationOutcome::Incomplete(reason) => {
            println!("INCOMPLETE reason={reason:?}");
            3
        }
        PublicationOutcome::DurabilityUnknown(artifact) => {
            println!("DURABILITY_UNKNOWN path={}", artifact.path().display());
            4
        }
    }
}
