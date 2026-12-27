# Contributing

Thanks for your interest in confey.

## Guidelines

- Write code, comments, commit messages, and documentation in English.
- Keep changes small and focused: one logical change per commit.
- Before committing, run:

  ```sh
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo deny check
  ```

- New source files start with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- By contributing, you agree that your work is licensed under GPL-3.0-or-later.
