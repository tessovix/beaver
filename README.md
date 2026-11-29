# Beaver

Beaver is a token meter and a local proxy for AI coding agents. It runs on your machine. By
Tessovix.

**NOTE:** There is no release from this repository yet. Build from source.

```bash
cargo build --release -p tessovix-beaver
./target/release/beaver ui
```

## What works today

| Command | Meaning |
|---|---|
| `beaver meter` | Tokens and cost from the local Claude Code logs |
| `beaver ui` | The same report as a web page on your machine |
| `beaver serve` | Local proxy that records one row for each request, with no content |
| `beaver setup claude-code\|codex\|opencode` | Point an agent at the proxy; `--remove` undoes it |
| `beaver autostart on\|off` | Start `beaver serve` at login |
| `beaver report` | Statistics from the proxy rows |

Beaver sends no usage data to Tessovix or to another party. The proxy sends your request to the
provider that you use, with your own key.

## Proxy

`beaver serve` listens on `127.0.0.1:4000`. It sends each request to the provider with your key.

**NOTE:** For Claude Code, use an Anthropic API key. Beaver does not accept a Claude subscription
sign-in.

- `beaver serve` returns 403 for such a sign-in. It sends the request nowhere.
- `beaver setup claude-code` needs `ANTHROPIC_API_KEY` (environment, or `env` in the settings
  file) or `apiKeyHelper` in the settings file. Without one, it writes nothing.
- `beaver setup claude-code --remove` always works without a key.

## Token meter

`beaver meter` reads the Claude Code session logs on your machine. It shows where the tokens and
the money go. It does not use the network.

```bash
beaver meter --days 7
```

| Option | Meaning |
|---|---|
| `--days N` | Count the last N days (default 30) |
| `--project TEXT` | Count the lines whose working directory contains TEXT |
| `--dir PATH` | Read only this log directory |
| `--json` | Print JSON |

- Without `--dir`, it reads `projects` in each directory of `$CLAUDE_CONFIG_DIR` (a comma list).
- Without that variable, it reads `~/.config/claude/projects` and `~/.claude/projects`, if they
  exist. `$XDG_CONFIG_HOME` replaces `~/.config`.
- It reads only `.jsonl` files, each file one time. It does not follow symbolic links below a log
  directory.
- It uses the list price for a request with a non-standard speed. The real price can be higher.
- For a request with more than 1 iteration, it uses the top level counters.
- The output shows the number of requests of these two types.
- The output has no prompt text, tool text, file path, or working directory.
- The output has model names, tool names, and the first 8 characters of session ids.
- Costs are list price estimates. `prices.json` in the Beaver data directory changes the prices.
- Token counts of tool results are estimates.

## Local web page

`beaver ui` starts a page with the meter report and opens the browser. You do not install another
tool.

```bash
beaver ui
```

| Option | Meaning |
|---|---|
| `--listen ADDR` | `127.0.0.1` or `[::1]` with a port (default `127.0.0.1:4001`) |
| `--no-open` | Do not open the browser |

- The page shows the cost by token type, the models, the sessions, and the tools with errors.
- Select the period, or type a part of a project path.
- The page reads the same log directories as `beaver meter`.
- It has no sign-in. Another user of the same machine can read the report while it runs.
- Stop it with Ctrl-C.

## Local model

One model name can go to your own engine. The other requests still go to the provider.

1. Start the engine.
   ```bash
   llama-server -m model.gguf --alias my-model --host 127.0.0.1 --port 8081
   ```
2. Start Beaver.
   ```bash
   beaver serve --local-url http://127.0.0.1:8081 --local-model my-model
   ```
3. Select `my-model` in the agent. For example, run `claude --model my-model`.

```mermaid
flowchart LR
    A["Agent"] --> B["beaver<br/>127.0.0.1:4000"]
    B -->|"model = my-model<br/>no key"| E["Your engine"]
    B -->|"other models<br/>your key"| P["Provider"]
```

- The chat completions, Messages, and Responses APIs and the token count routes work.
- When the engine is down, Beaver returns 502. It does not send the request to the provider.
- An agent can make background requests with other model names. Those go to the provider.
- Tool calls depend on the model. The two Qwen2.5-Coder models that we tested returned tool calls
  as text, so an agent could not run its tools.
- llama-server skips Responses tools whose type is not `function`.

## Development

```bash
scripts/check.sh
```

See `CONTRIBUTING.md` for changes and `SECURITY.md` for security reports.

## License

Apache-2.0. See `LICENSE` and `NOTICE`.
