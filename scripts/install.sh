#!/bin/sh
set -eu

REPOSITORY="JLugagne/bolis"
VERSION="${BOLIS_VERSION:-latest}"
INSTALL_DIR="${BOLIS_INSTALL_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Linux) ;;
  *)
    echo "bolis prebuilt binaries are available for Linux only" >&2
    echo "Build from source with Docker instead: https://github.com/${REPOSITORY}#quick-start" >&2
    exit 1
    ;;
esac

case "$(uname -m)" in
  x86_64|amd64) target="x86_64-unknown-linux-gnu" ;;
  aarch64|arm64) target="aarch64-unknown-linux-gnu" ;;
  *)
    echo "unsupported architecture: $(uname -m)" >&2
    exit 1
    ;;
esac

case "$VERSION" in
  latest)
    base_url="https://github.com/${REPOSITORY}/releases/latest/download"
    ;;
  v*)
    base_url="https://github.com/${REPOSITORY}/releases/download/${VERSION}"
    ;;
  *)
    base_url="https://github.com/${REPOSITORY}/releases/download/v${VERSION}"
    ;;
esac

archive="bolis-${target}.tar.gz"
checksums="SHA256SUMS"
tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

echo "Downloading ${base_url}/${archive}"
curl -fsSL "${base_url}/${archive}" -o "${tmp_dir}/${archive}"
echo "Downloading ${base_url}/${checksums}"
curl -fsSL "${base_url}/${checksums}" -o "${tmp_dir}/${checksums}"

expected_line="$(grep -E "[[:space:]]${archive}\$" "${tmp_dir}/${checksums}" || true)"
if [ -z "${expected_line}" ]; then
  echo "checksum entry for ${archive} not found in ${checksums}" >&2
  exit 1
fi
printf '%s\n' "${expected_line}" > "${tmp_dir}/expected.sha256"
if command -v sha256sum >/dev/null 2>&1; then
  (cd "${tmp_dir}" && sha256sum -c expected.sha256)
elif command -v shasum >/dev/null 2>&1; then
  (cd "${tmp_dir}" && shasum -a 256 -c expected.sha256)
else
  echo "sha256sum or shasum is required to verify ${archive}" >&2
  exit 1
fi

tar -xzf "${tmp_dir}/${archive}" -C "${tmp_dir}"
mkdir -p "${INSTALL_DIR}"
install -m 0755 "${tmp_dir}/bolis" "${INSTALL_DIR}/bolis"
echo "Installed bolis to ${INSTALL_DIR}/bolis"

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    echo "Add ${INSTALL_DIR} to PATH, then run: bolis --help"
    ;;
esac
