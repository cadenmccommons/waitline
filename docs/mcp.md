# waitline over MCP

`waitline mcp` serves the same commands as the CLI to an AI agent over the Model Context Protocol (stdio, newline-delimited JSON-RPC 2.0). It reads stdin, writes only protocol messages to stdout, and exits 0 when stdin closes.

Protocol: implements revision 2026-07-28 (stateless; every request carries `_meta`, plus `server/discover`) and, for clients that still open with `initialize`, the handshake revisions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05. The server picks the era from how the client opens. If a client asks `initialize` for a version it does not know, the reply names 2025-11-25. Batch arrays are rejected (-32600), as no current revision allows them.

## Register the server

Install the binary first (`cargo install --path .`, or use the full path to `target/release/waitline`).

Claude Code:

```
claude mcp add waitline -- waitline mcp
```

Claude Desktop (`claude_desktop_config.json`) and most other clients:

```json
{
  "mcpServers": {
    "waitline": { "command": "waitline", "args": ["mcp"] }
  }
}
```

Any client that launches a stdio server works the same way: command `waitline`, argument `mcp`.

## Tools

Every tool except `docs` takes `model` (the model source text) or `path` (a file to read instead). Give exactly one.

| Tool | Arguments |
|---|---|
| `docs` | none. Returns the language reference; the agent should call it once before writing a model. |
| `check` | `model`/`path`, `set` |
| `run` | `model`/`path`, `set` (object name -> number), `reps` (max 100000), `seed`, `time_limit`, `metrics` (array of names or dotted prefixes: show only these), `chance` (array of `'METRIC OP VALUE'` strings, e.g. `finish_time > 1560`: chance with a 95% interval), `json` (default false) |
| `compare` | `model`/`path`, `vary` (object name -> array of numbers, at most 64 scenarios), `set`, `metrics` (array of strings), `all`, `reps`, `seed`, `time_limit`, `json` |
| `trace` | `model`/`path`, `set`, `seed`, `time_limit`, `rep` (default 0), `limit` (default 200, max 10000), `from` (default 0), `json` |

Integer arguments accept whole numbers written as `20.0`. `seed` is a whole number up to 2^53.

## Limits and blocking

The server handles one request at a time: a call blocks every other request until it returns. To bound that, `run`, `compare` and `trace` take `time_limit` (seconds, default 60, max 3600). When it passes, the call fails with `isError: true` and says how far the run got; use fewer `reps`, a shorter run or a higher `time_limit`. A request that stores more than 100,000,000 values (waits, records, calendar entries, entities) at once also fails with `isError`; shorten the run or lower `reps`. Messages never suggest CLI flags; for per-replication numbers call `run` with `json: true`.

`path` reads any regular file the server process can read (not a FIFO or device, at most 8 MiB), and diagnostics can echo lines from it. Only give an agent `path` access if it may read those files.

A message with neither `jsonrpc` nor `id` gets no reply.

A model with errors is a tool-level error: the result has `isError: true` and the text is the rendered diagnostics, so the agent can fix the model. Bad arguments (wrong type, missing, both or neither of `model`/`path`, an unknown argument, `reps` or `limit` out of range, a bad `chance` condition or unknown metric name) are also tool-level errors: `isError: true`, with a message that names the tool's valid arguments, so the calling model can correct itself. JSON-RPC `-32602` is kept for an unknown tool name and for a `tools/call` whose `params` are structurally invalid (no `name`, or `arguments` not an object). Warnings from a successful call follow the output after a blank line.

## Example exchange

```
-> {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"demo","version":"1"}}}
<- {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"waitline","version":"0.1.0"},"instructions":"waitline simulates queueing systems. Call `docs` once ..."}}
-> {"jsonrpc":"2.0","method":"notifications/initialized"}
-> {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"run","arguments":{"model":"unit min\nresource barista 1\narrive customer every exp(2) { use barista for tri(1, 1.5, 3) }\nrun 8h reps 20","reps":20}}}
<- {"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"waitline 0.1.0 | model | run 480 min x 20 reps | ..."}]}}
```
