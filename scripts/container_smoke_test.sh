#!/usr/bin/env bash
# Smoke test an expressir container image.
#
# Verifies the image contract from the outside: non-root runtime identity,
# CLI + C header + cdylib layout, OCI source label, and the CLI subcommands
# (`version`, `help`, stdin `format`/`parse`, and a bind-mounted file).
#
# Usage:
#   scripts/container_smoke_test.sh <image> <expected-version> [expected-arch]
#
#   <image>             image reference (tag or digest) present in the local
#                       Docker daemon (pull it first)
#   <expected-version>  crate version the image must report, e.g. 2.5.37
#   [expected-arch]     optional `uname -m` value inside the container:
#                       x86_64 for linux/amd64, aarch64 for linux/arm64
set -euo pipefail

image="${1:-}"
expected_version="${2:-}"
expected_arch="${3:-}"
if [ -z "${image}" ] || [ -z "${expected_version}" ]; then
  echo "usage: $0 <image> <expected-version> [expected-arch]" >&2
  exit 2
fi

docker_bin="${DOCKER:-docker}"
if ! command -v "${docker_bin}" >/dev/null 2>&1; then
  echo "error: ${docker_bin} not found" >&2
  exit 1
fi

fail() {
  echo "FAIL: $*" >&2
  exit 1
}
pass() {
  echo "ok: $*"
}

# 1. The image config carries a non-root user (the Dockerfile sets the
#    `expressir` user, uid 10001).
config_user="$("${docker_bin}" inspect --format '{{.Config.User}}' "${image}")"
case "${config_user}" in
  expressir|10001) pass "image user is ${config_user}" ;;
  *) fail "image user is '${config_user}', expected expressir (10001)" ;;
esac

# 2. Running as the default user lands on uid 10001 / expressir.
uid="$("${docker_bin}" run --rm --entrypoint id "${image}" -u)"
[ "${uid}" = "10001" ] || fail "runtime uid is '${uid}', expected 10001"
uname_id="$("${docker_bin}" run --rm --entrypoint id "${image}" -un)"
[ "${uname_id}" = "expressir" ] || fail "runtime user is '${uname_id}', expected expressir"
pass "runtime identity is expressir (uid ${uid})"

# 3. Architecture (when the caller expects one).
if [ -n "${expected_arch}" ]; then
  arch="$("${docker_bin}" run --rm --entrypoint uname "${image}" -m)"
  [ "${arch}" = "${expected_arch}" ] || fail "container architecture is '${arch}', expected '${expected_arch}'"
  pass "container architecture is ${arch}"
fi

# 4. CLI, header, and cdylib are installed at the documented paths, the
#    header is the C ABI (not a stub), and ldconfig resolves the cdylib.
"${docker_bin}" run --rm --entrypoint sh "${image}" -c '
  set -eu
  test -x /usr/local/bin/expressir
  test -s /usr/local/include/expressir.h
  grep -q "expr_parse_schema" /usr/local/include/expressir.h
  test -s /usr/local/lib/libexpressir.so
  (ldconfig -p || /sbin/ldconfig -p) | grep -q "libexpressir\.so"
'
pass "CLI, include/expressir.h, libexpressir.so present and resolvable"

# 5. The OCI source label points at the repository (links the GHCR package).
source_label="$("${docker_bin}" inspect --format '{{index .Config.Labels "org.opencontainers.image.source"}}' "${image}")"
[ "${source_label}" = "https://github.com/expressir/expressir-rs" ] \
  || fail "org.opencontainers.image.source is '${source_label}', expected https://github.com/expressir/expressir-rs"
pass "OCI source label is ${source_label}"

# 6. `expressir version` reports the expected crate version, and `help`
#    renders the usage text.
version_out="$("${docker_bin}" run --rm "${image}" version | tr -d '\r')"
[ "${version_out}" = "expressir ${expected_version}" ] \
  || fail "expressir version printed '${version_out}', expected 'expressir ${expected_version}'"
pass "expressir version -> ${version_out}"

help_out="$("${docker_bin}" run --rm "${image}" help)"
grep -q 'USAGE:' <<<"${help_out}" || fail "help output has no USAGE: block"
pass "expressir help prints the usage"

# 7. format and parse over stdin (the entrypoint passes subcommands through).
schema="$(printf 'SCHEMA demo;\n\n  ENTITY e;\n    a : STRING;\n  END_ENTITY;\n\nEND_SCHEMA;\n')"
formatted="$(printf '%s' "${schema}" | "${docker_bin}" run --rm -i "${image}" format - | tr -d '\r')"
grep -q 'SCHEMA demo;' <<<"${formatted}" || fail "format output lacks SCHEMA demo;"
grep -q 'END_SCHEMA;' <<<"${formatted}" || fail "format output lacks END_SCHEMA;"
pass "expressir format - renders the demo schema"

parsed="$(printf '%s' "${schema}" | "${docker_bin}" run --rm -i "${image}" parse -)"
grep -q '"_class"' <<<"${parsed}" || fail "parse output is not the model-hash wire"
pass "expressir parse - emits the model-hash wire"

# 8. A read-only bind mount is readable by the non-root user.
mount_dir="$(mktemp -d "${TMPDIR:-/tmp}/expressir-mount.XXXXXX")"
chmod 755 "${mount_dir}"
printf '%s' "${schema}" > "${mount_dir}/demo.exp"
chmod 644 "${mount_dir}/demo.exp"
mounted="$("${docker_bin}" run --rm -v "${mount_dir}:/work:ro" "${image}" format /work/demo.exp | tr -d '\r')"
rm -rf "${mount_dir}"
grep -q 'SCHEMA demo;' <<<"${mounted}" || fail "format on a bind-mounted file failed"
pass "bind-mounted schema formats as uid 10001"

echo "container smoke test passed: ${image} (expressir ${expected_version})"
