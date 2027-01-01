#!/usr/bin/env bash
# Update or check the Homebrew formula for expressir against crates.io.
#
# The formula pins the immutable crates.io tarball:
#
#   url "https://static.crates.io/crates/expressir/expressir-<version>.crate"
#   sha256 "<sha256 of that tarball>"
#
# crates.io tarballs are immutable per version, so the sha256 of a released
# version never changes. This script downloads the tarball for a version,
# verifies that its packaged Cargo.toml carries that version, computes the
# sha256, and rewrites the url/sha256 pair in the formula template.
#
# Usage:
#   scripts/update_homebrew_formula.sh <version> [--output <path>]
#       Rewrite url/sha256 for <version> from the crates.io tarball.
#       Default output: packaging/homebrew/expressir.rb (this repository).
#
#   scripts/update_homebrew_formula.sh --check [<formula.rb>]
#       Verify the formula's declared version, URL, and sha256 against
#       crates.io without modifying it.
#       Default: packaging/homebrew/expressir.rb.
#
# Environment:
#   EXPRESSIR_CRATE_WAIT_ATTEMPTS  download attempts while the crate is not
#                                  yet visible on crates.io (default 1; the
#                                  release workflow waits after the tag push).
#   EXPRESSIR_CRATE_WAIT_SECONDS   seconds between attempts (default 15).
set -euo pipefail

script_dir="$(cd "$(dirname "$0")" && pwd)"
repo_root="$(cd "${script_dir}/.." && pwd)"
default_formula="${repo_root}/packaging/homebrew/expressir.rb"

cleanup_dir=""
cleanup() {
  if [ -n "${cleanup_dir}" ]; then
    rm -rf "${cleanup_dir}"
  fi
}
trap cleanup EXIT

log() { printf '%s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Usage:
  scripts/update_homebrew_formula.sh <version> [--output <path>]
      Rewrite the formula's url and sha256 for <version> from the crates.io
      tarball. Default output: packaging/homebrew/expressir.rb.

  scripts/update_homebrew_formula.sh --check [<formula.rb>]
      Verify the formula's url, version, and sha256 against crates.io
      without modifying it.

Environment:
  EXPRESSIR_CRATE_WAIT_ATTEMPTS  download attempts while the crate is not
                                 yet visible on crates.io (default 1)
  EXPRESSIR_CRATE_WAIT_SECONDS   seconds between attempts (default 15)
EOF
}

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$1" | awk '{print $NF}'
  else
    die "no sha256 tool found (need sha256sum, shasum, or openssl)"
  fi
}

valid_version() {
  [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]
}

crate_url() {
  printf 'https://static.crates.io/crates/expressir/expressir-%s.crate\n' "$1"
}

# Download expressir-<version>.crate to <tarball>, retrying while crates.io
# has not published the version yet (a release tag can land seconds before
# the registry tarball is visible), then verify the archive's manifest.
fetch_crate() {
  local version="$1" tarball="$2" url attempts interval attempt packaged_version listing
  url="$(crate_url "$version")"
  attempts="${EXPRESSIR_CRATE_WAIT_ATTEMPTS:-1}"
  interval="${EXPRESSIR_CRATE_WAIT_SECONDS:-15}"
  attempt=1
  while :; do
    if curl -fsSL --max-time 180 -A "expressir-rs-formula-updater" -o "$tarball" "$url"; then
      break
    fi
    if [ "$attempt" -ge "$attempts" ]; then
      die "could not download ${url} after ${attempt} attempt(s)"
    fi
    log "waiting for ${url} (attempt ${attempt}/${attempts})"
    sleep "$interval"
    attempt=$((attempt + 1))
  done
  listing="$(tar -tzf "$tarball" 2>/dev/null || true)"
  if ! grep -Fxq "expressir-${version}/Cargo.toml" <<<"$listing"; then
    die "${url} does not contain expressir-${version}/Cargo.toml"
  fi
  packaged_version="$(tar -xzOf "$tarball" "expressir-${version}/Cargo.toml" \
    | awk -F'"' '/^version = "/ { print $2; exit }')"
  if [ "$packaged_version" != "$version" ]; then
    die "${url} packages version '${packaged_version}', expected '${version}'"
  fi
}

formula_url() {
  sed -n 's|^  url "\(https://static\.crates\.io/crates/expressir/expressir-[^"]*\.crate\)"$|\1|p' "$1"
}

formula_sha() {
  sed -n 's|^  sha256 "\([0-9a-f][0-9a-f]*\)"$|\1|p' "$1"
}

