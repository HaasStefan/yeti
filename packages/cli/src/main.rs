mod ax_01_schema;
mod cli_01_client;
mod con_03_config;
mod con_03_host;
mod con_03_schema;
mod con_04_exchange;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;
use yeti_protocol::{Reply, SOCKET_PATH, write_reply};

fn run(mut output: impl Write) -> io::Result<u8> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if let Some(data) = ax_01_schema::discover(&arguments) {
        writeln!(output, r#"{{"ok":true,"data":{data}}}"#)?;
        return Ok(0);
    }
    if let Some((reply, status)) = con_03_host::run(&arguments) {
        writeln!(output, "{reply}")?;
        return Ok(status);
    }
    let socket = env::var_os("YETI_SOCKET").unwrap_or_else(|| SOCKET_PATH.into());
    let reply = cli_01_client::run(arguments.into_iter(), socket);
    write_reply(output, &reply)?;
    Ok(match reply {
        Reply::Success { .. } => 0,
        Reply::Error { error, .. } => cli_01_client::error_exit(error),
    })
}

fn main() -> ExitCode {
    ExitCode::from(run(io::stdout().lock()).unwrap_or(1))
}
