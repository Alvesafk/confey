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

## Releasing

A release is a tag. To cut `vX.Y.Z`:

1. Set the same version in the workspace `Cargo.toml` and in `versionName` in `android/app/build.gradle.kts`, and raise `versionCode` by one. Merge that to `main`.
2. Tag the merge commit and push the tag: `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. The `Release` workflow checks that the tag matches both versions, builds `confey-host.exe` and `confey-host-gui.exe` on Windows and a signed APK, writes `SHA256SUMS.txt`, and attaches everything to a **draft** release with generated notes. Edit the notes and publish it.

The APK is signed with the key stored in the `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` repository secrets (a PKCS12 keystore with the alias `confey`). Keep a backup of that keystore: phones refuse to update an app that was signed with a different key. Builds without the secrets, such as local ones, produce an unsigned APK.

`scripts/check-release-version.sh vX.Y.Z` runs the version check locally.
