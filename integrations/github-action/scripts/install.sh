#!/usr/bin/env bash
# Installs a Crumb release for this runner and verifies it before use: the
# archive must match its published SHA-256 and, unless turned off, carry a
# GitHub build-provenance attestation from elixpo/crumb.elixpo.
#
# Environment: CRUMB_VERSION (a tag such as v1.9.0, or latest),
# VERIFY_ATTESTATION (true/false), GH_TOKEN (for `gh attestation verify`).
set -euo pipefail

repository=elixpo/crumb.elixpo
version=${CRUMB_VERSION:-latest}

case "$version" in
  latest | v[0-9]*.[0-9]*.[0-9]*) ;;
  *)
    echo "::error::crumb-version must be a release tag such as v1.9.0, or latest"
    exit 1
    ;;
esac

case "${RUNNER_OS:-$(uname -s)}" in
  Linux) platform=linux ;;
  macOS | Darwin) platform=macos ;;
  *)
    echo "::error::the Crumb action runs on Linux and macOS runners"
    exit 1
    ;;
esac

case "${RUNNER_ARCH:-$(uname -m)}" in
  X64 | x86_64 | amd64) architecture=x86_64 ;;
  ARM64 | arm64 | aarch64) architecture=aarch64 ;;
  *)
    echo "::error::unsupported runner architecture: ${RUNNER_ARCH:-$(uname -m)}"
    exit 1
    ;;
esac

asset="crumb-${platform}-${architecture}.tar.gz"
if [ "$version" = latest ]; then
  base="https://github.com/${repository}/releases/latest/download"
else
  base="https://github.com/${repository}/releases/download/${version}"
fi

work="${RUNNER_TEMP:-/tmp}/crumb-install"
bin="${RUNNER_TEMP:-/tmp}/crumb-bin"
rm -rf "$work"
mkdir -p "$work" "$bin"

curl --proto '=https' --tlsv1.2 --fail --location --silent --show-error \
  --retry 3 --output "$work/$asset" "$base/$asset"
curl --proto '=https' --tlsv1.2 --fail --location --silent --show-error \
  --retry 3 --output "$work/$asset.sha256" "$base/$asset.sha256"

expected=$(awk '{print $1}' "$work/$asset.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$work/$asset" | awk '{print $1}')
else
  actual=$(shasum -a 256 "$work/$asset" | awk '{print $1}')
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  echo "::error::$asset does not match its published SHA-256 checksum"
  exit 1
fi
echo "SHA-256 verified: $actual"

if [ "${VERIFY_ATTESTATION:-true}" = true ]; then
  gh attestation verify "$work/$asset" --repo "$repository"
fi

tar -xzf "$work/$asset" -C "$work"
if [ ! -f "$work/crumb" ]; then
  echo "::error::the release archive did not contain the crumb binary"
  exit 1
fi
install -m 0755 "$work/crumb" "$bin/crumb"
rm -rf "$work"
echo "$bin" >>"$GITHUB_PATH"
"$bin/crumb" --version
