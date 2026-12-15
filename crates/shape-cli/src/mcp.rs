//! Model Context Protocol server over stdio (newline-delimited JSON-RPC 2.0).

use std::io::{BufRead, Write};
use std::path::Path;

use serde_json::{json, Value};

use crate::report;

const SUPPORTED_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Atomesus Shape builds 3D parts from short scripts. \
Call shape_reference once to learn the language, then shape_run with your script. \
Ask for preview: true to see a 4-view picture, and pass outputs to write .glb, .stl or .obj files.";

/// Reads requests from stdin and writes responses to stdout until stdin closes.
pub fn serve() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(error_reply(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}

/// Handles one JSON-RPC message. Notifications get no reply.
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call_tool(&params),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => error_reply(id, code, &m),
    })
}

fn error_reply(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| SUPPORTED_VERSIONS.contains(v)).unwrap_or(SUPPORTED_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "atomesus-shape", "title": "Atomesus Shape", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "shape_run",
            "title": "Run a Shape script",
            "description": "Run a Shape script. Returns a report of each part (size, volume, watertight). Optionally writes .glb/.stl/.obj files and returns a 4-view PNG preview.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": { "type": "string", "description": "The Shape script." },
                    "outputs": { "type": "array", "items": { "type": "string" }, "description": "File paths to write: .glb, .stl or .obj." },
                    "preview": { "type": "boolean", "description": "Return a 4-view PNG preview image." },
                    "preview_path": { "type": "string", "description": "Also save the preview to this .png path." },
                    "strict": { "type": "boolean", "description": "Write nothing if any part is not watertight." }
                },
                "required": ["code"]
            }
        },
        {
            "name": "shape_inspect",
            "title": "Inspect a mesh file",
            "description": "Report triangles, size, volume, area and watertightness of an .stl or .obj file.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Path to an .stl or .obj file." } },
                "required": ["path"]
            }
        },
        {
            "name": "shape_reference",
            "title": "Shape language reference",
            "description": "The compact reference for the Shape scripting language. Read it before writing scripts.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

fn text(s: impl Into<String>) -> Value {
    json!({ "type": "text", "text": s.into() })
}

fn tool_result(content: Vec<Value>, is_error: bool) -> Value {
    json!({ "content": content, "isError": is_error })
}

fn call_tool(params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    match name {
        "shape_reference" => Ok(tool_result(vec![text(shape_lang::REFERENCE)], false)),
        "shape_inspect" => {
            let Some(path) = args.get("path").and_then(Value::as_str) else {
                return Ok(tool_result(vec![text("missing argument: path")], true));
            };
            Ok(match report::inspect_file(Path::new(path)) {
                Ok(t) => tool_result(vec![text(t)], false),
                Err(e) => tool_result(vec![text(e)], true),
            })
        }
        "shape_run" => Ok(run_tool(&args)),
        _ => Err((-32602, format!("unknown tool: {name}"))),
    }
}

fn run_tool(args: &Value) -> Value {
    let Some(code) = args.get("code").and_then(Value::as_str) else {
        return tool_result(vec![text("missing argument: code")], true);
    };
    let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
    let output = match shape_lang::run(code) {
        Ok(o) => o,
        Err(e) => return tool_result(vec![text(e.to_string())], true),
    };
    let rep = report::Report::new(&output);
    let mut summary = rep.to_json();
    if flag("strict") && !rep.all_watertight() {
        summary["ok"] = json!(false);
        summary["error"] = json!("strict check failed: a part is not watertight; nothing was written");
        return tool_result(vec![text(summary.to_string())], true);
    }
    let mut written = Vec::new();
    let outs = args.get("outputs").and_then(Value::as_array).cloned().unwrap_or_default();
    for path in outs.iter().filter_map(Value::as_str) {
        if let Err(e) = report::write_output(&output.scene, path) {
            return tool_result(vec![text(e)], true);
        }
        written.push(path.to_string());
    }
    let want_png = flag("preview") || args.get("preview_path").is_some();
    let png = want_png.then(|| report::render_bytes(&output.scene, 384));
    if let (Some(path), Some(bytes)) = (args.get("preview_path").and_then(Value::as_str), &png) {
        if let Err(e) = std::fs::write(path, bytes) {
            return tool_result(vec![text(format!("cannot write {path}: {e}"))], true);
        }
        written.push(path.to_string());
    }
    summary["written"] = json!(written);
    let mut content = vec![text(summary.to_string())];
    if let (true, Some(bytes)) = (flag("preview"), png) {
        content.push(json!({ "type": "image", "data": base64(&bytes), "mimeType": "image/png" }));
    }
    tool_result(content, false)
}

/// Standard base64 with padding.
fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn initialize_echoes_supported_version() {
        let r =
            handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}))
                .unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        let r =
            handle(&json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}))
                .unwrap();
        assert_eq!(r["result"]["protocolVersion"], SUPPORTED_VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_reply() {
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    }

    #[test]
    fn lists_three_tools_and_rejects_unknown_methods() {
        let r = handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/list"})).unwrap();
        assert_eq!(r["result"]["tools"].as_array().unwrap().len(), 3);
        let r = handle(&json!({"jsonrpc":"2.0","id":4,"method":"nope"})).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn run_tool_reports_parts_and_script_errors() {
        let ok = run_tool(&json!({"code": "a = box(10, 10, 10)"}));
        assert_eq!(ok["isError"], false);
        let body: Value = serde_json::from_str(ok["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(body["parts"][0]["name"], "a");
        assert_eq!(body["watertight"], true);
        let bad = run_tool(&json!({"code": "a = bocks(1)"}));
        assert_eq!(bad["isError"], true);
    }
}
