//! RPL-3's harness binary: posts one message to a Claude Code session's inbox socket through
//! `nakama_core::replies::message`, the module the app uses. Run it through
//! `docs/probes/scripts/message-harness.sh`, which says how to check the result.
//!
//! Usage: `cargo run --locked -p nakama-core --example post-message -- SOCKET TEXT`

use std::path::Path;
use std::process::ExitCode;

use nakama_core::replies::message::post_to;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [socket, text] = args.as_slice() else {
        eprintln!("usage: post-message SOCKET TEXT");
        return ExitCode::from(2);
    };
    match post_to(Path::new(socket), text) {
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
