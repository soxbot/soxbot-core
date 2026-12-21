#!/bin/sh
# ============================================================================
# soxbot installer — served at https://sox.bot/install.sh
#
#   curl -fsSL https://sox.bot/install.sh | sh
#
# Downloads the latest GitHub release binary for your OS/arch, verifies the
# SHA-256 checksum, and installs `soxbot` into your PATH.
#
# Supported: Linux (x86_64 / aarch64), macOS (x86_64 / arm64).
# Windows:   not supported yet — use WSL and run this script inside it
#
# Env overrides:
#   SOXBOT_VERSION   install a specific tag (e.g. v0.11.1); default: latest
#   SOXBOT_INSTALL_DIR  install directory; default: /usr/local/bin if writable,
#                       else ~/.local/bin
# ============================================================================
set -eu

REPO="soxbot/soxbot-core"
BIN="soxbot"

err() { printf 'soxbot install: error: %s\n' "$*" >&2; exit 1; }
msg() { printf 'soxbot install: %s\n' "$*"; }

# --- 0. prerequisites -------------------------------------------------------
command -v curl >/dev/null 2>&1 || err "curl is required"
command -v tar  >/dev/null 2>&1 || err "tar is required"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    err "no sha256 tool found (need sha256sum or shasum)"
  fi
}

# --- 1. detect OS / arch ----------------------------------------------------
case "$(uname -s)" in
  Linux)  os="linux" ;;
  Darwin) os="apple-darwin" ;;
  *)      err "unsupported OS: $(uname -s) (Windows: not supported yet — use WSL)" ;;
esac

case "$(uname -m)" in
  x86_64|amd64)  arch="x86_64" ;;
  arm64|aarch64) arch="aarch64" ;;
  *)             err "unsupported architecture: $(uname -m)" ;;
esac

asset="${BIN}-${arch}-${os}.tar.gz"

# --- 2. resolve version -----------------------------------------------------
version="${SOXBOT_VERSION:-}"
if [ -z "$version" ]; then
  msg "resolving latest release…"
  api="https://api.github.com/repos/${REPO}/releases/latest"
  version=$(curl -fsSL "$api" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n1)
  [ -n "$version" ] || err "could not resolve latest release from ${api}"
fi
msg "version: ${version}"

base="https://github.com/${REPO}/releases/download/${version}"
tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT INT TERM

# --- 3. download + verify ---------------------------------------------------
msg "downloading ${asset}…"
curl -fsSL -o "${tmpdir}/${asset}" "${base}/${asset}" \
  || err "download failed: ${base}/${asset} (no release asset for this platform?)"

msg "verifying checksum…"
curl -fsSL -o "${tmpdir}/SHA256SUMS.txt" "${base}/SHA256SUMS.txt" \
  || err "could not download SHA256SUMS.txt"
expected=$(grep " ${asset}\$" "${tmpdir}/SHA256SUMS.txt" | awk '{print $1}')
[ -n "$expected" ] || err "no checksum line for ${asset}"
actual=$(sha256_of "${tmpdir}/${asset}")
[ "$expected" = "$actual" ] || err "checksum mismatch (expected ${expected}, got ${actual})"
msg "checksum OK"

# --- 4. extract + install ---------------------------------------------------
tar -xzf "${tmpdir}/${asset}" -C "$tmpdir"
[ -f "${tmpdir}/${BIN}" ] || err "archive does not contain '${BIN}'"

if [ -n "${SOXBOT_INSTALL_DIR:-}" ]; then
  destdir="$SOXBOT_INSTALL_DIR"
elif [ -w /usr/local/bin ] 2>/dev/null; then
  destdir="/usr/local/bin"
else
  destdir="${HOME}/.local/bin"
fi
mkdir -p "$destdir"
install -m 755 "${tmpdir}/${BIN}" "${destdir}/${BIN}" \
  || { cp "${tmpdir}/${BIN}" "${destdir}/${BIN}" && chmod 755 "${destdir}/${BIN}"; } \
  || err "could not install into ${destdir}"
msg "installed: ${destdir}/${BIN}"

# --- 5. PATH hint + smoke ---------------------------------------------------
case ":${PATH}:" in
  *":${destdir}:"*) ;;
  *) msg "note: ${destdir} is not in your PATH — add it, e.g.:"
     msg "  export PATH=\"${destdir}:\$PATH\"" ;;
esac

if command -v "$BIN" >/dev/null 2>&1; then
  msg "smoke: $("$BIN" --version 2>/dev/null || echo 'version check failed')"
else
  msg "installed. Restart your shell (or fix PATH) and run: soxbot --version"
fi

# --- 6. default config (idempotent) ----------------------------------------
# Create ~/.soxbot/config.json + models.json when absent (never overwrites).
# The same check runs on first interactive start; doing it here means the first
# `soxbot` works without a separate `soxbot --init`.
soxbot_home="${SOXBOT_HOME:-${HOME:-}/.soxbot}"
if [ "${soxbot_home}" = "/.soxbot" ]; then
  # HOME 未设（容器 / env -i）：拿不到家目录，跳过 step 6 只提示，别去写 /.soxbot。
  msg "note: HOME is unset — skipping default config; run '${BIN} --init' once HOME is set"
elif [ -f "${soxbot_home}/config.json" ] && [ -f "${soxbot_home}/models.json" ]; then
  msg "config: ${soxbot_home} already initialized"
else
  msg "config: creating default files in ${soxbot_home}…"
  if ! "${destdir}/${BIN}" --init; then
    msg "note: could not create the default config automatically — run '${BIN} --init' after install"
  fi
fi

msg "done. Run 'soxbot' to start."
