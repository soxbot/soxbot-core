# Documentation index (docs/)

All project documentation lives under `docs/`. This file is the entry index; details live
in the sub-directories below.

## Directory layout

| Directory | Purpose |
| --------- | ------- |
| [design/](design/) | architecture, module and interface design; [decisions/](design/decisions/README.md) holds the architecture decision records (ADRs) |
| [design/product/](design/product/README.md) | **product design**: glossary, CLI/TUI external contracts, main flows, personas, role matrix, roadmap |
| [principles/](principles/) | design principles, red lines (prohibited practices), threat matrix |
| [schema/](schema/) | data model, database / message / config schema and migration notes |
| [user/](user/README.md) | **end-user configuration handbook** (local docs, written to `~/.soxbot/docs/` on first run / update) |
| [deploy/](deploy/) | deployment architecture, environment notes, operations and rollback (includes [platform-matrix.md](design/deploy/platform-matrix.md)) |
| [research/](research/README.md) | **competitor research**: deep dives into external products with adoption recommendations |

Repository-level templates (**not** GitHub Actions): `../.github/ISSUE_TEMPLATE/` and
`../.github/pull_request_template.md`.

## Project working spec

The project working spec (workflow, red lines, version numbers, git conventions) is **not
tracked** in this repository. A generic, sanitized template is provided at
[`../AGENTS.example.md`](../AGENTS.example.md): copy it to `AGENTS.md` in your working
tree to activate project-level agent rules. `AGENTS.md` is git-ignored by design, so
local specs never enter the repository. soxbot discovers and reads such context files at
runtime (see `crates/core/src/prompt/discovery.rs`).

## Writing conventions

1. Each directory must have a `README.md` as its index; register new documents there.
2. File names use lower-case kebab-case.
3. Prefer Mermaid diagrams (rendered natively by GitHub); complex diagrams may be
   self-contained HTML.
4. Any "temporary decision" must be written down, not left only in conversation context.
