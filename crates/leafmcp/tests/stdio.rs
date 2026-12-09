//! Drives `leafmcp serve` over stdio like an MCP client would, without a
//! device: listing tools needs no connection, and a tool call against an
//! unreachable device must come back as a tool error, not a crash.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Session {
    /// The server instructions from `initialize`.
    instructions: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(extra: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "leafmcp-stdio-{}-{}",
            std::process::id(),
            extra.len()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let credentials = dir.join("credentials.json");
        // Port 9 (discard) on loopback: nothing listens, connects fail fast.
        std::fs::write(
            &credentials,
            r#"{"http://127.0.0.1:9": {"token": "lk1_test", "tier": "full", "name": "test"}}"#,
        )
        .expect("credentials");
        let mut child = Command::new(env!("CARGO_BIN_EXE_leafmcp"))
            .arg("serve")
            .args(["--url", "http://127.0.0.1:9", "--connect-timeout-secs", "2"])
            .arg("--credentials-file")
            .arg(&credentials)
            .args(extra)
            .env("RUST_LOG", "warn")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn leafmcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut session = Self {
            instructions: String::new(),
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        let init = session.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"}
            }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "leafmcp", "{init}");
        session.instructions = init["result"]["instructions"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(session.instructions.contains("screenshot"));
        session.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        session
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").expect("write");
        self.stdin.flush().expect("flush");
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).expect("read") > 0,
                "server closed stdout"
            );
            let message: Value = serde_json::from_str(&line).expect("stdout carries only JSON-RPC");
            if message["id"] == json!(id) {
                return message;
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn tool_names(session: &mut Session) -> Vec<String> {
    let list = session.request("tools/list", json!({}));
    list["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| {
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
            assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
            tool["name"].as_str().expect("name").to_owned()
        })
        .collect()
}

const TARGET_TOOLS: &[&str] = &[
    "screenshot",
    "device_status",
    "press_keys",
    "type_text",
    "mouse",
    "run_macro",
    "macro_control",
    "virtual_media",
    "wake_on_lan",
    "reconnect_usb",
    "calibrate_mouse",
];

#[test]
fn tool_groups_decide_what_is_listed() {
    let mut plain = Session::start(&[]);
    let mut names = tool_names(&mut plain);
    names.sort();
    let mut target = TARGET_TOOLS
        .iter()
        .map(|n| (*n).to_owned())
        .collect::<Vec<_>>();
    target.sort();
    assert_eq!(names, target, "the default is the target group alone");
    assert!(plain.instructions.contains("- target (exposed)"));
    assert!(plain.instructions.contains("- dangerous (NOT exposed)"));
    assert!(plain.instructions.contains("--tools"));

    let mut files = Session::start(&["--tools", "target,files"]);
    let names = tool_names(&mut files);
    assert!(names.iter().any(|n| n == "files"), "{names:?}");
    assert!(!names.iter().any(|n| n == "device_shell"), "{names:?}");
    assert!(files.instructions.contains("- files (exposed)"));

    let mut all = Session::start(&["--tools", "all"]);
    let names = tool_names(&mut all);
    assert_eq!(names.len(), 30, "{names:?}");
    for expected in [
        "factory_reset",
        "network",
        "firmware_update",
        "device_shell",
    ] {
        assert!(names.iter().any(|n| n == expected), "{expected} missing");
    }
}

#[test]
fn unreachable_device_is_a_tool_error_and_bad_arguments_are_rejected() {
    let mut session = Session::start(&[]);
    let call = session.request(
        "tools/call",
        json!({"name": "device_status", "arguments": {}}),
    );
    assert_eq!(call["result"]["isError"], true, "{call}");
    assert!(
        call["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("127.0.0.1:9")),
        "{call}"
    );

    let bad = session.request(
        "tools/call",
        json!({"name": "mouse", "arguments": {"action": "fly"}}),
    );
    assert!(bad.get("error").is_some(), "{bad}");
    let unknown = session.request("tools/call", json!({"name": "nope", "arguments": {}}));
    assert!(unknown.get("error").is_some(), "{unknown}");

    // A tool of a group that is not exposed fails without reaching the
    // device and says how to get it.
    let hidden = session.request(
        "tools/call",
        json!({"name": "device_shell", "arguments": {"command": "/bin/true"}}),
    );
    assert_eq!(hidden["result"]["isError"], true, "{hidden}");
    assert!(
        hidden["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("dangerous") && t.contains("--tools")),
        "{hidden}"
    );
}
