//! MCP server over stdio: newline-delimited JSON-RPC 2.0, hand-written on serde_json.
//!
//! Dual-era (see docs/mcp.md): requests carrying the per-request `_meta` of revision 2026-07-28 are
//! served statelessly; an `initialize` request switches the process to the handshake revisions
//! (2025-11-25 and earlier, which clients such as Claude Code and the inspector still send).
//! Batches are rejected: no revision from 2025-06-18 on allows them.

use crate::app::{self, Common, Outcome};
use crate::engine;
use serde_json::{Map, Value, json};
use std::io::{self, BufRead, Write};

const MODERN: &str = "2026-07-28";
/// Newest first; answered to `initialize` when the client asks for something else.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";
const MAX_LINE: usize = 8 << 20;
const MAX_REPS: u64 = 100_000;
const MAX_SEED: u64 = 9_007_199_254_740_992;
/// Default and largest `time_limit`, in seconds.
const DEFAULT_TIME: f64 = 60.0;
const MAX_TIME: f64 = 3600.0;
const MAX_LIMIT: u64 = 10_000;
const MAX_SCENARIOS: usize = 64;
const INSTRUCTIONS: &str = "waitline simulates queueing systems. Call `docs` once before writing a model: it has the language reference and the CLI flags. `check` validates a model without running it. `compare` runs scenarios on the same random numbers; use it to compare options. Tool arguments `set`, `vary`, `reps`, `seed`, `chance`, `metrics` correspond to the CLI flags --set, --vary, --reps, --seed, --chance, --metric shown in `docs`.";

type Rpc<T> = Result<T, (i64, String, Option<Value>)>;
type Reply = Rpc<Value>;

fn err<T>(code: i64, msg: impl Into<String>) -> Rpc<T> {
    Err((code, msg.into(), None))
}

fn bad<T>(msg: impl Into<String>) -> Rpc<T> {
    err(-32602, msg)
}

fn server_info() -> Value {
    json!({"name": "waitline", "version": env!("CARGO_PKG_VERSION")})
}

// ------------------------------------------------------------------ tools

fn tools() -> Value {
    let model = json!({"type": "string", "description": "Model source text"});
    let path = json!({"type": "string", "description": "File to read instead of model"});
    let set = json!({"type": "object", "additionalProperties": {"type": "number"}, "description": "Override `let`s: name -> number in model units"});
    let reps = json!({"type": "integer", "description": "Replications (max 100000)"});
    let seed = json!({"type": "integer", "description": "Random seed"});
    let tl = json!({"type": "number", "description": "Seconds (default 60, max 3600)"});
    let js = json!({"type": "boolean", "description": "JSON output (default false)"});
    let tool = |name: &str, desc: &str, props: Value| {
        json!({"name": name, "description": desc, "inputSchema": {
            "type": "object", "properties": props, "additionalProperties": false,
            "description": if name == "docs" { "No arguments" } else { "Give model or path, not both" },
        }})
    };
    json!([
        tool(
            "docs",
            "Return the waitline language reference; call once before writing a model.",
            json!({})
        ),
        tool(
            "check",
            "Check a model and return diagnostics, or the ok line.",
            json!({"model": model, "path": path, "set": set})
        ),
        tool(
            "run",
            "Simulate a model and return statistics.",
            json!({"model": model, "path": path, "set": set, "reps": reps, "seed": seed, "json": js, "time_limit": tl,
                "metrics": {"type": "array", "items": {"type": "string"}, "description": "Show only these metrics (exact name or dotted prefix)"},
                "chance": {"type": "array", "items": {"type": "string"}, "description": "'METRIC OP VALUE' (OP < <= > >=), e.g. 'finish_time > 1560': chance, 95% interval"}})
        ),
        tool(
            "compare",
            "Run the product of `vary` on shared random numbers; show differences.",
            json!({
                "model": model, "path": path, "set": set, "reps": reps, "seed": seed, "json": js, "time_limit": tl,
                "vary": {"type": "object", "additionalProperties": {"type": "array", "items": {"type": "number"}},
                    "description": "name -> values to try (max 64 scenarios)"},
                "metrics": {"type": "array", "items": {"type": "string"}, "description": "Metrics to show"},
                "all": {"type": "boolean", "description": "Show every metric"},
            })
        ),
        tool(
            "trace",
            "Return the event log of one replication.",
            json!({
                "model": model, "path": path, "set": set, "seed": seed, "json": js, "time_limit": tl,
                "rep": {"type": "integer", "description": "Replication index (default 0)"},
                "limit": {"type": "integer", "description": "Max events (default 200, max 10000)"},
                "from": {"type": "number", "description": "First event time (default 0)"},
            })
        ),
    ])
}