formula_version() {
  formula_url "$1" | sed -n 's|.*/expressir-\([0-9][0-9A-Za-z.-]*\)\.crate$|\1|p'
}

check_formula() {
  local formula="$1" version url declared_sha expected_url actual_sha tarball
  [ -f "$formula" ] || die "formula not found: ${formula}"
  version="$(formula_version "$formula")"
  [ -n "$version" ] || die "${formula} has no crates.io expressir url line"
  url="$(formula_url "$formula")"
  declared_sha="$(formula_sha "$formula")"
  [ -n "$declared_sha" ] || die "${formula} has no 64-hex sha256 line"
  expected_url="$(crate_url "$version")"
  if [ "$url" != "$expected_url" ]; then
    die "${formula} url is ${url}, expected ${expected_url}"
  fi
  if ! valid_version "$version"; then
    die "${formula} declares '${version}', which is not a release version (expected X.Y.Z)"
  fi
  cleanup_dir="$(mktemp -d "${TMPDIR:-/tmp}/expressir-formula.XXXXXX")"
  tarball="${cleanup_dir}/expressir-${version}.crate"
  fetch_crate "$version" "$tarball"
  actual_sha="$(sha256_file "$tarball")"
  rm -rf "${cleanup_dir}"
  cleanup_dir=""
  if [ "$declared_sha" != "$actual_sha" ]; then
    die "${formula} sha256 is ${declared_sha}, crates.io tarball sha256 is ${actual_sha}"
  fi
  echo "formula OK: expressir ${version} (sha256 ${actual_sha})"
}

update_formula() {
  local version="$1" output="$2" template="$3" url sha tarball url_count sha_count
  local previous_url previous_sha tmp_out
  valid_version "$version" || die "version '${version}' is not a release version (expected X.Y.Z)"
  [ -f "$template" ] || die "template not found: ${template}"
  cleanup_dir="$(mktemp -d "${TMPDIR:-/tmp}/expressir-formula.XXXXXX")"
  tarball="${cleanup_dir}/expressir-${version}.crate"
  fetch_crate "$version" "$tarball"
  sha="$(sha256_file "$tarball")"
  rm -rf "${cleanup_dir}"
  cleanup_dir=""
  url="$(crate_url "$version")"

  url_count="$(grep -c '^  url "https://static\.crates\.io/crates/expressir/expressir-' "$template" || true)"
  sha_count="$(grep -c '^  sha256 "[0-9a-f]\{64\}"' "$template" || true)"
  if [ "$url_count" -ne 1 ] || [ "$sha_count" -ne 1 ]; then
    die "${template} must carry exactly one crates.io url line and one sha256 line (found ${url_count} url, ${sha_count} sha256)"
  fi
  previous_url="$(formula_url "$template" || true)"
  previous_sha="$(formula_sha "$template" || true)"

  mkdir -p "$(dirname "$output")"
  tmp_out="${output}.tmp.$$"
  awk -v url="$url" -v sha="$sha" '
    /^  url "https:\/\/static\.crates\.io\/crates\/expressir\/expressir-/ { print "  url \"" url "\""; next }
    /^  sha256 "[0-9a-f][0-9a-f]*"/ { print "  sha256 \"" sha "\""; next }
    { print }
  ' "$template" > "$tmp_out"
  if command -v ruby >/dev/null 2>&1; then
    if ! ruby -c "$tmp_out" >/dev/null; then
      rm -f "$tmp_out"
      die "generated formula ${tmp_out} failed ruby -c"
    fi
  fi
  mv "$tmp_out" "$output"
  if [ "$output" = "$template" ] && [ "$previous_url" = "$url" ] && [ "$previous_sha" = "$sha" ]; then
    echo "formula unchanged: expressir ${version} (sha256 ${sha})"
  else
    echo "updated ${output}: expressir ${version} (sha256 ${sha})"
  fi
}

mode="update"
version=""
output="$default_formula"
formula="$default_formula"
while [ $# -gt 0 ]; do
  case "$1" in
    --check)
      mode="check"
      ;;
    --output)
      [ $# -ge 2 ] || die "--output requires a path"
      shift
      output="$1"
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      die "unknown option: $1 (try --help)"
      ;;
    *)
      if [ "$mode" = "check" ]; then
        formula="$1"
      else
        [ -z "$version" ] || die "unexpected extra argument: $1"
        version="$1"
      fi
      ;;
  esac
  shift
done

if [ "$mode" = "check" ]; then
  check_formula "$formula"
else
  [ -n "$version" ] || { usage >&2; exit 2; }
  update_formula "$version" "$output" "$default_formula"
fi
