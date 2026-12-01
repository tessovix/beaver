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
| A redirect of a provider | The proxy does not follow it |

Beaver does **not** protect against these:

- A program that runs as your user. It can read the master key and the provider file.
- Another user of the same machine who sees the page token. That user can change your providers,
  make a new Beaver key, and use your saved keys.
- A person who has your Beaver key and can reach the proxy.
- A provider that you select. It gets your key and your requests.
- A network between a client and a proxy that listens on a network address. The proxy has no TLS.
