# typed: strict
# frozen_string_literal: true

# Homebrew formula template for the expressir CLI (expressir-rs#314).
#
# The formula builds the `expressir` binary from the released crates.io
# tarball with `cargo install`; `url` and `sha256` pin the immutable
# crates.io tarball of one version. Release automation
# (.github/workflows/distribution.yml) regenerates this formula for every
# release tag with scripts/update_homebrew_formula.sh and publishes it as
# Formula/expressir.rb in the expressir/homebrew-tap tap and as the
# `expressir.rb` asset of the GitHub release.
#
# This in-tree file is the template the release workflow starts from.
# Refresh its pin with the same script (crates.io tarballs are immutable,
# so the checksum is stable for a version):
#
#   scripts/update_homebrew_formula.sh <version>
#
# Homebrew 7 refuses path formulae (brew install --formula ./expressir.rb),
# so install through the published tap or a throwaway local tap:
#
#   brew tap expressir/tap && brew trust expressir/tap
#   brew install expressir/tap/expressir
#   brew test expressir/tap/expressir
#
#   brew tap-new local/expressir --no-git
#   cp packaging/homebrew/expressir.rb "$(brew --repo local/expressir)/Formula/expressir.rb"
#   brew trust local/expressir && brew install local/expressir/expressir
#
# See docs/distribution.md for the full distribution guide.
class Expressir < Formula
  desc "Rust engine for EXPRESS (ISO 10303-11) schemas and Part 21 populations"
  homepage "https://github.com/expressir/expressir-rs"
  url "https://static.crates.io/crates/expressir/expressir-2.5.37.crate"
  sha256 "541e1164b85f5ca66a4cea40fc8a59795056cfb5d25472c4fd2447a0161e4655"
  license "MIT"

  head "https://github.com/expressir/expressir-rs.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/expressir version")

    (testpath/"demo.exp").write <<~EXPRESS
      SCHEMA demo;
      ENTITY e;
        a : STRING;
      END_ENTITY;
      END_SCHEMA;
    EXPRESS

    assert_match "SCHEMA demo;", shell_output("#{bin}/expressir format #{testpath}/demo.exp")
  end
end