fn is_tool(name: &str) -> bool {
    matches!(name, "docs" | "check" | "run" | "compare" | "trace")
}

fn allowed(tool: &str) -> &'static [&'static str] {
    match tool {
        "docs" => &[],
        "check" => &["model", "path", "set"],
        "run" => &[
            "model",
            "path",
            "set",
            "reps",
            "seed",
            "json",
            "metrics",
            "chance",
            "time_limit",
        ],
        "compare" => &[
            "model",
            "path",
            "set",
            "reps",
            "seed",
            "json",
            "vary",
            "metrics",
            "all",
            "time_limit",
        ],
        _ => &[
            "model",
            "path",
            "set",
            "seed",
            "json",
            "rep",
            "limit",
            "from",
            "time_limit",
        ],
    }
}

fn uint(a: &Map<String, Value>, k: &str, max: u64) -> Rpc<Option<u64>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64().or_else(|| whole_f64(v)) {
            Some(n) if n <= max => Ok(Some(n)),
            Some(_) => bad(format!("`{k}` is above the limit of {max}")),
            None => bad(format!("`{k}` must be a non-negative integer")),
        },
    }
}

/// A number such as `20.0` that is a whole number, up to 2^64.
fn whole_f64(v: &Value) -> Option<u64> {
    let x = v.as_f64()?;
    (x >= 0.0 && x.fract() == 0.0 && x < 18446744073709551616.0).then_some(x as u64)
}

fn boolean(a: &Map<String, Value>, k: &str) -> Rpc<bool> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => bad(format!("`{k}` must be a boolean")),
    }
}

fn strings(a: &Map<String, Value>, k: &str) -> Rpc<Vec<String>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(xs)) => xs
            .iter()
            .map(|x| match x.as_str() {
                Some(s) => Ok(s.to_string()),
                None => bad(format!("`{k}` must be an array of strings")),
            })
            .collect(),
        Some(_) => bad(format!("`{k}` must be an array of strings")),
    }
}

fn number(v: &Value, what: &str) -> Rpc<f64> {
    match v.as_f64() {
        Some(x) if x.is_finite() => Ok(x),
        _ => bad(format!("{what} must be a number")),
    }
}

fn sets(a: &Map<String, Value>) -> Rpc<Vec<(String, f64)>> {
    match a.get("set") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Object(m)) => m
            .iter()
            .map(|(k, v)| Ok((k.clone(), number(v, &format!("`set.{k}`"))?)))
            .collect(),
        Some(_) => bad("`set` must be an object of name -> number"),
    }
}

/// (source, display name); a file that cannot be read is a tool error, not a protocol error.
fn source(a: &Map<String, Value>) -> Rpc<Result<(String, String), String>> {
    let get = |k: &str| match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => bad::<Option<&str>>(format!("`{k}` must be a string")),
    };
    match (get("model")?, get("path")?) {
        (Some(m), None) => Ok(Ok((m.to_string(), "model".to_string()))),
        (None, Some(p)) => Ok(app::read_model_file(p).map(|s| (s, p.to_string()))),
        _ => bad("give exactly one of `model` (source text) or `path` (file)"),
    }
}

