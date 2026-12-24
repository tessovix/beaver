# Beaver

Beaver is a token meter and a local proxy for AI coding agents. It runs on your machine. By
Tessovix.

Install a release:

```bash
curl -fsSL https://beaver.tessovix.com/install.sh | sh   # Linux
irm https://beaver.tessovix.com/install.ps1 | iex        # Windows (PowerShell)
```

Or build from source:

```bash
cargo build --release -p tessovix-beaver
./target/release/beaver
```

## What works today

| Command | Meaning |
|---|---|
| `beaver` | Start the proxy and the web page in one process, and open the browser |
| `beaver meter` | Tokens and cost from the local logs of five coding agents |
| `beaver ui` | The web page without the proxy |
| `beaver serve` | Local proxy that records one row for each request, with no content |
| `beaver setup claude-code\|codex\|opencode` | Point an agent at the proxy; `--remove` undoes it. `beaver setup opencode --provider ID` adds a [saved provider](#opencode-with-a-saved-provider) |
| `beaver autostart on\|off` | Start `beaver serve` at login |
| `beaver update [--check]` | Install the newest release, or only check for it. Beaver also does this by itself, at most one time each day |
| `beaver report` | Statistics from the proxy rows and from [delegation](#plugin-for-claude-code) |
| `beaver mcp` | The tools of delegation for a coding agent, on standard input and output |
| `beaver nudge status\|on\|off` | Say if the [context notice](#context-notice) is on, or turn it on or off |
| `beaver saver effort off\|shadow\|ab\|on` | Turn off, keep in shadow mode, test (A/B), or turn on the [effort advice](#effort-advice-shadow-mode-and-ab-test). On: every session sees the advice |
| `beaver saver route off\|shadow\|on` | Turn off, keep in shadow mode, or turn on the [subagent route](#subagent-route). On: Beaver picks the model for each subagent |
| `beaver hook context-nudge` | The hook of the plugin that shows the context notice. Claude Code runs it; you do not |
| `beaver hook subagent-route` | The hook of the plugin that routes subagents. Claude Code runs it; you do not. It stores no task text |
| `beaver telemetry show\|status\|on\|off` | Print the next [usage report](#usage-report), say if it is on, off, or not asked yet, or save your answer |

Beaver sends no usage data to Tessovix or to another party unless you answer yes to the
[usage report](#usage-report). The proxy sends your request to the
provider that you use, with your own key. You can save that key in Beaver
([Saved keys](#saved-keys)).

Beaver also asks `api.freellmapi.co` for a list of free models when you open the Providers view,
at most one time each day. The request has no key and none of your data
([Suggested free providers](#suggested-free-providers)).

## Update

When you run `beaver`, `beaver ui`, or `beaver serve` on Linux, Beaver checks `beaver.tessovix.com` for a newer release, at most one time each day. The request has no identifier and none of your data. Beaver downloads the new program, checks the Ed25519 signature of the release and the SHA-256 digest of the program, keeps the old one as `beaver.old`, and replaces itself. Run Beaver again to use the new version. No background service runs.

To turn this off, set `BEAVER_NO_UPDATE=1`, or set `update.auto` to `false` in the settings file. `beaver update` still works by hand. Beaver does not update itself in a container, in a read only folder, or when it runs from a `target` folder of a build.

## Proxy

`beaver serve` listens on `127.0.0.1:4000` by default. [Ports](#ports) shows how to change the
port. `--listen ADDR` selects a full address. It sends each request to the provider with your key.
A request with the Beaver key goes to a [saved provider](#saved-keys).

**NOTE:** For Claude Code, use an Anthropic API key. Beaver does not accept a Claude subscription
sign-in.

- `beaver serve` returns 403 for such a sign-in. It sends the request nowhere.
- On a loopback address, the proxy accepts only the host names `127.0.0.1`, `[::1]`, and
  `localhost`. It returns 403 for a different `Host` name. This stops DNS rebinding. With
  `--listen` on a different address, the proxy accepts each name.
- `beaver setup claude-code` needs `ANTHROPIC_API_KEY` (environment, or `env` in the settings
  file) or `apiKeyHelper` in the settings file. Without one, it writes nothing.
- `beaver setup claude-code --remove` always works without a key.

`beaver setup` uses the port of `BEAVER_PORT`, else the port of the settings. `--url URL` selects
a different proxy address. With `--url`, `--remove` also works when the settings file is not
valid. Setup removes a value only when it is equal to that address.

On Linux, setup keeps the mode of a config file and of its backup. Only you can read a new config
file that setup makes.

## Saved keys

You can save your provider keys in Beaver. Your agent then needs only one key: the Beaver key.

1. Start `beaver`, and open the **Providers** view of the web page.
2. Add a provider: select a preset, or type the base address. Beaver removes a final `/v1`.
3. Add a key to the provider. The page then gets the [model list](#model-list).
4. Select the provider for each API that your agent uses.
5. **CAUTION:** Beaver shows the new key one time. Select **Make a new Beaver key**, and copy
   the key immediately.
6. In your agent, set the base address to the proxy. Use the Beaver key as the API key.

```mermaid
flowchart LR
    A["Agent"] -->|"Beaver key"| B["beaver proxy"]
    A2["Agent"] -->|"own key"| B
    B -->|"saved key"| S["Selected provider"]
    B -->|"own key"| D["Default provider"]
```

The proxy with the Beaver key:

- It accepts the key in `Authorization: Bearer` and in `x-api-key`.
- It removes each header of your agent with `auth`, `api-key`, `apikey`, `token`, `secret`,
  `cookie`, or `account` in its name. It also removes `openai-organization` and `openai-project`.
- It then adds the saved key. The other headers stay, for example `anthropic-version`.
- It sends the first [usable key](#usable-keys). It does not try the next key after an error,
  unless [key rotation](#key-rotation) is on for the provider.
- If that key has [Free only](#free-only), it sends only requests for free models.
- It does not change the model name, and it does not translate between APIs.
- It serves only the paths below `/v1`.
- It does not follow a redirect of the provider. It returns 502.
- It returns 400 if the API has no selected provider, or the provider has no usable key.
- It returns 400 if the provider address is this machine at the port of the proxy.
- A request for your [local model](#local-model) goes to your engine, with no key.

| API | Paths | Header that holds the saved key |
|---|---|---|
| Messages | `/v1/messages...` | `x-api-key`, or `Authorization: Bearer` (a provider setting) |
| Responses | `/v1/responses...` | `Authorization: Bearer` |
| Chat completions | `/v1/chat/completions` | `Authorization: Bearer` |

A different path counts as Messages if the request has the `anthropic-version` header. Else it
counts as chat completions.

These rules apply to the keys:

- A value that starts with `beaver-` and is not the current key gets 401. Nothing leaves Beaver.
- A request without the Beaver key never gets a saved key. It goes on with the key of your agent.
- A new Beaver key replaces the old key. Beaver saves only its SHA-256 hash.
- Beaver does not save a Claude subscription sign-in. The proxy also refuses it with the Beaver
  key.
- A base address starts with `https://`. `http://` works only for `127.0.0.1`, `[::1]`, and
  `localhost`.
- A new base address removes the saved keys of that provider. Type them again.
- Beaver saves 32 providers at the most, and 32 keys for each provider.
- A running proxy reads the changes in some seconds. If `providers.json` is missing or not valid,
  the proxy has no Beaver key and no provider.

### Usable keys

The proxy, delegation, and the model list use only the usable keys of a provider:

- A usable key is on, and has the same [Free only](#free-only) value as the first key.
- The first key is the first one that is on, or that Beaver turned off. So a key that Beaver
  turns off does not move your requests from a free key to a paid key, or the reverse.
- To change that, enable or disable the key that Beaver turned off. This applies also with
  rotation off.

### Key rotation

Rotation lets the proxy use the next saved key of the selected provider after a key error or a
rate limit. Each provider has a switch **Use the next key after a limit or a key error**. It is
off until you turn it on.

**WARNING:** A provider can forbid this. It can block these keys and your accounts, also paid
ones. Read the [terms of use](TERMS.md) and the terms of your provider.

```mermaid
flowchart TD
    R["Request with the Beaver key"] --> F{"A key with no pause?"}
    F -->|"no"| L["429 from Beaver, nothing goes out"]
    F -->|"yes"| S["Send with the first such key"]
    S --> Q{"401, 402, 429, or a 403 block?"}
    Q -->|"no"| C["The client gets the reply"]
    Q -->|"yes"| N{"A further key, and 45 s or less?"}
    N -->|"yes"| S
    N -->|"no"| C
```

The proxy uses the [usable keys](#usable-keys), in their order. It uses the first key with no
pause until that key fails. It does not take turns.

| Reply of the provider | What Beaver does |
|---|---|
| 429 | Pauses the key for the time of `Retry-After` (24 hours at the most). With no time: 60 seconds, which doubles for each further 429 of the key, up to 10 minutes. A 429 during a pause of the key does not count. A success starts the count again |
| 402 | Pauses the key for 1 hour |
| 401 | Tries the next key. If a later key of the same request succeeds, turns off each key that got 401. Else pauses them for 1 hour |
| 403 with the word `suspended`, `banned`, `revoked`, or `deactivated` in the first 64 KiB | Turns off the key |
| Each other 403 | Returns the reply unchanged |

- Beaver tries each key one time for each request at the most. It starts no new try after 45
  seconds. A try that runs can take longer.
- If no further key can be used, the client gets the last reply of the provider.
- If each key is paused, Beaver replies 429 with `Retry-After`. Nothing leaves Beaver.
- A key that Beaver turned off stays off until you change it, for example with **Enable**. The
  page shows the reason.
- A new base address turns rotation off.
- The proxy keeps the pauses in memory. A restart ends them. The page can show an old pause
  until the proxy writes the next change.
- One request gives one profile row, for the reply that the client gets.
- [Delegation](#plugin-for-claude-code) and the model list use the first usable key. They do
  not rotate.

Beaver does **not** do these:

- It does not change the provider or the model.
- It does not try again after a 5xx reply, a network error, a timeout, or a redirect. A second
  send can cost two times.
- It does not try again after the first byte of a reply goes to your agent.
- It does not count your quota. A provider decides its limits.
- It does not rotate a request without the Beaver key, or a request for your local model.
- It does not make accounts or keys.

### Model list

Beaver gets the model list of each provider from `/v1/models`, with the first
[usable key](#usable-keys).

- It gets the list after you add a key on the page, and when you select **Update model list**.
- A running proxy gets it again each 6 hours, and at its start if the list is older.
- The page shows the models, the free models, the prices, the age of the list, and the last
  error.
- A failed update keeps the last good list. A new base address removes the use of the old list.
- The request takes 30 seconds at the most. Beaver reads 8 MiB and 3000 models at the most.
- It skips a model id that is not 1 to 200 visible ASCII characters.
- It does not follow a redirect, and it never sends the key to the port of the proxy.

A model is **free** only if all of these are true:

- Each price in the list is zero. A negative price or an unreadable price is not zero.
- The input price and the output price are zero, or the access tier of the model is `free`.
- If the list shows an access tier, the tier is `free`.
- If the list shows a minimum plan price (`min_plan_usd`), that price is the number 0.
- If the list shows output types, the model gives only text.

A model with no price and no free tier is not free. Beaver does not use the name of a model.

The profile row of a request to a saved provider uses the price of its list for that exact model
id. This price replaces a Beaver price and a `prices.json` price. A free model costs 0. The list
has no price for a long prompt, so such a cost can be too low. With no list price, Beaver uses its
own price table. The default provider never gets a price from a list.

### Free only

Each key has a **Free only** switch. It applies when that key is the first
[usable key](#usable-keys). It applies only to a request with the Beaver key. Your local model
has no such rule. With [key rotation](#key-rotation), each key that the proxy uses has the same
value.

- `GET /v1/models` gives only the free models. Beaver replies itself.
- Each other request, except `GET` and `HEAD`, must name a free model in a JSON object.
- Such a request goes only to `/v1/chat/completions`, `/v1/messages`,
  `/v1/messages/count_tokens`, `/v1/responses`, or `/v1/responses/input_tokens`.
- The list must be 24 hours old at the most.
- Beaver refuses a compressed body. It also refuses a checked field that occurs two times, or
  that has a different case.
- It refuses `models`, `plugins`, `preset`, `fallbacks`, or `fallback_models` with a value. An
  empty value passes.
- It refuses `web_search_options` with a value. Only `null` passes.
- It refuses a tool with a type that is not `function` or `custom`.
- It does not send `x-http-method-override`, `x-http-method`, or `x-method-override`.
- A refused request gets 403. Beaver sends nothing.

**WARNING:** Beaver reads the list of the provider. The provider decides what it charges. Set a
spend limit at the provider if it has one.

**NOTE:** Some agents send a tool of the provider, such as a web search, or compress the body.
Turn that feature off for a **Free only** key.

### Suggested free providers

The Providers view suggests providers that have free models. The model data comes from the free
tier of the public monthly catalog of
[freellmapi](https://github.com/tashfeenahmed/freellmapi) (MIT license). This tier is about 30 days
late.

1. Open the **Providers** view, and read the label and the source of a suggestion.
2. Select **Use this provider**. Beaver fills the **Add a provider** form, and saves nothing.
3. For Cloudflare, replace `ACCOUNT_ID` in the base address with your account id.
4. Select **Add provider**, then add your key.

```mermaid
flowchart LR
    P["Providers view"] -->|"no key"| C["api.freellmapi.co"]
    C -->|"signed catalog"| V["Signature check"]
    V --> F["catalog.json"] --> P
```

These rules apply to the catalog:

- Only the web page asks for the catalog. The proxy never asks.
- The page asks at most one time each day when you open the view. **Update suggestions** asks at
  most one time each minute.
- The request is `GET https://api.freellmapi.co/v1/latest` with the user agent `beaver`. The
  service sees your network address.
- Beaver checks the Ed25519 signature with a key that is in the program. It refuses a version
  that is older than the saved version.
- It reads 4 MiB and 5000 models at the most, and waits 30 seconds. It does not follow a
  redirect.
- A failed update keeps the last good catalog. `catalog.json` in the data directory
  ([Saved hours](#saved-hours)) holds it. On Linux, only your user can read this file.
- The page shows only the providers that Beaver knows, and only their text chat models.
  Beaver knows 38 providers. 8 come first. The other 30 come below the label **Not checked by
  Beaver: privacy unknown**. Beaver did not read their privacy terms. Each of them can keep or
  train on your prompts.
- The training label and the retention text come from a table in Beaver, not from the catalog.
  A **Yes** or **No** label has an official source and the date of the check.
- The label **Unknown** means: treat the provider as one that trains on your data. A saved
  provider with a known base address also shows its label.

**WARNING:** A provider can change its terms and its limits at any time. Read its terms before you
send data.

**NOTE:** [Free only](#free-only) works only if the model list of the provider shows prices or a
free access tier.

### Key storage

| File | Location | Content |
|---|---|---|
| `providers.json` | Config directory ([Settings](#settings)) | Addresses, encrypted keys, selected providers, hash of the Beaver key |
| `master.key` | Data directory ([Saved hours](#saved-hours)) | 32 random bytes that encrypt the keys |
| `models.json` | Data directory | The model list of each provider. It has no key |
| `providers.lock` | Config directory | Empty. Only one Beaver process at a time changes `providers.json` |
| `key-state.json` | Data directory | The pauses of [key rotation](#key-rotation): key ids, times, and statuses. It has no key |

- Beaver encrypts each key with AES-256-GCM. The page shows only the last 4 characters of a key
  that has 12 characters or more. There is no export.
- On Linux, only your user can read these files.
- `BEAVER_MASTER_KEY` (64 hexadecimal characters) replaces `master.key`. Set it for each Beaver
  process, also for the start at login.
- If the master key is missing or wrong, Beaver uses no saved key and shows an error. You can only
  remove keys and providers.
- If you lose the master key, remove the saved keys. Then add them again.

**WARNING:** The encryption protects a copied file, or a backup of one of the two directories. It
does not protect against a program that runs as your user. Such a program can read both files.

**WARNING:** With `--listen` on a network address, other machines can reach the proxy. The Beaver
key then travels without encryption. Keep the proxy on a loopback address.

## Plugin for Claude Code

With the plugin, Claude Code can give a task to a model of a [saved provider](#saved-keys). Beaver
sends the request with your saved key. Your Claude requests do not go through Beaver.

1. Build Beaver, and put the `beaver` program in your `PATH`.
2. Add the marketplace: `claude plugin marketplace add tessovix/beaver`. As an alternative, use
   the path of your copy of this repository.
3. Install the plugin: `claude plugin install beaver@tessovix`.
4. Start `beaver`, and open the **Providers** view. Save a provider and a key.
5. **WARNING:** The task and the files that it names go to this provider. A free provider can
   keep them or train a model on them. Then turn on **Allow delegation** for the provider.

The plugin starts `beaver mcp`. It has a skill, `delegate`, that tells Claude which tasks to give
to a provider and to check each reply. It has one hook, the [context notice](#context-notice). It does not change `ANTHROPIC_BASE_URL`, and it
does not read a sign-in file.

**NOTE:** On Windows, Claude Code runs a hook with Git Bash, or with PowerShell when Git Bash is
not installed. The hook command has no shell syntax, so it works in both. Put `beaver.exe` in your
`PATH`; the installer does this.

### Claude Desktop

The plugin is for people who use a Claude subscription (Pro, Max, Team, Enterprise). Their requests
do not go through the proxy. Install the `beaver` program first, and put it in your `PATH`.

**Add the plugin by link, in the app:**

1. Open **Customize**, then **Plugins**.
2. Select **Add**, then **Add marketplace**.
3. Type `tessovix/beaver` (or `https://github.com/tessovix/beaver`), then add the plugin
   `beaver`.

- **Code tab:** it is Claude Code. Select **+** next to the prompt box, then **Add plugins**. Or
  type `/plugin marketplace add tessovix/beaver` in a session.
- **Pro and Max:** you add the marketplace yourself.
- **Team and Enterprise:** an Owner can limit the marketplaces and plugins that members can add
  (managed settings `strictKnownMarketplaces`, `blockedMarketplaces`). If the add is refused, ask
  an Owner to allow `tessovix/beaver`.
- No `claude://` link that installs a plugin exists in the Claude documents.

**CAUTION:** Do not use **Add custom connector** (the admin page of connectors, or **Customize**,
then **Connectors**). That form asks for the address of a remote MCP server, for example
`https://mcp.example.com/mcp`, and all members of the organization can then use it. Beaver has no
remote server. `beaver mcp` is local and uses standard input and output. A remote connector runs
in the cloud of Claude, so it can not reach a program on your machine. Use the plugin steps above.

**NOTE:** These points are not checked on a real app. The Claude documents do not say if
`beaver` is found in `PATH` for a plugin server, or that the hook runs in the Code tab. Plugins do
not run in WSL sessions of the app. Beaver reads logs only from `.claude/projects` in your home
directory, and only if the Code tab writes them there.

**Cowork and Chat:** the meter does not work. Cowork does not read the `.claude` directory, and
Beaver has no log of these tabs to read.

```mermaid
flowchart LR
    C["Claude Code"] -->|"task and file paths"| M["beaver mcp"]
    F["Project files"] --> M
    M -->|"task, file text, saved key"| P["Provider with delegation on"]
    P -->|"reply (untrusted)"| M --> C
```

| Tool | Meaning |
|---|---|
| `beaver-models` | The models of the providers with delegation on: free mark, price for 1M tokens, age of the list. Options: `provider`, `query`, `free`, `limit` (default 40, maximum 200) |
| `beaver-delegate` | Send `task` to `model`. Options: `provider` (necessary if more than one provider allows delegation), `files`, `max_output_tokens` (default 8000, maximum 32000) |
| `beaver-result` | Record `passed` (true or false) for the `id` of a delegated task |
| `beaver-stats` | Read the numbers of `beaver meter` and the delegation numbers of `beaver report`, as compact JSON. Options: `days` (1 to 90, default 30) and `compare_since` (a date; adds the before and after check). Read only. It needs no provider, and works with delegation off. The output has counts, USD, model names, and tool names. It has no prompt, path, or session id. The delegation numbers cover all time |

These rules apply to `beaver-delegate`:

- Beaver reads your providers again at each call. With delegation off, it sends nothing.
- It uses the first [usable key](#usable-keys). A [Free only](#free-only) key needs a free
  model of a list from the last 24 hours.
- It sends one request to `/v1/chat/completions` of the provider, not through the proxy. The
  request is not streamed. The model gets no tools.
- It waits 10 minutes at the most, and reads 4 MiB of the reply at the most. It does not follow a
  redirect.
- It refuses a provider address on this machine at the proxy port: port 4000, the port of the
  settings, and the port of `BEAVER_PORT`.
- The result shows the tokens, the cost at the price of the model list (else `unknown`), and the
  time. Beaver cuts a reply at 60000 characters.
- An error of the provider shows the status and 300 characters of its message at the most.

### File rules

One bad file refuses the full call. Nothing goes out.

- The project is the directory of `CLAUDE_PROJECT_DIR`, else the current directory of
  `beaver mcp`. It is not a file system root, your home directory, or a parent of it.
- A file is a regular file inside the project. A link that leaves the project is refused.
- A call names 20 files at the most. A file has 200 KiB at the most, all files 600 KiB.
- A file is UTF-8 text with no NUL byte.
- No directory of the real path is `.git`, `.ssh`, `.aws`, `.gnupg`, `.claude`, `.codex`,
  `.docker`, `.kube`, `.azure`, `.config`, `.gcloud`, `.terraform`, `.password-store`,
  `.secrets`, or `secrets`. This also applies to the directories above the project.
- No file name is `.env`, `.env.*`, `*.env`, `.envrc`, `*.pem`, `*.key`, `*.p12`, `*.pfx`,
  `*.jks`, `*.keystore`, `*.kdbx`, `*.ovpn`, `*.asc`, `*.gpg`, `id_rsa*`, `id_ed25519*`,
  `id_ecdsa*`, `.netrc`, `.npmrc`, `.pypirc`, `.git-credentials`, `.htpasswd`, `.pgpass`,
  `.my.cnf`, `.vault-token`, `kubeconfig`, `.bash_history`, `.zsh_history`, `credentials*`,
  `secrets*`, `service-account*`, `service_account*`, `application_default_credentials*`,
  `auth.json`, `providers.json`, `master.key`, `terraform.tfstate*`, or `*.tfvars`. The case of
  a letter does not count.
- The task and each file must have no known secret: a private key block, a saved provider key of
  8 characters or more, an AWS access key id (`AKIA` or `ASIA`), a Beaver key, or a token that
  starts with `sk-`, `sk_live_`, `rk_live_`, `ghp_`, `gho_`, `ghs_`, `ghu_`, `ghr_`,
  `github_pat_`, `glpat-`, `xoxb-`, `xoxp-`, `xai-`, `AIza`, `gsk_`, `hf_`, or `npm_`.

**WARNING:** The check finds only these known forms. It does not find a password, or a key of a
different form.

**WARNING:** Claude Code asks for your permission for each tool call, unless you allow the tool.
Read the file list before you permit a `beaver-delegate` call. If you allow the tool, the files
go out with no question.

### Delegation records

Beaver adds one line for each delegated request to `delegations.jsonl` in the
[data directory](#saved-hours): time, provider, model, file count, byte count, tokens, cost,
duration, and error kind. `beaver-result` adds one line with pass or fail. No line has a task, a
path, or reply text. `beaver report` shows the totals.

## Context notice

The plugin has a hook that runs when you send a prompt in Claude Code. Before a costly turn, it
shows you one short notice. Only you see it. The model does not.

- **Big context:** the chat holds 120 000 tokens or more. Each reply reads all of them again.
  The notice suggests `/clear` for a new topic, or `/compact` for the same topic. It also names
  `/autocompact 200k` and the Claude Code setting `autoCompactWindow`: with a value such as
  `200000`, Claude Code compacts on its own at that size, also on a model with a 1M token
  context. It shows one time for each chat, and again only after a reset.
- **Cold cache:** you paused longer than the cache lives, and the chat holds 100 000 tokens or
  more. The lifetime is 1 hour if the last cache write of the chat was a 1 hour write, else 5
  minutes. The prompt rewrites the cache. The notice gives an estimate of that cost. It shows
  one time for each pause. For a 1 hour cache, it also names the `idleCompaction` setting of
  Claude Code (version 2.1.290 or later). That setting compacts an idle chat of 200 000 tokens
  or more before the cache expires. For a smaller chat, the notice names the variable
  `CLAUDE_CODE_IDLE_COMPACT_MIN_TOKENS` (minimum 100000), which lowers that size.

The hook runs after you send the prompt, so the cold notice cannot stop that cost. It tells you
how to avoid the next one: before a long break, or when a usage limit stops the chat, run
`/compact` while the cache is warm. Then the next prompt rewrites only the summary.

**NOTE:** The hook reads only the token counts of the last lines of your own transcript, on your
machine. It never reads your prompt. It does not change a file, and it never blocks a prompt.
It saves a hash of the session id, token counts, and times in the data directory
(`nudge-state.json` and `nudges.jsonl`). `beaver meter` uses them to show how many notices a
reset followed. That shows a link, not a cause. A `/clear` can start a new session, so the count
can read low.

To turn it off, run `beaver nudge off`, or set `BEAVER_NUDGE=0`. The variable wins over the
setting. `beaver nudge on` turns it on again.

| Variable | Meaning |
| --- | --- |
| `BEAVER_NUDGE` | `0` turns the notice off. `1` turns it on |
| `BEAVER_NUDGE_TOKENS` | The size of a big context, from 20 000 to 900 000 (default 120 000) |

## Effort advice (shadow mode, A/B test, and on)

The same hook can compute an advice to use the next lower reasoning effort (for example, low
instead of medium) when the current level costs much more for the same result. In shadow mode
(the default), Beaver shows no advice. In ab mode, Beaver tests the advice on your normal sessions.
In on mode, every session sees the advice.

The advice needs 5 or more passed tasks at the current level. If the lower level has fewer than
20 passed tasks, the advice is "untested": no numbers show its cost yet, and only a test can.

- `beaver meter --breakdown` saves the numbers of each effort level in the data directory
  (`effort-stats.json`): passed tasks, median cost, and rework share. It keeps a hash of each
  repository root, never the path.
- At each prompt, the hook reads the effort level of the last reply and writes one line to
  `effort-shadow.jsonl`: a hash of the session id, the level, and the advice or the reason for
  none. It never reads your prompt.
- The Breakdown view compares the tasks with the advice and the tasks with no advice.

To stop the records, run `beaver saver effort off`. `beaver saver effort shadow` starts them again.

### A/B test

`beaver saver effort ab` starts a test of the advice. It starts no session and spends no tokens on
its own. You work as before.

- Beaver puts each session in one of two arms. The hash of the session id decides the arm, and the
  arm does not change.
- Show arm: the session sees one line, once, when the rule has an advice. For a tested advice the
  line says: "Beaver: tasks here cost about 2.0x more at high than at medium. Try /effort medium."
  For an untested advice it says: "Beaver: no numbers for medium effort here yet. Try /effort
  medium to measure it."
- Control arm: the session sees no line. The hook keeps the same records.
- If a context notice shows in the same turn, both texts show in one message.
- The Breakdown view and `beaver meter --breakdown` compare the arms: sessions, passed tasks,
  median cost of a passed task, rework share, failure loops, tasks with no commit, and how often
  the advice was followed.
- The result is "running" until each arm has 30 passed tasks, or 14 days have passed since the
  first A/B event. Then it is "cheaper" if the show arm costs at most 85% of the control arm and
  has at most 10 points more rework. Else it is "no_saving".

### On mode

`beaver saver effort on` turns on the advice for every session. Each session sees one advice line,
once, when the rule has an advice. Use it after shadow or A/B data shows the advice is correct.

## Subagent route

The plugin hook `subagent-route` runs before each `Agent` tool call. In shadow mode (the default),
Beaver records which model it would pick for the subagent but changes nothing. In on mode, Beaver
overrides the model of the subagent:

| Task kind | Model |
|---|---|
| Search, summary, rename, docs | haiku |
| Test | sonnet |
| Review, design, other | keep the main model |

A call that sets an explicit model keeps it. Beaver decides the kind from the description and the
agent type of the call.

`beaver saver route on` turns on the route. `beaver saver route off` stops the records and the
routing.

## OpenCode with a saved provider

OpenCode can use a saved provider through the proxy. One command adds it to the OpenCode config:

```bash
beaver setup opencode --provider <saved provider id>
beaver setup opencode --provider <saved provider id> --remove
```

1. The Providers page shows the id of each saved provider. Update its model list there first.
2. The command writes the block `providers.beaver` with the proxy address and the model list of
   that provider. The block has no API key.
3. Set the variable `BEAVER_API_KEY` to the [Beaver key](#saved-keys).
4. Start `beaver`, then run `opencode run --model "beaver/<model id>" "your task"`.

- The proxy sends the request to the provider that you selected for chat completions. The
  command prints a note if that is a different provider.
- The command keeps the other keys of the config file, and saves a backup one time. It stops
  and writes nothing if the file is not valid JSON, or if `providers.beaver` is not from Beaver.
- `--remove` removes only the block that Beaver added. It works also if the provider is gone.
- The file is `opencode.json` in the OpenCode config directory (see
  [Docker](#docker) for `BEAVER_OPENCODE_DIR`). Without `--provider`, the command sets only the
  address of the proxy, as before.

You can also edit the config by hand. Put this block in `~/.config/opencode/opencode.json`, and
replace `<model id>` with a model of the provider:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "providers": {
    "beaver": {
      "name": "Beaver",
      "env": ["BEAVER_API_KEY"],
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": {"baseURL": "http://127.0.0.1:4000/v1"},
      "models": {"<model id>": {"name": "<model id>"}}
    }
  }
}
```

This config is checked with OpenCode 2.2.6.

## Token meter

`beaver meter` reads the session logs of a coding agent on your machine. It shows where the tokens
and the money go. It does not use the network.

```bash
beaver meter --days 7
beaver meter --agent opencode --days 7
```

| Agent | `--agent` | Log location without `--dir` | `--dir PATH` |
|---|---|---|---|
| Claude Code | `claude-code` (default) | See [Claude Code logs](#claude-code-logs) | A `projects` directory |
| Codex | `codex` | `sessions` and `archived_sessions` in `~/.codex` | One log directory |
| OpenCode | `opencode` | `~/.local/share/opencode/opencode.db` | The directory with `opencode.db` |
| DeepSeek Harness | `deepseek-harness` or `dsh` | `~/.dsh/sessions` | A `sessions` directory |
| Command Code | `command-code` | `~/.commandcode/projects` | A `projects` directory |
| GitHub Copilot CLI | `copilot-cli` | `~/.copilot/session-state` | A `session-state` directory |

On Windows, `~` is the directory of `USERPROFILE`.

### Cache cost and a before and after check

The report of `beaver meter` shows two estimates in USD for Claude Code. **Carry cost** is what the
result of each tool costs while it stays in the context. **Cold restarts** are the pauses of more
than 5 minutes after which the cache is rewritten. Both are upper bounds from your own logs.

`beaver meter compare --since YYYY-MM-DD` tells you if a change lowered your cost. It compares
the sessions before and after that date, on one model, in USD for each prompt. It shows the change
of tokens next to the change of USD, because fewer tokens do not always mean less money.

```bash
beaver meter compare --since 2026-12-01
beaver meter --agent claude-code compare --since 2026-12-01 --json
```

- The answer is `lower`, `higher`, `no clear change`, or `not enough data` (fewer than 15 sessions
  on a side).
- The output has the confounders: the model mix, the session length, and the startup size.
- Beaver shows a difference, not a cause. It reads local logs only.

| Option | Meaning |
|---|---|
| `--agent NAME` | The agent whose logs Beaver reads |
| `--days N` | Count the last N days (default 30) |
| `--project TEXT` | Count the lines whose working directory contains TEXT |
| `--dir PATH` | Read this log location (can be given more than once for multiple machines) |
| `--breakdown` | Print the [cost breakdown](#cost-breakdown) instead of the report |
| `--json` | Print JSON |

These rules apply to all agents:

- It reads each log file one time. It does not follow symbolic links below a log directory.
- The output has no prompt text, tool text, file path, or working directory.
- The output has model names, tool names, and 8 characters of each session id: the first 8 for
  Claude Code, the last 8 for the other agents.
- Costs are list price estimates. `prices.json` in the Beaver data directory changes the prices.
- OpenCode and Command Code can record a cost. Beaver uses it only for a request that has no
  Beaver price. This cost has no split by token type.
- Token counts of tool results are estimates.
- The OpenCode reader is checked on real logs of version 2.2.6.
- The DeepSeek Harness reader is checked on test data, and on real logs that have no model reply.
- The Command Code reader is checked on test data only.
- **NOTE:** The GitHub Copilot CLI reader comes from public descriptions of the log format. It is
  checked on test data only, not on real Copilot logs.

### Activity by weekday and hour

The report shows one row for each weekday (Monday first) and one column for each hour. It also
shows the 5 hours with the most requests.

- The text report uses the local time zone of your machine. The web page uses the time zone of
  the browser.
- Beaver counts requests for each UTC hour. The local time of the start of that hour selects the
  weekday and the hour.
- One character shows each hour of the week. The scale `" .:-=+*#%@"` goes from no activity to
  the largest value.
- The value is the cost. If no request has a cost, the value is the number of requests.
- In JSON, `hours` has `start` (Unix seconds), `requests`, `tokens`, and `cost_usd` of each UTC
  hour.

### Cost breakdown

`beaver meter --breakdown` shows parts of the cost. The Breakdown view of the web page shows the
same parts for a period in days. Only the Claude Code logs give all parts. For another agent,
Beaver shows the failure loops and the user prompts, and "not available" for the other parts.

| Part | Meaning |
|---|---|
| Large reads | Read results of 5,000 estimated tokens or more |
| Repeated reads | A read of the same file and range in one transcript, with no edit of the file and no compaction between |
| Images and documents | Image and document blocks in results and prompts |
| Failure loop | Requests after the third failed tool result in a row, or a later one |
| Turns | Requests between two user prompts, by turn length |
| Compaction | Count of compactions, with the tokens before and after |

- The parts overlap. Do not add them. Beaver shows no total.
- The cost of a part is an estimate: its tokens at the cache write price one time, and at the
  cache read price for each later request before the next compaction.
- Beaver compares the token estimate of the results with the growth of the prompt between two
  requests. It shows the ratio as "checked". If no pair gives a measured growth, it shows "not
  checked".
- The output has counts, tokens, and costs only. Beaver hashes each file path with a random salt
  for each run. It does not print or save the hash.

### Saved hours

An agent can delete its old logs. Beaver saves the numbers of each hour in `hours.json`, so that
the weekday and hour numbers stay.

| System | Location of `hours.json` (the Beaver data directory) |
|---|---|
| Windows | `%LOCALAPPDATA%\beaver` |
| Linux | `$XDG_DATA_HOME/beaver`, else `~/.local/share/beaver` |

- The file holds, for each agent and UTC hour: model names, seller ids, request counts, token
  counts, and costs.
- It holds no session id, file path, working directory, prompt, or reply. On Linux, only you can
  read it.
- `beaver meter` and the web page save the hours that they read.
- A running `beaver` or `beaver serve` saves them soon after the start, then each hour. It reads
  the last 3650 days of each agent that has a default log location. This includes the OpenCode
  database.
- If a second `beaver` finds a running proxy, it does not do this hourly save.
- With `--dir` or `--project`, Beaver does not write the file. With these options, the report has
  no saved hours.
- A saved hour stays if the logs now have fewer requests or fewer tokens for it. Else the new
  numbers replace it, also after a price change.
- `saved_only_requests` in JSON, and a note in the report, show the requests of the saved hours
  that stay.
- Only the weekday and hour numbers use the saved hours. The other numbers come from the logs.
- If Beaver cannot read the file, or does not know its form, it does not change it. The report
  shows a note.
- To clear the history, delete `hours.json`. If you uninstall Beaver and remove its data
  directory, the history goes away too.

### DeepSeek prices

A price and its peak hours belong to the seller of a model. Other sellers can sell the same model
names at other prices.

- The table has the off-peak list prices of the DeepSeek API for `deepseek-flash`,
  `deepseek-v4-flash`, `deepseek-v4-flash-vision-exp`, and `deepseek-v4-pro`. The model name must
  be equal to one of these names.
- Beaver uses these prices only if it knows that the DeepSeek API is the seller:

| Source | Beaver knows the seller if |
|---|---|
| OpenCode | The provider id of the model is `deepseek` or `deepseek-official` |
| DeepSeek Harness | The provider is `deepseek` or `deepseek-official` |
| Proxy report | The upstream address of the request has the host `api.deepseek.com` |
| Claude Code, Codex, Command Code, GitHub Copilot CLI | Never: Beaver reads no seller from these logs |

- For each other request, Beaver does not use these prices. The meter then uses the cost in the
  log, if one exists. Else the model has no price.
- Each price is 2 times higher from 01:00 to 04:00 and from 06:00 to 10:00 UTC, Monday to Friday.
- Chinese public holidays are off-peak. Weekends are off-peak, also the weekends that are working
  days in China.
- **NOTE:** Beaver has the holidays of 2026 and 2027. In a different year, it knows no holiday, so
  it can show a cost that is too high.
- The proxy report uses the time of each request. `BEAVER_ANTHROPIC_BASE` and
  `BEAVER_OPENAI_BASE` set the upstream addresses.
- A `prices.json` entry with one of these names replaces the price at each seller, also at the
  DeepSeek API. It has no peak price. Use the prices of your seller. For example, with invented
  prices:

```json
{"deepseek-v4-pro": {"input": 1.0, "cache_read": 0.1, "cache_write": 1.0, "output": 2.0}}
```

### Claude Code logs

- It reads only `.jsonl` files.
- Without `--dir`, it reads `projects` in each directory of `$CLAUDE_CONFIG_DIR` (a comma list).
- Without that variable, it reads `~/.config/claude/projects` and `~/.claude/projects`, if they
  exist. `$XDG_CONFIG_HOME` replaces `~/.config`.
- It uses the list price for a request with a non-standard speed. The real price can be higher.
- For a request with more than 1 iteration, it uses the top level counters.
- The output shows the number of requests of these two types.

### Codex logs

- It reads only `.jsonl` files. `$CODEX_HOME` replaces `~/.codex`. It does not need `auth.json`.
- It shows requests, tokens, cost, models, sessions, subagents, user prompts, and tool calls.
- If the logs record the account limits, it shows the newest value of each limit: the used share,
  the window length, and the reset time (UTC). `--days` and `--project` do not remove these values.
- Costs are API list price estimates, also if you use a ChatGPT plan. Cache writes use the
  30 minute price.

Limits of the Codex meter:

- The logs do not record a failed tool call. Tool errors and failure loops show as `-` (`null` in
  JSON).
- It does not read compressed logs (`.jsonl.zst`). It shows their number. Then the numbers can be
  too low.
- A forked session can count the copied user prompts again.
- It is not yet checked on real logs.

### OpenCode database

- `$OPENCODE_DB` replaces the database file. A relative path starts in the data directory. The
  data directory is `opencode` in `$XDG_DATA_HOME`, else `~/.local/share/opencode`.
- **WARNING:** The same database holds your sign-in tokens. Beaver opens it read-only. It reads
  only the tables `session_v2`, `session_message`, and `session_part`, and denies all other access.
- SQLite can make the `-shm` and `-wal` files next to the database.
- A forked session does not count the messages that it copied.
- The report does not have title requests or removed (reverted) messages.

### DeepSeek Harness logs

- `$DSH_HOME` replaces `~/.dsh`.
- It reads `session.jsonl` and `session.vN.jsonl` files, also compressed (`.zstd`). In each
  directory, it reads only the highest version.
- If a compressed file is damaged or not complete, Beaver counts the lines before the damage. It
  shows the file as unreadable.

### Command Code logs

- It reads `.jsonl` files, but not `*.checkpoints.jsonl` and `*.prompts.jsonl` files.
- The logs do not mark a subagent. All requests show as `main`.
- The logs do not record a failed tool call. Tool errors and failure loops show as `-`.
- A request with no reply in the log can be missing, for example a title or compaction request.

### GitHub Copilot CLI logs

**NOTE:** Beaver made this reader from public descriptions of the log format. It is not checked on
real Copilot logs.

- `$COPILOT_HOME` replaces `~/.copilot`.
- It reads only `session-state/<session>/events.jsonl`. It does not read other files of a session.
- Each usage record is one request. If a session has no usage record, Beaver uses the totals of
  its shutdown events: one request for each model and shutdown.
- A session with no usage record and no shutdown event shows its user prompts only.
- Costs are API list price estimates, also if you use a Copilot plan.
- A request of a sub-agent counts as a subagent request. A message to a sub-agent is no user
  prompt.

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

**NOTE:** The Overview has an Agent list: Claude Code, Codex, OpenCode, DeepSeek Harness,
Command Code, and GitHub Copilot CLI. The Breakdown view and some Overview parts (startup, carry
cost, unused skills) are for Claude Code only.

| View | Contents |
|---|---|
| Overview | Cost by token type, models, sessions, tools with errors, and activity by weekday and hour, from the logs of the agent that you select and the saved hours |
| Breakdown | The [cost breakdown](#cost-breakdown) of the Claude Code logs for a period in days |
| Agents | The state of each agent, with Connect and Remove buttons |
| Providers | Your providers and [saved keys](#saved-keys), the selected providers, the Beaver key, and [suggested free providers](#suggested-free-providers) |
| Settings | Both ports, local model, start at login, and the state of the proxy |

- Connect and Remove first show the file, the key, the old value, the new value, and the backup.
  Beaver writes only after you select Confirm.
- If the old value or the new value changes after the preview, Beaver writes nothing. For
  example, the proxy port changed. Look at the change again.
- The program prints the address of the page. The address ends with a token that is new for each
  run. The Breakdown, Agents, Providers, and Settings views need that address.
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
  the token, that user can change your Beaver settings, agent connections, and providers. That
  user can make a new Beaver key, and then use your saved keys through the proxy. Do not run the
  page on a machine that you share with persons you do not trust.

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
| `telemetry` | `answer` (`unset` by default, `yes`, or `no`) and `question_version`: the [usage report](#usage-report) |

- Beaver does not accept a file with an unknown key or a wrong value. The page can replace it.
- A change of `local` applies to a running proxy in some seconds. If the file goes away or is not
  valid, the proxy keeps the last good value.
- A change of a port needs a restart of Beaver.
- After a change of `port`, connect each agent again.

## Usage report

Beaver can prepare an anonymous usage report. **Beaver sends nothing unless you answer yes.** After a yes,
the report goes to `https://beaver-report.tessovix.com/v1/report`. This is a Worker of Tessovix
with a database in the EU.

- Beaver asks you at three places. The installer asks after the install. Beaver asks at the first
  start of `beaver`, `beaver serve`, or `beaver ui` in a terminal. The Home page shows a card
  with Yes and No. With no terminal and no page open, Beaver does not ask and sends nothing.
- Enter at a question means no. If the data in the report changes, Beaver asks again.
- The report has one block for each week. It holds the version, the system, counts, and ranges
  of requests and tokens (for example `1M-2M`), and the numbers of calls and failures of the
  built-in tools of Claude Code. It also holds the number of MCP servers and plugins.
- It also holds counts of the savers for the week: context notices shown, and effort advice by
  outcome. In the A/B test it holds the sessions, passed tasks, and followed advice of each arm,
  the cost change and the rework change as steps (for example `-30% to -15%`), and the result.
  It holds no cost.
- The report has no cost, no prompt, no reply, no path, no project, no id, and no name that you
  chose. A model that is not in the price table, and a tool that is not built in, show as `other`.
- `beaver telemetry show` prints the next report in full. The Settings page shows it too.
- `beaver telemetry on` saves yes. `beaver telemetry off` saves no.
- Beaver sends one report for each week at most. It sends it in the background after the start,
  and only after a yes.
- The server stores the fields that `beaver telemetry show` prints. It stores no IP address. It
  deletes each report after 13 months.
- Tessovix uses the data only to improve Beaver and to fix faults. It never sells the data. It
  never reads prompt content, because the report holds none.
- `BEAVER_TELEMETRY=0`, `DO_NOT_TRACK=1`, and `CI` (any value) keep it off, also after yes.
  `beaver telemetry status` says on, off, or not asked yet, and which reason applies.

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

## Docker

The container runs the proxy and the web page. Your machine reaches them on `127.0.0.1` only.

```bash
docker compose up -d
docker compose logs beaver
```

The second command shows the address of the page, with the token of this run. Open that address in
your browser. Each new start of the container makes a new token.

**WARNING:** With `docker run -p`, always write `127.0.0.1:` before the port, as in
`-p 127.0.0.1:4000:4000`. Without it, the network can reach the proxy and the report.

**WARNING:** Use Docker Engine 28 or later on Linux. With an older release, hosts on the same
local network can reach a port that is published on `127.0.0.1`.

**WARNING:** Do not connect other containers to the network of Beaver. Such a container can use
the proxy and read the report.

| Variable | Meaning |
|---|---|
| `BEAVER_UID`, `BEAVER_GID` | User and group of the container (default 1000) |
| `BEAVER_PORT` | Proxy port, the same inside and outside (default 4000) |
| `BEAVER_UI_PORT` | Web page port, the same inside and outside (default 4001) |
| `BEAVER_CLAUDE_DIR` | Claude Code directory on your machine (default `~/.claude`) |
| `BEAVER_CODEX_DIR` | Codex directory (default `~/.codex`), only with `compose.agents.yaml` |
| `BEAVER_OPENCODE_DIR` | opencode directory (default `~/.config/opencode`), same condition |

- On Linux, set your user before you start, so that you own the files:
  `export BEAVER_UID=$(id -u) BEAVER_GID=$(id -g)`. If you change the user later, remove the
  volumes with `docker compose down -v`. This deletes the Beaver settings, request rows, and
  saved hours.
- `compose.yaml` passes `BEAVER_UID` and `BEAVER_GID` as build arguments. The image then gives the
  config directories to that user, with mode `0700`.
- The report reads the `projects` directory in the Claude Code directory, read-only. If you do
  not use Claude Code, set `BEAVER_CLAUDE_DIR` to a directory that has an empty `projects`
  directory.
- **CAUTION:** Make sure that each mounted directory exists before you start. Docker Engine does
  not start with a missing directory. Docker Desktop makes the directory, and root can be its
  owner.
- On Windows, Compose uses `USERPROFILE` when `HOME` is not set.
- The ports come from the two variables. A saved port in the Settings view has no effect.
- The restart policy of the container starts Beaver again. `beaver autostart` is not available.

**Agents.** By default, the container cannot change the files of your agents. The Agents view
shows the file, the key, and the value to set on your machine. To use the Connect and Remove
buttons, start with the second file:

```bash
docker compose -f compose.yaml -f compose.agents.yaml up -d
```

- **WARNING:** The container can then read and change the directories of your agents. They hold
  the sign-in files of the agents.
- **CAUTION:** Before the first start, delete the entry in `compose.agents.yaml` of each agent
  that is not installed. See the caution about directories above.
- To connect Claude Code, set `apiKeyHelper`, or `ANTHROPIC_API_KEY` in `env`, in its
  `settings.json`. The container does not see the environment variables of your machine.

**Saved keys.** The two volumes keep `providers.json` and `master.key` after a restart. The
command `docker compose down -v` deletes them.

- `compose.yaml` passes `BEAVER_MASTER_KEY` if you set it. If you do not set it, the master key is
  the file `master.key` in the data volume.
- A provider address with `localhost` or `127.0.0.1` means the container, not your machine.

**Local engine.** Your machine has the name `host.docker.internal` in the container. For example,
set the engine address `http://host.docker.internal:8081` on the Settings view. On Linux, the
engine must listen on an address that the container reaches, not only on `127.0.0.1`. Do not open
the engine to your network.

Container mode uses `BEAVER_CONTAINER=1`, which the image sets. Beaver then listens on all
addresses of the container. The variable fails the start on a machine that is not a container.

## Development

```bash
scripts/check.sh
```

See `CONTRIBUTING.md` for changes and `SECURITY.md` for security reports.

## License and terms

Apache-2.0. See `LICENSE` and `NOTICE`.

Read the [terms of use](TERMS.md) before you use Beaver. They tell you your responsibilities for
accounts, keys, data, and the law.
