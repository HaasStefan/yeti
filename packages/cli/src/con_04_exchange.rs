use crate::{cli_01_client, con_03_host::Failure};
use serde_json::Value;
use std::path::Path;
use yeti_exchange::Action;
use yeti_protocol::{ErrorCode, Request, read_reply, valid_name, valid_revision};

pub fn parse(op: &str, args: &[&str]) -> Result<Action, Failure> {
    let strings = |args: &[&str]| args.iter().map(|s| s.to_string()).collect();
    match (op, args) {
        ("vm", ["--", rest @ ..]) => Ok(Action::Vm {
            args: strings(rest),
        }),
        ("exec", [workspace, "--", program, ..])
            if valid_name(workspace) && !program.is_empty() =>
        {
            Ok(Action::Exec {
                workspace: workspace.to_string(),
                args: strings(&args[2..]),
            })
        }
        ("export", [workspace, branch])
            if valid_name(workspace)
                && valid_revision(branch)
                && *branch != "HEAD"
                && !branch.starts_with("refs/") =>
        {
            Ok(Action::Export {
                workspace: workspace.to_string(),
                branch: branch.to_string(),
            })
        }
        _ => Err(Failure::usage()),
    }
}

pub fn run(repo: &Path, name: &str, action: Action) -> Result<Value, Failure> {
    let request = if let Action::Vm { args } = &action {
        let request =
            cli_01_client::parse(args.iter().map(Into::into)).map_err(|_| Failure::usage())?;
        request.validate().map_err(|_| Failure::usage())?;
        Some(request)
    } else {
        None
    };
    let ssh = yeti_containers::connect(repo, name).map_err(Failure::host)?;
    let reply = yeti_exchange::run(repo, ssh, action).map_err(|_| lost())?;
    decode(reply, request.as_ref())
}

fn lost() -> Failure {
    Failure(
        ErrorCode::Unavailable,
        "No valid guest reply. Check yeti containers and inspect guest work and host refs before repeating a change.".into(),
    )
}

fn decode(mut reply: Value, request: Option<&Request>) -> Result<Value, Failure> {
    if let Some(request) = request {
        read_reply(format!("{reply}\n").as_bytes(), request).map_err(|_| lost())?;
    }
    match reply["ok"].as_bool() {
        Some(true) if !reply["data"].is_null() => Ok(reply["data"].take()),
        Some(false) => {
            let code = serde_json::from_value(reply["error"].take()).map_err(|_| lost())?;
            let message = reply["message"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(lost)?;
            Err(Failure(code, message.into()))
        }
        _ => Err(lost()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn con_04_guest_reply_must_match_request() {
        let request = Request::Remove {
            name: "fix".into(),
            retain: false,
        };
        let mut reply = json!({"ok":true, "data":{"name":"other","retained_path":null}});
        let failure = decode(reply.clone(), Some(&request)).unwrap_err();
        assert_eq!(failure.0, ErrorCode::Unavailable);
        reply["data"]["name"] = json!("fix");
        assert_eq!(
            decode(reply.clone(), Some(&request)).unwrap(),
            reply["data"]
        );
        let reply = json!({"ok":false,"error":"needs_retention","message":"Keep the worktree."});
        let failure = decode(reply, Some(&request)).unwrap_err();
        assert_eq!(failure.0, ErrorCode::NeedsRetention);
    }
}