fn call(tool: &str, a: &Map<String, Value>) -> Reply {
    if let Some(k) = a.keys().find(|k| !allowed(tool).contains(&k.as_str())) {
        return bad(format!("unknown argument `{k}` for tool `{tool}`"));
    }
    if tool == "docs" {
        return Ok(text(app::docs().to_string(), false));
    }
    let sets = sets(a)?;
    let json = boolean(a, "json")?;
    let reps = uint(a, "reps", MAX_REPS)?;
    if reps == Some(0) {
        return bad("`reps` must be at least 1");
    }
    let seed = uint(a, "seed", MAX_SEED)?;
    let time_limit = match a.get("time_limit") {
        None | Some(Value::Null) => DEFAULT_TIME,
        Some(v) => match number(v, "`time_limit`")? {
            t if t > 0.0 && t <= MAX_TIME => t,
            _ => {
                return bad(format!(
                    "`time_limit` must be above 0 and at most {MAX_TIME} seconds"
                ));
            }
        },
    };
    let metrics = strings(a, "metrics")?;
    let common = Common {
        sets: sets.clone(),
        reps: reps.map(|r| r as u32),
        seed,
        threads: None,
        json,
        metrics: metrics.clone(),
        chance: strings(a, "chance")?,
        limits: engine::Limits {
            time_limit: Some(time_limit),
            ..engine::Limits::default()
        },
        mcp: true,
    };
    // Validate every argument before reading the file, so a bad call fails the same way each time.
    let mut vary = vec![];
    let (mut all, mut rep, mut limit, mut from) = (false, 0u32, 200usize, 0.0);
    if tool == "compare" {
        match a.get("vary") {
            Some(Value::Object(m)) if !m.is_empty() => {
                for (k, v) in m {
                    let Value::Array(xs) = v else {
                        return bad(format!("`vary.{k}` must be an array of numbers"));
                    };
                    if xs.is_empty() {
                        return bad(format!("`vary.{k}` is empty"));
                    }
                    let xs = xs
                        .iter()
                        .map(|x| number(x, &format!("`vary.{k}` entries")))
                        .collect::<Result<Vec<_>, _>>()?;
                    vary.push((k.clone(), xs));
                }
                if app::scenario_count(&vary).is_err() {
                    return bad(format!(
                        "`vary` gives more than {MAX_SCENARIOS} scenarios (the limit)"
                    ));
                }
            }
            _ => return bad("`vary` must be a non-empty object of name -> array of numbers"),
        }
        all = boolean(a, "all")?;
    }
    if tool == "trace" {
        rep = uint(a, "rep", u32::MAX as u64)?.unwrap_or(0) as u32;
        limit = uint(a, "limit", MAX_LIMIT)?.unwrap_or(200) as usize;
        from = match a.get("from") {
            None | Some(Value::Null) => 0.0,
            Some(v) => number(v, "`from`")?,
        };
    }
    let (src, name) = match source(a)? {
        Ok(x) => x,
        Err(m) => return Ok(text(m, true)),
    };
    // A bug in the engine must not take the server down with it.
    let o = std::panic::catch_unwind(|| match tool {
        "check" => app::check(&src, &name, &sets, json),
        "run" => app::run(&src, &name, &common, false),
        "compare" => app::compare(&src, &name, &vary, &metrics, all, &common),
        _ => app::trace(&src, &name, &common, rep, limit, from),
    });
    match o {
        Ok(o) => Ok(outcome(o)),
        Err(_) => Ok(text(
            "internal error: waitline hit a bug while running this model; please report the model"
                .to_string(),
            true,
        )),
    }
}

fn text(t: String, is_error: bool) -> Value {
    let mut r = json!({"content": [{"type": "text", "text": t}]});
    if is_error {
        r["isError"] = Value::Bool(true);
    }
    r
}

fn outcome(o: Outcome) -> Value {
    if o.code == 0 {
        let t = if o.stderr.is_empty() {
            o.stdout
        } else {
            format!("{}\n{}", o.stdout, o.stderr)
        };
        text(t, false)
    } else {
        // Compile errors go to stderr as text, or to stdout as JSON with --json; usage errors to stderr.
        text(format!("{}{}", o.stderr, o.stdout), true)
    }
}

// ------------------------------------------------------------------ protocol

#[derive(Default)]
struct Server {
    initialized: bool,
}

fn reply(id: &Value, r: Reply) -> Value {
    match r {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err((code, message, data)) => {
            let mut e = json!({"code": code, "message": message});
            if let Some(d) = data {
                e["data"] = d;
            }
            json!({"jsonrpc": "2.0", "id": id, "error": e})
        }
    }
}

