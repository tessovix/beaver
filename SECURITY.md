# Security policy

**CAUTION:** Do not report a security problem in a public issue or pull request.

Report it through private vulnerability reporting: open the **Security** tab of this repository
and select **Report a vulnerability**.

Give the version, the operating system, the steps, and the effect. Do not include real API keys or
private data.

No release exists yet. Fixes go to the `main` branch.

## Saved provider keys

The [README](README.md#saved-keys) gives the full rules.

| Beaver protects against | How |
|---|---|
| A copy of the provider file, or a backup of one directory | AES-256-GCM. The master key is in a different directory |
| A change of a base address in the file | The saved key opens only with its own provider, key id, and address |
| A request that has no Beaver key | It never gets a saved key |
| A web page of another site | Local `Host` check, `Origin` check, and a token for each run |
| A redirect of a provider | The proxy and the model list request do not follow it |
| A paid model on a **Free only** key | The proxy refuses each request that it cannot show to be free |
| A large or false model list | Limits on size, count, and time. An unreadable price is not free |

Beaver does **not** protect against these:

- A program that runs as your user. It can read the master key and the provider file.
- Another user of the same machine who sees the page token. That user can change your providers,
  make a new Beaver key, and use your saved keys.
- A person who has your Beaver key and can reach the proxy.
- A provider that you select. It gets your key and your requests. Its model list says which
  models are free, and it decides what it charges. A `GET` request always goes to it, except the
  model list route.
- A network between a client and a proxy that listens on a network address. The proxy has no TLS.

## Delegation

`beaver mcp` lets a coding agent send a task and project files to a saved provider. The
[README](README.md#plugin-for-claude-code) gives the full rules.

The main model of the agent chooses the task and the files. A hostile text can make it choose
badly. Two things in Beaver limit this: the consent switch of each provider, and the file rules.

Claude Code asks for permission for each tool call, unless the user allows the tool. The user
must read the file list before the permission. If the user allows the tool, no question comes.

| Beaver protects against | How |
|---|---|
| A task to a provider that you did not permit | **Allow delegation** is off for each provider. A new base address turns it off |
| A file outside the project | The real path must be inside the project |
| A usual key or credential file | A list of refused names and directories |
| A known secret form in a file or in the task | A search for private key blocks, known token starts, and saved keys |
| A key in an error or a reply | Beaver does not show an error message with a part of a key. It removes the key from a reply |

Beaver does **not** protect against these:

- A secret of an unknown form, such as a password in a normal file. The search finds known
  forms only. Each file inside the project that passes the rules can go to the provider.
- Private data and source code. The provider can keep them or train a model on them.
- A secret that the main model changes or splits, and then puts in the task.
- A hard link in the project to a file outside it, with a permitted name.
- A reply with a hostile instruction. Treat each reply as untrusted input.
- A program that runs as your user. It can turn the switch on, or change a file during a call.
