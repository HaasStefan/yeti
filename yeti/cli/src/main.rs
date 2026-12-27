mod cli_01_client;

use std::env;
use std::io;
use std::process::ExitCode;
use yeti_protocol::{SOCKET_PATH, write_reply};

fn main() -> ExitCode {
    let socket = env::var_os("YETI_SOCKET").unwrap_or_else(|| SOCKET_PATH.into());
    let reply = cli_01_client::run(env::args_os().skip(1), socket);
    if write_reply(io::stdout().lock(), &reply).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(cli_01_client::exit_status(&reply))
}
