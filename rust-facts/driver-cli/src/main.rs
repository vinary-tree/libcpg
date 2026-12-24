#![feature(rustc_private)]
//! Fixed, one-file development-profile executable. No arbitrary rustc argv,
//! worker program, resource profile, or destination creation is accepted.

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    CancellationToken, PublicationOutcome, supervise_control_publication, supervise_publication,
    supervise_use_publication, worker_main, worker_main_control, worker_main_use,
};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

static CANCELLED: CancellationToken = CancellationToken::new();

extern "C" fn request_cancel(_: libc::c_int) {
    let _ = CANCELLED.request_cancel();
}

fn main() {
    let argv: Vec<_> = std::env::args_os().collect();
    let code = match argv.as_slice() {
        [_, mode, source] if mode == OsStr::new("--worker") => worker_main(Path::new(source)),
        [_, mode, source] if mode == OsStr::new("--worker-control") => {
            worker_main_control(Path::new(source))
        }
        [_, mode, source] if mode == OsStr::new("--worker-use") => {
            worker_main_use(Path::new(source))
        }
        [_, mode, source, output] if mode == OsStr::new("--publish-use") => {
            install_cancel_handlers();
            report(supervise_use_publication(
                Path::new(source),
                Path::new(output),
                &CANCELLED,
                Duration::from_secs(300),
            ))
        }
        [_, mode, source, output] if mode == OsStr::new("--publish") => publish(
            Path::new(source),
            Path::new(output),
            Duration::from_secs(300),
            false,
        ),
        [_, mode, source, output] if mode == OsStr::new("--publish-control") => publish(
            Path::new(source),
            Path::new(output),
            Duration::from_secs(300),
            true,
        ),
        [_, mode, source, output, flag, milliseconds]
            if (mode == OsStr::new("--publish") || mode == OsStr::new("--publish-control"))
                && flag == OsStr::new("--timeout-ms") =>
        {
            match milliseconds
                .to_str()
                .and_then(|value| value.parse::<u64>().ok())
            {
                Some(value) if (1..=300_000).contains(&value) => publish(
                    Path::new(source),
                    Path::new(output),
                    Duration::from_millis(value),
                    mode == OsStr::new("--publish-control"),
                ),
                _ => 2,
            }
        }
        _ => {
            eprintln!(
                "usage: libcpg-rust-fact-driver (--publish|--publish-control|--publish-use) SOURCE.rs PRIVATE_OUTPUT_DIR [--timeout-ms 1..300000]"
            );
            2
        }
    };
    std::process::exit(code);
}

fn install_cancel_handlers() {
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
}

fn publish(source: &Path, output: &Path, timeout: Duration, control: bool) -> i32 {
    install_cancel_handlers();
    report(if control {
        supervise_control_publication(source, output, &CANCELLED, timeout)
    } else {
        supervise_publication(source, output, &CANCELLED, timeout)
    })
}

fn report(outcome: PublicationOutcome) -> i32 {
    match outcome {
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
