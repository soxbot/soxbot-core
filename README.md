# soxbot

A terminal-first AI coding agent. soxbot runs in your terminal (TUI), executes real
tasks against your codebase — reading and editing files, running commands, searching
code — with an explicit approval boundary, session persistence, and a provider-agnostic
model layer.

> **Status**: the terminal CLI/TUI is the shipped surface. GUI apps are on the roadmap
> (see [docs/design/product/roadmap.md](docs/design/product/roadmap.md)).

- Website & docs: https://www.sox.bot
- Quickstart: https://www.sox.bot/docs/quickstart
- License: [MIT](LICENSE)

## Features

- **Terminal-first**: a full-screen TUI plus a non-interactive `-p` mode for scripting.
- **Real tools, bounded**: file read/edit, search, git, bash, net — each behind an
  approval policy (`ask` / `auto` / `deny`), with a workspace path sandbox.
- **Bring your own model**: any OpenAI-compatible or Anthropic-compatible endpoint via
  `~/.soxbot/models.json`; switch models per run with `--model`.
- **Sessions that persist**: conversations are journaled to `~/.soxbot/sessions`;
  resume with `-c` / `-r`, fork with `--fork`.
- **Scriptable**: `soxbot -p "goal"` runs once, prints the result, exits — suitable for
  pipes and cron.
- **Skills & roles**: extend with skills (`--skill <path>`) and role sidecars
  (`~/.soxbot/roles/`).

## Install

### One-line installer (prebuilt binary)

```bash
curl -fsSL https://sox.bot/install.sh | sh
soxbot --version
```

Supported platforms: **Linux** (x86_64, aarch64; glibc >= 2.17) and **macOS**
(arm64, x86_64). The installer downloads the latest GitHub release binary,
verifies its SHA-256 against `SHA256SUMS.txt`, and installs it into your PATH.

**Windows is not supported yet** — the runtime uses Unix domain sockets and a
POSIX shell (`sh -c`) for tool execution. Use WSL and run the Linux installer
inside your distribution.

### From source

Requires Rust 1.96+ (pinned by `rust-toolchain.toml`).

```bash
# From a checkout of this repository:
bash scripts/install.sh        # cargo install --path crates/cli + smoke check (idempotent)
soxbot --version               # verify
```

Or directly:

```bash
cargo install --path crates/cli   # installs to ~/.cargo/bin/soxbot
```

## Quickstart

```bash
export OPENAI_API_KEY=<your key>   # or your provider's env var
cd <your project>                  # the workspace is the process cwd (sandbox boundary)

soxbot onboard                     # first run: pick a provider, paste a key, pick a model
soxbot                             # start the TUI
soxbot -p "count TODOs under src/ and write docs/todos.md"   # one-shot, non-interactive
```

`soxbot onboard` is a three-step guide (pick a provider → sign in or paste the API key →
pick the default model) that writes `~/.soxbot/models.json` and `config.json`, and turns
on `useKeychain` so the credential is actually read back. Providers that support OAuth
sign you in from the browser instead of asking for a key: **OpenRouter** and
**Gemini Code Assist** via PKCE loopback, **Qwen Coder** and **ChatGPT (subscription)**
via a device code. For Gemini Code Assist you supply the Google OAuth client yourself
by exporting `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` and `SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET`
(the repository never embeds client credentials); without both, the guide says which
two variables are missing and stops. Claude, xAI Grok, Ollama Cloud and the other
API-key providers ask for a key. For API-key providers the key itself never lands in
`models.json` (which only stores the `$ENV` reference): on macOS it goes into the system
keychain, elsewhere into `~/.soxbot/auth.json` with mode `0600`. OAuth tokens are stored
the same way, referenced from `models.json` by `"auth": {"kind":"oauth","account":"…"}`.

On the first interactive run, if `~/.soxbot/config.json` or `models.json` is missing,
soxbot **runs the same guide automatically** and drops you straight into the TUI when it
finishes — you don't have to run `soxbot onboard` first. It does the same when both files
exist but the default provider/model can't resolve a credential (for example the `$ENV`
behind `apiKey` isn't exported on this machine), and asks before re-running setup:
`[Y/n]`, default yes. Non-interactive runs stay fail-loud, so scripts should call
`soxbot --init` (same files, idempotent) or install through the one-line installer, which
does it for you.

Edit `~/.soxbot/models.json` to point at your own gateway or local model server; the
default template targets the OpenAI-compatible API and is a placeholder, not a
requirement.

## Configuration

All state lives under `~/.soxbot/` (override with `SOXBOT_HOME`):

| File | Purpose |
| ---- | ------- |
| `config.json` | default provider/model, approval mode, concurrency, logging |
| `models.json` | providers, endpoints, model catalog (`apiKey` must be a `$ENV_VAR` reference) |
| `sessions/` | journaled conversations |
| `roles/` | role sidecars (`<name>.md` + optional `<name>.toml`) |
| `logs/` | runtime logs (secrets redacted) |

Run `soxbot doctor` for an environment self-check, and `soxbot --help` for the full
flag surface.

## Development

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace -- -D warnings
./scripts/gate.sh all        # local gate suite (unit / coverage / conformance / ...)
```

There is intentionally **no hosted CI** (see the project red lines). All gates run
locally via `scripts/gate.sh`.

## Repository layout

```text
crates/
  host/        # leaf: host capabilities
  protocol/    # wire protocol (leaf)
  core/        # session, prompt, provider, tools, agent
  runtime/     # config, lifecycle, execution loop
  shell-tui/   # TUI rendering backend
  cli/         # the `soxbot` executable
proto/         # protobuf schemas (source of truth for protocol messages)
scripts/       # local gate suite and checks
docs/          # design docs, ADRs, product contracts, schema references
```

## Contributing

Issues and pull requests are welcome. Please read the design docs under
[docs/design/](docs/design/README.md) before large changes; architecture decisions are
recorded as ADRs under [docs/design/decisions/](docs/design/decisions/README.md).

## License

[MIT](LICENSE)
