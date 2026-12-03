//! RPL-3's harness binary: posts one message to a Claude Code session's inbox socket through
//! `nakama_core::replies::message`, the module the app uses. Run it through
//! `docs/probes/scripts/message-harness.sh`, which says how to check the result.
//!
//! Usage: `cargo run --locked -p nakama-core --example post-message -- SOCKET PID TEXT`, where
//! PID is the session's Claude Code process (the socket is named after it).

use std::path::Path;
use std::process::ExitCode;

use nakama_core::replies::message::post_to;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [socket, pid, text] = args.as_slice() else {
        eprintln!("usage: post-message SOCKET PID TEXT");
        return ExitCode::from(2);
    };
    let Ok(pid) = pid.parse::<u32>() else {
        eprintln!("not a PID: {pid}");
        return ExitCode::from(2);
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("no runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(post_to(Path::new(socket), pid, text)) {
        Ok(()) => {
            println!("posted");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("not posted: {err}");
            ExitCode::FAILURE
        }
    }
}
