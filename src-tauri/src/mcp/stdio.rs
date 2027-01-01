use std::fs;
use std::io::{self, BufRead, Write};
use std::time::Duration;

use serde_json::{json, Value};
use uuid::Uuid;

use crate::mcp::{resolve_mcp_port, token_file_path};

fn is_valid_hex_token_64(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn write_json_line(out: &mut impl Write, payload: &Value) {
    if let Ok(line) = serde_json::to_string(payload) {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// 纯 Rust 原生 MCP stdio 桥接模式（`leekwriter --mcp-stdio`）。
/// 直接替代原 Node.js 脚本 `scripts/leekwriter-mcp.mjs`，外部 Agent 无需安装 Node.js。
pub fn run_stdio_bridge() -> i32 {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return 1,
    };

    rt.block_on(async {
        let writer_id = Uuid::new_v4().to_string();
        let port = resolve_mcp_port();
        // Loopback requests must bypass system HTTP proxies so local credentials never leave 127.0.0.1.
        let client = match reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(45))
            .build()
        {
            Ok(c) => c,
            Err(_) => return 1,
        };

        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut out = io::BufWriter::new(stdout.lock());
        let mut protocol_version: Option<String> = None;

        for line_res in stdin.lock().lines() {
            let Ok(line) = line_res else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let message: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => {
                    write_json_line(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": null,
                            "error": { "code": -32700, "message": "Parse error" }
                        }),
                    );
                    continue;
                }
            };

            let req_id = message.get("id").cloned();
            let method = message
                .get("method")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let forward_result = async {
                let token_raw = fs::read_to_string(token_file_path())
                    .map_err(|_| "MCP_TOKEN_MISSING".to_string())?;
                let token = token_raw.trim();
                if !is_valid_hex_token_64(token) {
                    return Err("MCP_TOKEN_INVALID".to_string());
                }
                let url = format!("http://127.0.0.1:{port}/mcp");
                let mut req = client
                    .post(&url)
                    .header("X-LeekWriter-Writer", &writer_id)
                    .header("Content-Type", "application/json")
                    .header("Accept", "application/json, text/event-stream")
                    .header("Authorization", format!("Bearer {token}"));
                if let Some(ref pv) = protocol_version {
                    req = req.header("MCP-Protocol-Version", pv);
                }
                let resp = req
                    .body(trimmed.to_string())
                    .send()
                    .await
                    .map_err(|_| "MCP_CONNECT_FAILED".to_string())?;
                match resp.status().as_u16() {
                    202 => Ok(None),
                    200 => {
                        let body = resp
                            .json::<Value>()
                            .await
                            .map_err(|_| "MCP_INVALID_REPLY".to_string())?;
                        Ok(Some(body))
                    }
                    _ => Err("MCP_HTTP_ERROR".to_string()),
                }
            }
            .await;

            match forward_result {
                Ok(Some(reply)) => {
                    if method == "initialize" {
                        if let Some(pv) = reply
                            .get("result")
                            .and_then(|r| r.get("protocolVersion"))
                            .and_then(|v| v.as_str())
                        {
                            protocol_version = Some(pv.to_string());
                        }
                    }
                    write_json_line(&mut out, &reply);
                }
                Ok(None) => {}
                Err(_) => {
                    if let Some(id) = req_id {
                        write_json_line(
                            &mut out,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": {
                                    "code": -32000,
                                    "message": "Open LeekWriter, enable MCP in Settings, and check that both sides use the same LEEKWRITER_MCP_PORT."
                                }
                            }),
                        );
                    }
                }
            }
        }
        0
    })
}
