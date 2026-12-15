# Contributing

Thanks for helping improve Atomesus Shape.

## Reporting a problem

Open an issue with:

- The script (as small as you can make it) and the command you ran
- What you expected and what happened, including the full report or error
- Your operating system and `shape --version`

For a wrong shape, a preview PNG (`-r preview.png`) helps a lot.

## Making a change

1. Fork the repository and create a branch from `main`.
2. Make your change and add tests for it.
3. Run the checks before you push:
   ```bash
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace --release
   ```
4. If you changed the language, update `docs/language.md` and the `REFERENCE` text too.
5. Open a pull request that explains what changed and how you tested it.

See [AGENTS.md](AGENTS.md) for the repository layout and rules.

By contributing, you agree that your contributions are licensed under the [Apache-2.0 License](LICENSE).
