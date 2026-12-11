//! Drives `waitline mcp` over real pipes.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const COFFEE: &str = include_str!("../examples/coffee.sim");
const BAD: &str = "unit min\nresource r nope\n";

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    out: BufReader<ChildStdout>,
}

fn spawn() -> Client {
    let mut child = Command::new(env!("CARGO_BIN_EXE_waitline"))
        .arg("mcp")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Client {
        stdin: child.stdin.take(),
        out: BufReader::new(child.stdout.take().unwrap()),
        child,
    }
}

impl Client {
    fn send_raw(&mut self, line: &str) {
        let i = self.stdin.as_mut().unwrap();
        i.write_all(line.as_bytes()).unwrap();
        i.write_all(b"\n").unwrap();
        i.flush().unwrap();
    }
    fn recv(&mut self) -> Value {
        let mut l = String::new();
        self.out.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("bad line {l:?}: {e}"))
    }
    fn raw(&mut self, line: &str) -> Value {
        self.send_raw(line);
        self.recv()
    }
    fn req(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.raw(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        )
    }
    /// Legacy handshake, as Claude Code and the inspector do it.
    fn init(&mut self) -> Value {
        let r = self.req(json!(1), "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
        self.send_raw(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        r
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.req(
            json!(7),
            "tools/call",
            json!({"name": tool, "arguments": args}),
        )
    }
    fn finish(mut self) -> i32 {
        drop(self.stdin.take());
        self.child.wait().unwrap().code().unwrap()
    }
}

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28",
           "io.modelcontextprotocol/clientCapabilities": {}})
}

fn text(r: &Value) -> &str {
    r["result"]["content"][0]["text"].as_str().unwrap()
}

