#!/usr/bin/env bash
# Fails unless the tag matches the version in Cargo.toml and in the Android app.
set -euo pipefail

tag="${1:?usage: check-release-version.sh vX.Y.Z}"
expected="${tag#v}"

cargo_version=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' Cargo.toml)
android_version=$(sed -n 's/.*versionName = "\(.*\)".*/\1/p' android/app/build.gradle.kts)

status=0
for pair in "Cargo.toml:$cargo_version" "android versionName:$android_version"; do
  where="${pair%%:*}"
  found="${pair#*:}"
  if [ "$found" != "$expected" ]; then
    echo "error: tag $tag expects version $expected but $where says '$found'" >&2
    status=1
  fi
done
[ "$status" -eq 0 ] && echo "tag $tag matches Cargo.toml and the Android app"
exit "$status"
