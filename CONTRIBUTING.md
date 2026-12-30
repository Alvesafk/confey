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

- `confey-host-gui` is not a default workspace member, because Slint needs system libraries that Linux dev boxes often lack. Without `--workspace` the commands above skip it, and CI covers it on Windows. To check it from WSL, run `cargo clippy -p confey-host-gui --target x86_64-pc-windows-gnu --all-targets -- -D warnings`.
- New source files start with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- By contributing, you agree that your work is licensed under GPL-3.0-or-later.
