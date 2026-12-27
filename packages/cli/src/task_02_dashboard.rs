use crate::con_03_host::{Failure, root};
use std::io::{self, Write};
use std::net::{Ipv4Addr, TcpListener};
use yeti_protocol::{ErrorCode, valid_name};

const CHECK: &str =
    "Check the guest connection, dashboard installation and .yeti/task.json in the ready worktree.";

pub struct Dashboard {
    listener: TcpListener,
    session: yeti_exchange::Dashboard,
}

pub fn start(name: &str, args: &[&str]) -> Result<Dashboard, Failure> {
    let (workspace, port) = match args {
        [workspace] => (*workspace, 0),
        [workspace, "--port", port] if port.bytes().all(|b| b.is_ascii_digit()) => (
            *workspace,
            port.parse::<u16>().map_err(|_| Failure::usage())?,
        ),
        _ => return Err(Failure::usage()),
    };
    if !valid_name(workspace) {
        return Err(Failure::usage());
    }
    let unavailable = || Failure(ErrorCode::Unavailable, CHECK.into());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| {
        Failure(
            ErrorCode::Conflict,
            "Cannot bind the loopback port. Choose a free port or use --port 0.".into(),
        )
    })?;
    let port = listener.local_addr().map_err(|_| unavailable())?.port();
    let ssh = yeti_containers::connect(&root()?, name).map_err(Failure::host)?;
    let session =
        yeti_exchange::Dashboard::start(ssh, workspace.into(), port).map_err(|_| unavailable())?;
    if session.ready()["ok"] != true {
        let code =
            serde_json::from_value(session.ready()["error"].clone()).map_err(|_| unavailable())?;
        return Err(Failure(code, CHECK.into()));
    }
    Ok(Dashboard { listener, session })
}

impl Dashboard {
    pub fn serve(self, output: &mut impl Write) -> io::Result<u8> {
        writeln!(output, "{}", self.session.ready())?;
        output.flush()?;
        let _ = self.session.serve(self.listener);
        Ok(crate::cli_01_client::error_exit(ErrorCode::Unavailable))
    }
}
