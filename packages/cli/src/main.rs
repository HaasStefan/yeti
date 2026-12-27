mod ax_01_schema;
mod cli_01_client;
mod con_03_config;
mod con_03_host;
mod con_03_schema;
mod con_04_exchange;
mod task_02_dashboard;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;
use yeti_protocol::{Reply, SOCKET_PATH, write_reply};

#[cfg(target_os = "linux")]
fn exec_task(arguments: &[std::ffi::OsString]) -> io::Result<()> {
    use std::os::unix::{fs::MetadataExt, process::CommandExt};

    let executable = env::current_exe()?;
    let task = executable.with_file_name("yeti-task");
    let helper = task.symlink_metadata()?;
    if !helper.is_file()
        || helper.uid() != executable.metadata()?.uid()
        || helper.mode() & 0o022 != 0
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Err(std::process::Command::new(task).args(arguments).exec())
}

fn run(mut output: impl Write) -> io::Result<u8> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|op| op == "task") {
        #[cfg(target_os = "linux")]
        let _ = exec_task(&arguments[1..]);
        let reply = serde_json::json!({
            "version":1, "ok":false, "error":"unavailable",
            "message":"Yeti Task requires yeti-task installed beside yeti in the Linux guest. Use yeti exec WORKTREE -- yeti task help.",
            "action":"check_guest_installation", "retry":"after_repair"
        });
        writeln!(output, "{reply}")?;
        return Ok(3);
    }
    if let Some(data) = ax_01_schema::discover(&arguments) {
        writeln!(output, r#"{{"ok":true,"data":{data}}}"#)?;
        return Ok(0);
    }
    if let Some(result) = con_03_host::run(&arguments, &mut output) {
        return result;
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
