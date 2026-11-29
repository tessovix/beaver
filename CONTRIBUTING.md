# Contributing

## Report a problem or ask for a feature

Open an issue. Give the version, the operating system, and the steps.

**CAUTION:** Do not paste prompts, source code, API keys, or session logs into an issue.

To ask for support of a new coding agent, give its name, its version, and the location of its
logs. Remove all content from a log sample.

## Change the code

1. Open an issue before a large change.
2. Write a test for each new feature and a regression test for each bug fix.
3. Run the full check. It must pass.
   ```bash
   scripts/check.sh
   ```
4. Open a pull request. Tell the problem and the solution.

## Rules

- Rust stable, edition 2024. No `unsafe`.
- Use Conventional Commits, for example `fix(meter): ...`.
- Pin exact dependency versions. Do not add GPL, AGPL, or BSL code or dependencies.
- Do not log or store prompt content, completion content, or keys.
- By default, the proxy sends request content byte for byte. A change of content needs the consent
  of the user.
- Write in short, clear English.

You license your contribution under Apache-2.0.
