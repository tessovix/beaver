# Beaver

Beaver is a token meter and a local proxy for AI coding agents. It runs on your machine. By
Tessovix.

**NOTE:** There is no release from this repository yet. Build from source.

```bash
cargo build --release -p tessovix-beaver
./target/release/beaver
```

## What works today

| Command | Meaning |
|---|---|
| `beaver` | Start the proxy and the web page in one process, and open the browser |
| `beaver meter` | Tokens and cost from the local Claude Code logs |
| `beaver ui` | The web page without the proxy |
| `beaver serve` | Local proxy that records one row for each request, with no content |
| `beaver setup claude-code\|codex\|opencode` | Point an agent at the proxy; `--remove` undoes it |
| `beaver autostart on\|off` | Start `beaver serve` at login |
| `beaver report` | Statistics from the proxy rows |

Beaver sends no usage data to Tessovix or to another party. The proxy sends your request to the
provider that you use, with your own key.

## Proxy

`beaver serve` listens on `127.0.0.1:4000` by default. [Ports](#ports) shows how to change the
port. `--listen ADDR` selects a full address. It sends each request to the provider with your key.

**NOTE:** For Claude Code, use an Anthropic API key. Beaver does not accept a Claude subscription
sign-in.

- `beaver serve` returns 403 for such a sign-in. It sends the request nowhere.
- `beaver setup claude-code` needs `ANTHROPIC_API_KEY` (environment, or `env` in the settings
  file) or `apiKeyHelper` in the settings file. Without one, it writes nothing.
- `beaver setup claude-code --remove` always works without a key.

`beaver setup` uses the port of `BEAVER_PORT`, else the port of the settings. `--url URL` selects
a different proxy address. With `--url`, `--remove` also works when the settings file is not
valid. Setup removes a value only when it is equal to that address.

On Linux, setup keeps the mode of a config file and of its backup. Only you can read a new config
file that setup makes.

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

## Web page

`beaver` starts the proxy and the web page in one process. Then it opens the browser. You do not
install another tool.

```bash
beaver
```

| Option | Meaning |
|---|---|
| `--port N` | Proxy port (default 4000) |
| `--ui-port N` | Web page port (default 4001) |
| `--no-open` | Do not open the browser |

The proxy and the page of `beaver` listen on `127.0.0.1`.

`beaver ui` starts only the page. Its options are `--listen ADDR` (`127.0.0.1` or `[::1]` with a
port) and `--no-open`.

| View | Contents |
|---|---|
| Overview | Cost by token type, models, sessions, and tools with errors, from the `meter` logs |
| Agents | The state of each agent, with Connect and Remove buttons |
| Settings | Both ports, local model, start at login, and the state of the proxy |

- Connect and Remove first show the file, the key, the old value, the new value, and the backup.
  Beaver writes only after you select Confirm.
- If the old value or the new value changes after the preview, Beaver writes nothing. For
  example, the proxy port changed. Look at the change again.
- The program prints the address of the page. The address ends with a token that is new for each
  run. The Agents and Settings views need that address.
- Stop the program with Ctrl-C. This also stops the proxy that `beaver` started.
- If a Beaver proxy already runs on the port, `beaver` starts only the page.
- If a different program uses the port, `beaver` stops with an error.
- The proxy and the page must use different ports.
- If a flag or a variable sets a port, the Settings view says so and shows the port in use.
- The start at login runs `beaver serve`. A change on the page applies at the next login.
  `beaver autostart on|off` also starts or stops the proxy immediately.

Security of the page:

- It listens on a loopback address only, and it checks the `Host` header of each request.
- Each change needs the origin of the page and the token.
- **WARNING:** The page has no sign-in. Another user of the same machine can read the report while
  it runs. That user can also see the command line of the browser, which holds the token. With
  the token, that user can change your Beaver settings and agent connections. Do not run the page
  on a machine that you share with persons you do not trust.

## Ports

The first value in this list applies to a port.

| Order | Proxy | Web page |
|---|---|---|
| 1. Command line | `beaver --port N`, `beaver serve --listen ADDR` | `beaver --ui-port N`, `beaver ui --listen ADDR` |
| 2. Environment | `BEAVER_PORT` | `BEAVER_UI_PORT` |
| 3. Settings file | `port` | `ui_port` |
| 4. Default | 4000 | 4001 |

- A port from a flag with a number, a variable, or the settings file is from 1024 to 65535.
- A connected agent uses the proxy port of `BEAVER_PORT` or of `beaver --port`, if one is set.
  Else it uses `port` of the settings.
- `beaver setup` does not see the `--port` flag of a different process.

## Settings

The settings file is `settings.json` in `%APPDATA%\beaver` on Windows. On Linux it is in
`$XDG_CONFIG_HOME/beaver` or `~/.config/beaver`. With no file, Beaver uses the defaults.

```json
{
  "port": 4000,
  "ui_port": 4001,
  "local": {"url": "http://127.0.0.1:8081", "model": "my-model"}
}
```

| Key | Meaning |
|---|---|
| `port` | Proxy port from 1024 to 65535 (necessary in the file) |
| `ui_port` | Web page port from 1024 to 65535, not equal to `port` (default 4001) |
| `local` | `null`, or the address and the model name of your engine |

- Beaver does not accept a file with an unknown key or a wrong value. The page can replace it.
- A change of `local` applies to a running proxy in some seconds. If the file goes away or is not
  valid, the proxy keeps the last good value.
- A change of a port needs a restart of Beaver.
- After a change of `port`, connect each agent again.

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
   As an alternative, set the local model on the Settings view of `beaver`. The options and the
   variables `BEAVER_LOCAL_URL` and `BEAVER_LOCAL_MODEL` replace the settings file.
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
