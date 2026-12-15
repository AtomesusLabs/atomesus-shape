# Working on this repository

Guidance for anyone, person or agent, changing the Atomesus Shape code. To *use* Shape from an agent, see [docs/agents.md](docs/agents.md) and [SKILL.md](SKILL.md).

## Layout

- `crates/shape-core` - mesh types, primitives, transforms, booleans, cleanup, analysis, file formats
- `crates/shape-lang` - lexer, parser, evaluator and the `REFERENCE` text
- `crates/shape-render` - CPU preview renderer
- `crates/shape-cli` - the `shape` binary and MCP server
- `examples/` - scripts that CI builds and checks
- `docs/` - language reference, agent guide, architecture

## Commands

```bash
cargo build --release                               # binary at target/release/shape
cargo test --workspace --release                    # all tests
cargo fmt --all                                     # format (max width 120, see rustfmt.toml)
cargo clippy --workspace --all-targets -- -D warnings
for f in examples/*.shape; do ./target/release/shape check "$f"; done
```

## Rules

- Keep dependencies to `serde_json` and `png` unless there is a strong reason; binary size matters.
- Every primitive and boolean result must stay watertight for the cases covered by tests. Add a test for any new shape or operation.
- Language changes need three updates together: the evaluator, `docs/language.md` and `REFERENCE` in `crates/shape-lang/src/lib.rs`.
- Error messages name the line, column and the problem in plain words, with a hint when one helps.
- Do not change MCP tool names or argument names without a version bump and a changelog entry.
- Performance numbers in the README must come from real measurements; update them with the machine details when they change.