impl Server {
    /// One parsed line in, at most one reply out.
    fn message(&mut self, msg: Value) -> Option<Value> {
        let Value::Object(m) = &msg else {
            let why = if msg.is_array() {
                "batches are not supported"
            } else {
                "a message must be a JSON object"
            };
            return Some(reply(&Value::Null, err(-32600, why)));
        };
        let id = match m.get("id") {
            None => None,
            Some(v) if v.is_string() || v.is_i64() || v.is_u64() => Some(v.clone()),
            Some(_) => {
                return Some(reply(
                    &Value::Null,
                    err(-32600, "id must be a string or an integer"),
                ));
            }
        };
        let method = m.get("method").and_then(Value::as_str);
        if method.is_none() && (m.contains_key("result") || m.contains_key("error")) {
            return None; // a response to a request we never send
        }
        let invalid = m.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || method.is_none();
        if invalid && id.is_none() && m.get("jsonrpc").is_none() {
            return None; // not JSON-RPC at all and nothing to answer to
        }
        if invalid {
            let e = err(
                -32600,
                "not a JSON-RPC 2.0 request: need \"jsonrpc\": \"2.0\" and a string \"method\"",
            );
            return Some(reply(id.as_ref().unwrap_or(&Value::Null), e));
        }
        let (id, method) = (id?, method?); // no id: a notification, never answered
        let empty = Map::new();
        let params = match m.get("params") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(p)) => p,
            Some(_) => return Some(reply(&id, bad("params must be an object"))),
        };
        Some(reply(&id, self.request(method, params)))
    }

    fn request(&mut self, method: &str, params: &Map<String, Value>) -> Reply {
        match method {
            "ping" => return Ok(json!({})),
            "initialize" => return self.initialize(params),
            "server/discover" | "tools/list" | "tools/call" => {}
            _ => return err(-32601, format!("unknown method `{method}`")),
        }
        let modern = match params.get("_meta").and_then(|m| m.get(META_VERSION)) {
            Some(Value::String(v)) if v == MODERN => {
                if !params["_meta"].get(META_CAPS).is_some_and(Value::is_object) {
                    return bad(format!("params._meta[\"{META_CAPS}\"] is required"));
                }
                true
            }
            Some(v) => {
                return Err((
                    -32022,
                    "Unsupported protocol version".into(),
                    Some(json!({"supported": [MODERN], "requested": v})),
                ));
            }
            None if self.initialized => false,
            None => {
                return bad(format!(
                    "send `initialize` first, or include params._meta[\"{META_VERSION}\"] and [\"{META_CAPS}\"]"
                ));
            }
        };
        let mut r = match method {
            "server/discover" => json!({
                "supportedVersions": [MODERN],
                "capabilities": {"tools": {}},
                "instructions": INSTRUCTIONS,
            }),
            "tools/list" => json!({"tools": tools()}),
            _ => {
                let Some(Value::String(name)) = params.get("name") else {
                    return bad("params.name must be a tool name string");
                };
                if !is_tool(name) {
                    return bad(format!("Unknown tool: {name}"));
                }
                let empty = Map::new();
                let args = match params.get("arguments") {
                    None | Some(Value::Null) => &empty,
                    Some(Value::Object(a)) => a,
                    Some(_) => return bad("params.arguments must be an object"),
                };
                // Bad arguments come back as a tool error so the calling model can correct itself.
                match call(name, args) {
                    Err((-32602, m, _)) => {
                        let valid = allowed(name);
                        let valid = if valid.is_empty() {
                            "none".to_string()
                        } else {
                            valid.join(", ")
                        };
                        text(format!("{m}. Valid arguments for `{name}`: {valid}."), true)
                    }
                    r => r?,
                }
            }
        };
        if modern {
            r["resultType"] = json!("complete");
            if method != "tools/call" {
                r["ttlMs"] = json!(3_600_000);
                r["cacheScope"] = json!("public");
            }
            r["_meta"] = json!({ META_SERVER: server_info() });
        }
        Ok(r)
    }

    fn initialize(&mut self, params: &Map<String, Value>) -> Reply {
        let Some(Value::String(v)) = params.get("protocolVersion") else {
            return bad("params.protocolVersion must be a string");
        };
        self.initialized = true;
        let version = LEGACY.iter().find(|x| **x == v).unwrap_or(&LEGACY[0]);
        Ok(json!({
            "protocolVersion": version,
            "capabilities": {"tools": {}},
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        }))
    }

    fn line(&mut self, bytes: &[u8]) -> Option<Value> {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(v) => self.message(v),
            Err(e) => Some(reply(
                &Value::Null,
                err(-32700, format!("parse error: {e}")),
            )),
        }
    }
}

/// Reads one line of at most MAX_LINE bytes. `Ok(None)` is end of input; `Ok(Some(false))` means the
/// line was longer than that (the rest is skipped) and `buf` is not a message.
fn read_line(r: &mut impl BufRead, buf: &mut Vec<u8>) -> io::Result<Option<bool>> {
    buf.clear();
    let mut over = false;
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            return Ok((over || !buf.is_empty()).then_some(!over));
        }
        let (take, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(i) => (i, true),
            None => (chunk.len(), false),
        };
        if !over {
            if buf.len() + take > MAX_LINE {
                over = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&chunk[..take]);
            }
        }
        r.consume(take + usize::from(done));
        if done {
            return Ok(Some(!over));
        }
    }
}

pub fn serve_io(mut input: impl BufRead, mut output: impl Write) -> i32 {
    let mut server = Server::default();
    let mut buf = Vec::new();
    loop {
        let ok = match read_line(&mut input, &mut buf) {
            Ok(None) | Err(_) => return 0,
            Ok(Some(ok)) => ok,
        };
        if ok && buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let out = if ok {
            server.line(&buf)
        } else {
            Some(reply(
                &Value::Null,
                err(-32700, "parse error: line too long"),
            ))
        };
        if let Some(v) = out
            && (writeln!(output, "{v}").and_then(|()| output.flush())).is_err()
        {
            return 0; // the client went away
        }
    }
}

/// `waitline mcp`: serve on stdin/stdout until end of input.
pub fn serve() -> i32 {
    serve_io(io::stdin().lock(), io::stdout().lock())
}