fn code(r: &Value) -> i64 {
    r["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("no error in {r}"))
}

#[test]
fn legacy_handshake_and_eof() {
    let mut c = spawn();
    let r = c.init();
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r["result"]["capabilities"], json!({"tools": {}}));
    assert_eq!(r["result"]["serverInfo"]["name"], "waitline");
    assert_eq!(
        r["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(
        r["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("docs")
    );
    assert_eq!(c.req(json!(2), "ping", json!({}))["result"], json!({}));
    let l = c.req(json!(3), "tools/list", json!({}));
    assert_eq!(l["result"]["tools"].as_array().unwrap().len(), 5);
    assert!(l["result"].get("resultType").is_none());
    assert_eq!(c.finish(), 0);
}

#[test]
fn modern_stateless_requests() {
    let mut c = spawn();
    let d = c.req(json!("d"), "server/discover", json!({"_meta": meta()}));
    assert_eq!(d["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(d["result"]["resultType"], "complete");
    assert_eq!(
        d["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "waitline"
    );
    let l = c.req(json!(1), "tools/list", json!({"_meta": meta()}));
    assert_eq!(l["result"]["resultType"], "complete");
    assert_eq!(l["result"]["cacheScope"], "public");
    assert!(l["result"]["ttlMs"].as_u64().is_some());
    let r = c.req(
        json!(2),
        "tools/call",
        json!({"_meta": meta(), "name": "check", "arguments": {"model": COFFEE}}),
    );
    assert_eq!(r["result"]["resultType"], "complete");
    assert!(text(&r).starts_with("ok"), "{r}");
    // unsupported version
    let r = c.req(json!(3), "tools/list", json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01", "io.modelcontextprotocol/clientCapabilities": {}}}));
    assert_eq!(code(&r), -32022);
    assert_eq!(r["error"]["data"]["requested"], "1900-01-01");
    assert_eq!(r["error"]["data"]["supported"], json!(["2026-07-28"]));
    // missing capabilities
    let r = c.req(
        json!(4),
        "tools/list",
        json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
    );
    assert_eq!(code(&r), -32602);
}

#[test]
fn tools_list_schemas_and_size() {
    let mut c = spawn();
    c.init();
    let l = c.req(json!(2), "tools/list", json!({}));
    let tools = l["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["docs", "check", "run", "compare", "trace"]);
    for t in tools {
        assert!(!t["description"].as_str().unwrap().is_empty());
        let s = &t["inputSchema"];
        assert_eq!(s["type"], "object");
        let props = s["properties"].as_object().unwrap();
        for (k, p) in props {
            assert!(p["type"].is_string(), "{k}");
            assert!(
                p["description"].is_string() || k == "model" || k == "path",
                "{k}"
            );
        }
        if t["name"] != "docs" {
            assert!(props.contains_key("model") && props.contains_key("path"));
        }
    }
    let size = serde_json::to_string(&l["result"]["tools"]).unwrap().len();
    assert!(size < 3600, "tools/list is {size} chars");
}

#[test]
fn each_tool_works() {
    let mut c = spawn();
    c.init();
    assert!(text(&c.call("docs", json!({}))).contains("waitline"));
    assert!(text(&c.call("check", json!({"model": COFFEE}))).starts_with("ok"));
    let r = c.call(
        "run",
        json!({"model": COFFEE, "reps": 5, "seed": 3, "set": {"baristas": 2}}),
    );
    assert!(r["result"].get("isError").is_none(), "{r}");
    assert!(text(&r).contains("customer"), "{}", text(&r));
    let j = c.call("run", json!({"model": COFFEE, "reps": 5, "json": true}));
    serde_json::from_str::<Value>(text(&j)).unwrap();
    let r = c.call(
        "compare",
        json!({"model": COFFEE, "vary": {"baristas": [1, 2]}, "reps": 5}),
    );
    assert!(
        r["result"].get("isError").is_none() && text(&r).contains("baristas"),
        "{r}"
    );
    let r = c.call(
        "trace",
        json!({"model": COFFEE, "limit": 5, "rep": 0, "from": 1.5, "seed": 2}),
    );
    assert!(
        r["result"].get("isError").is_none() && !text(&r).is_empty(),
        "{r}"
    );
}

#[test]
fn model_error_is_a_tool_error() {
    let mut c = spawn();
    c.init();
    for tool in ["check", "run"] {
        let r = c.call(tool, json!({"model": BAD}));
        assert_eq!(r["result"]["isError"], true, "{r}");
        assert!(text(&r).contains("error"), "{}", text(&r));
    }
    let r = c.call("run", json!({"model": BAD, "json": true}));
    assert_eq!(r["result"]["isError"], true);
    assert_eq!(
        serde_json::from_str::<Value>(text(&r)).unwrap()["ok"],
        false
    );
}

#[test]
fn path_argument() {
    let mut c = spawn();
    c.init();
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/coffee.sim");
    assert!(text(&c.call("check", json!({"path": p}))).starts_with("ok"));
    let r = c.call("check", json!({"path": "/nonexistent/x.sim"}));
    assert_eq!(r["result"]["isError"], true);
    assert!(text(&r).contains("cannot read"));
}

/// Bad arguments are tool results with `isError`, naming the valid arguments.
fn tool_error(r: &Value) -> String {
    assert!(r.get("error").is_none(), "{r}");
    assert_eq!(r["result"]["isError"], true, "{r}");
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn bad_params() {
    let mut c = spawn();
    c.init();
    for args in [
        json!({}),
        json!({"model": COFFEE, "path": "x"}),
        json!({"model": 5}),
        json!({"model": COFFEE, "reps": "9"}),
        json!({"model": COFFEE, "reps": 100001}),
        json!({"model": COFFEE, "reps": 0}),
        json!({"model": COFFEE, "seed": -1}),
        json!({"model": COFFEE, "json": "yes"}),
        json!({"model": COFFEE, "set": {"a": "x"}}),
        json!({"model": COFFEE, "set": [1]}),
        json!({"model": COFFEE, "bogus": 1}),
        json!({"model": COFFEE, "chance": "x"}),
        json!({"model": COFFEE, "metrics": [1]}),
    ] {
        let t = tool_error(&c.call("run", args.clone()));
        assert!(
            t.contains("Valid arguments for `run`") && t.contains("chance"),
            "{args}: {t}"
        );
    }
    let t = tool_error(&c.call("trace", json!({"model": COFFEE, "limit": 10001})));
    assert!(t.contains("limit"));
    let many: Vec<u32> = (0..9).collect();
    let t = tool_error(&c.call(
        "compare",
        json!({"model": COFFEE, "vary": {"a": many, "b": many}}),
    ));
    assert!(t.contains("64"));
    for vary in [
        json!({}),
        json!([1]),
        json!({"a": 1}),
        json!({"a": []}),
        json!({"a": ["x"]}),
    ] {
        tool_error(&c.call("compare", json!({"model": COFFEE, "vary": vary})));
    }
    let t = tool_error(&c.call("docs", json!({"model": "x"})));
    assert!(t.contains("Valid arguments for `docs`: none"), "{t}");
    // still protocol errors: unknown tool, structurally invalid params
    assert_eq!(code(&c.call("nope", json!({}))), -32602);
    let r = c.req(json!(9), "tools/call", json!({"arguments": {}}));
    assert_eq!(code(&r), -32602);
    let r = c.req(
        json!(9),
        "tools/call",
        json!({"name": "docs", "arguments": [1]}),
    );
    assert_eq!(code(&r), -32602);
}

#[test]
fn run_chance_and_metrics() {
    let mut c = spawn();
    c.init();
    let r = c.call(
        "run",
        json!({"model": COFFEE, "reps": 50, "chance": ["customer.left > 100"], "metrics": ["barista.utilization"]}),
    );
    let t = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(r["result"].get("isError").is_none(), "{t}");
    assert!(t.contains("barista.utilization  mean "), "{t}");
    assert!(t.contains("\nchance\n  customer.left > 100: "), "{t}");
    let t = tool_error(&c.call("run", json!({"model": COFFEE, "chance": ["nope > 1"]})));
    assert!(t.contains("did you mean"), "{t}");
    let t = tool_error(&c.call("run", json!({"model": COFFEE, "metrics": ["nope"]})));
    assert!(t.contains("did you mean"), "{t}");
}

#[test]
fn instructions_are_short_and_name_the_arguments() {
    let mut c = spawn();
    let r = c.init();
    let i = r["result"]["instructions"].as_str().unwrap();
    assert!(i.len() < 500, "{}", i.len());
    for w in [
        "docs", "check", "compare", "set", "vary", "reps", "seed", "chance", "metrics",
    ] {
        assert!(i.contains(w), "{w}");
    }
}

#[test]
fn unknown_method_and_notifications() {
    let mut c = spawn();
    c.init();
    assert_eq!(code(&c.req(json!(5), "resources/list", json!({}))), -32601);
    // a notification (even an unknown one) gets no reply: the next reply is the ping's
    c.send_raw(r#"{"jsonrpc":"2.0","method":"notifications/whatever","params":{}}"#);
    c.send_raw(r#"{"jsonrpc":"2.0","method":"no/such"}"#);
    c.send_raw(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#);
    let r = c.req(json!(6), "ping", json!({}));
    assert_eq!(r["id"], 6);
}

#[test]
fn requests_before_initialize() {
    let mut c = spawn();
    assert_eq!(c.req(json!(1), "ping", json!({}))["result"], json!({}));
    assert_eq!(code(&c.req(json!(2), "tools/list", json!({}))), -32602);
    assert_eq!(code(&c.call("docs", json!({}))), -32602);
    c.init();
    assert!(c.req(json!(3), "tools/list", json!({}))["result"]["tools"].is_array());
}

#[test]
fn malformed_json_keeps_serving() {
    let mut c = spawn();
    c.init();
    for bad in [
        "{",
        "not json",
        r#"{"jsonrpc":"2.0","id":1,"method":"#,
        "\u{feff}[",
        "nul",
    ] {
        let r = c.raw(bad);
        assert_eq!(code(&r), -32700, "{bad}");
        assert!(r["id"].is_null());
    }
    let r = c.raw("[]");
    assert_eq!(code(&r), -32600);
    let r = c.raw(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!(code(&r), -32600);
    assert_eq!(code(&c.raw("5")), -32600);
    assert_eq!(code(&c.raw(r#"{"id":1,"method":"ping"}"#)), -32600);
    assert_eq!(
        code(&c.raw(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#)),
        -32600
    );
    assert_eq!(
        code(&c.raw(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#)),
        -32600
    );
    assert_eq!(
        code(&c.raw(r#"{"jsonrpc":"2.0","id":4,"method":7}"#)),
        -32600
    );
    assert_eq!(
        code(&c.raw(r#"{"jsonrpc":"2.0","id":4,"method":"ping","params":[1]}"#)),
        -32602
    );
    assert_eq!(c.req(json!(2), "ping", json!({}))["id"], 2);
}

#[test]
fn ids_are_echoed_exactly() {
    let mut c = spawn();
    for id in [
        json!("abc"),
        json!(0),
        json!(42),
        json!(-3),
        json!("7"),
        json!(9007199254740993_u64),
        json!(""),
    ] {
        let r = c.req(id.clone(), "ping", json!({}));
        assert_eq!(r["id"], id);
    }
    let raw = c.raw(r#"{"jsonrpc":"2.0","id":123456789012345678,"method":"ping"}"#);
    assert_eq!(raw["id"].as_u64(), Some(123456789012345678));
}

#[test]
fn version_negotiation() {
    for (asked, got) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("2099-01-01", "2025-11-25"),
        ("2026-07-28", "2025-11-25"),
        ("garbage", "2025-11-25"),
    ] {
        let mut c = spawn();
        let r = c.req(
            json!(1),
            "initialize",
            json!({"protocolVersion": asked, "capabilities": {}}),
        );
        assert_eq!(r["result"]["protocolVersion"], got, "{asked}");
    }
    let mut c = spawn();
    assert_eq!(
        code(&c.req(json!(1), "initialize", json!({"protocolVersion": 5}))),
        -32602
    );
    assert_eq!(code(&c.req(json!(1), "initialize", json!({}))), -32602);
}

#[test]
fn long_line_is_a_parse_error_and_server_survives() {
    let mut c = spawn();
    c.init();
    let big = "x".repeat(9 << 20);
    let r = c.raw(&big);
    assert_eq!(code(&r), -32700);
    assert_eq!(c.req(json!(2), "ping", json!({}))["id"], 2);
}

fn lcg(s: &mut u64) -> u64 {
    *s = s
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *s >> 33
}

#[test]
fn robustness_under_garbage() {
    let valid = [
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"run","arguments":{"model":COFFEE,"reps":2}}}).to_string(),
        json!({"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2025-06-18"}}).to_string(),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"compare","arguments":{"model":COFFEE,"vary":{"baristas":[1,2]},"reps":2}}}).to_string(),
    ];
    let wrong = [
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":5,"arguments":7}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"trace","arguments":{"limit":-1,"rep":1e99,"from":"x"}}}"#,
        r#"{"jsonrpc":"2.0","id":[1],"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"run","arguments":{"model":"unit min","reps":1e300,"seed":1e300,"set":{"a":null}}}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":null}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":null}"#,
        r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":null}}"#,
    ];
    let mut lines: Vec<Vec<u8>> = vec![];
    let mut s = 12345u64;
    for i in 0..4000 {
        let v = &valid[(lcg(&mut s) % 5) as usize];
        let line: Vec<u8> = match i % 6 {
            0 => (0..lcg(&mut s) % 200).map(|_| lcg(&mut s) as u8).collect(),
            1 => v.as_bytes()[..(lcg(&mut s) as usize % v.len())].to_vec(),
            2 => wrong[(lcg(&mut s) % 8) as usize].as_bytes().to_vec(),
            3 => {
                let mut b = v.as_bytes().to_vec();
                let k = lcg(&mut s) as usize % b.len();
                b[k] = lcg(&mut s) as u8;
                b
            }
            4 => format!(
                "{}1{}",
                "[".repeat(1 + (lcg(&mut s) % 5000) as usize),
                "]".repeat(3)
            )
            .into_bytes(),
            _ => v.as_bytes().to_vec(),
        };
        lines.push(
            line.into_iter()
                .map(|b| if b == b'\n' { b' ' } else { b })
                .collect(),
        );
    }
    let mut input: Vec<u8> = lines.join(&b'\n');
    input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":\"final\",\"method\":\"ping\"}\n");

    let mut child = Command::new(env!("CARGO_BIN_EXE_waitline"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let w = std::thread::spawn(move || stdin.write_all(&input).unwrap());
    let o = child.wait_with_output().unwrap();
    w.join().unwrap();
    assert_eq!(o.status.code(), Some(0));
    let out = String::from_utf8(o.stdout).unwrap();
    let mut last = Value::Null;
    for l in out.lines() {
        let v: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("stdout line {l:?}: {e}"));
        assert_eq!(v["jsonrpc"], "2.0");
        assert!(v.get("result").is_some() ^ v.get("error").is_some(), "{l}");
        last = v;
    }
    assert_eq!(last["id"], "final");
    assert_eq!(last["result"], json!({}));
}

#[test]
fn audit2_limits_and_arguments() {
    let mut c = spawn();
    c.init();
    let flood = "arrive a every 1 { delay 1 }\nrun 1e12 reps 3\n";
    // time limit: validated, then enforced, with no CLI advice in the text
    for bad in [json!(0), json!(3601), json!("x")] {
        let r = c.call("run", json!({"model": COFFEE, "time_limit": bad}));
        assert!(tool_error(&r).contains("time_limit"), "{r}");
    }
    let t = std::time::Instant::now();
    let r = c.call("run", json!({"model": flood, "time_limit": 0.3}));
    let e = tool_error(&r);
    assert!(e.contains("time_limit") && !e.contains("--time"), "{e}");
    assert!(t.elapsed().as_secs_f64() < 30.0);
    // reps and seed bounds; integer-valued floats are accepted
    assert!(text(&c.call("run", json!({"model": COFFEE, "reps": 20.0}))).contains("20 reps"));
    tool_error(&c.call("run", json!({"model": COFFEE, "reps": 20.5})));
    tool_error(&c.call("run", json!({"model": COFFEE, "reps": 100001})));
    tool_error(&c.call("run", json!({"model": COFFEE, "seed": 9007199254740993u64})));
    assert!(
        !text(&c.call(
            "run",
            json!({"model": COFFEE, "seed": 9007199254740992u64, "reps": 2})
        ))
        .is_empty()
    );
    // vary overflow and duplicate-free scenario count
    let r = c.call("compare", json!({"model": COFFEE, "vary": {"baristas": [-9223372036854775808i64, 9223372036854775807i64]}, "reps": 2}));
    tool_error(&r);
    // error text must not tell an agent to run a CLI command
    let r = c.call(
        "run",
        json!({"model": COFFEE, "chance": ["finish_time > 1"]}),
    );
    assert!(!tool_error(&r).contains("waitline run"));
    let r = c.call("run", json!({"model": COFFEE, "metrics": ["nope"]}));
    assert!(!tool_error(&r).contains("waitline run"));
    // /dev/zero and a directory fail fast
    for p in ["/dev/zero", "/tmp"] {
        let r = c.call("check", json!({"path": p}));
        assert!(tool_error(&r).contains("regular file"), "{r}");
    }
    // no jsonrpc and no id: no reply (the next reply is for the ping)
    c.send_raw(r#"{"method":"ping"}"#);
    let r = c.req(json!(9), "ping", json!({}));
    assert_eq!(r["id"], json!(9), "{r}");
}
