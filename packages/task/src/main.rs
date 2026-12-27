mod task_01_cli;

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let (reply, status) = match task_01_cli::run() {
        Ok(Some(data)) => (serde_json::json!({"version":1, "ok":true, "data":data}), 0),
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => error.reply(),
    };
    if writeln!(io::stdout().lock(), "{reply}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(status)
}
