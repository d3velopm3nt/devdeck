use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SERVER: &str = include_str!("../../contrib/mail-connector/mail_connector.py");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailMcpCheck {
    ok: bool,
    elapsed_ms: u128,
    steps: Vec<Step>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    name: &'static str,
    elapsed_ms: u128,
    ok: bool,
    detail: &'static str,
}

type Outcome = Result<Vec<Step>, (&'static str, &'static str)>;

#[tauri::command]
pub async fn mail_mcp_diagnostics(
    db: tauri::State<'_, crate::db::Db>,
    account_id: i64,
) -> Result<MailMcpCheck, String> {
    let address: String = db
        .conn()
        .query_row(
            "SELECT address FROM mail_accounts WHERE id = ?1",
            [account_id],
            |row| row.get(0),
        )
        .map_err(|_| "The selected mailbox is no longer configured.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        let result = check(&address, started);
        let elapsed_ms = started.elapsed().as_millis();
        let ok = result.is_ok();
        let steps = result.unwrap_or_else(|(name, detail)| {
            vec![Step {
                name,
                elapsed_ms,
                ok: false,
                detail,
            }]
        });
        MailMcpCheck {
            ok,
            elapsed_ms,
            steps,
        }
    })
    .await
    .map_err(|_| "The local diagnostics check could not finish.".into())
}

fn check(address: &str, started: Instant) -> Outcome {
    let (program, args) = if cfg!(windows) {
        ("py.exe", vec!["-3"])
    } else {
        ("python3", vec![])
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .args(["-I", "-B", "-c", SERVER, "--account"])
        .arg(format!("work={address}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().map_err(|_| {
        (
            "Start",
            "Python 3 is required to start the local mail connector.",
        )
    })?;
    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"devdeck-diagnostics","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_mailboxes","arguments":{}}}),
    ];
    let input = requests
        .into_iter()
        .map(|value| format!("{value}\n"))
        .collect::<String>();
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(input.as_bytes()).is_ok());
    if !sent {
        let _ = child.kill();
        let _ = child.wait();
        return Err(("Start", "Could not send the local diagnostics request."));
    }
    // Only fixed, small protocol responses are requested from the bundled connector.
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(8) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err((
                    "Timeout",
                    "The local connector did not respond within eight seconds.",
                ));
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|_| ("Start", "Could not read the local connector response."))?;
    if !output.status.success() {
        return Err((
            "Start",
            "The connector could not start. Check that Python 3.9 or later is installed.",
        ));
    }
    let mut replies = std::collections::HashMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            if let Some(id) = value["id"].as_u64() {
                replies.insert(id, value);
            }
        }
    }
    let result = |id| replies.get(&id).and_then(|value| value.get("result"));
    if result(1).and_then(|r| r["protocolVersion"].as_str()) != Some("2024-11-05") {
        return Err((
            "initialize",
            "The connector did not complete its MCP handshake.",
        ));
    }
    let tools = result(2)
        .and_then(|r| r["tools"].as_array())
        .ok_or(("tools/list", "The connector did not return its tools."))?;
    let expected = ["list_mailboxes", "search_recent", "read_message"];
    if tools.len() != expected.len()
        || !expected
            .iter()
            .all(|name| tools.iter().any(|t| t["name"].as_str() == Some(*name)))
    {
        return Err((
            "tools/list",
            "The connector returned an unexpected tool set.",
        ));
    }
    let cache = result(3)
        .filter(|r| r["isError"] == false)
        .and_then(|r| r["content"][0]["text"].as_str())
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    if cache.and_then(|v| v["mailboxes"][0]["configured"].as_bool()) != Some(true) {
        return Err((
            "list_mailboxes",
            "The selected mailbox could not be verified in the local cache.",
        ));
    }
    let elapsed_ms = started.elapsed().as_millis();
    Ok(vec![
        Step {
            name: "initialize",
            elapsed_ms,
            ok: true,
            detail: "MCP handshake completed.",
        },
        Step {
            name: "tools/list",
            elapsed_ms,
            ok: true,
            detail: "All three read-only tools are available.",
        },
        Step {
            name: "list_mailboxes",
            elapsed_ms,
            ok: true,
            detail: "Selected mailbox found in the local cache.",
        },
    ])
}
