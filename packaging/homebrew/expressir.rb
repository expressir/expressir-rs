# typed: strict
# frozen_string_literal: true

# Homebrew formula template for the expressir CLI (expressir-rs#314).
#
# The formula builds the `expressir` binary from the released crates.io
# tarball with `cargo install`. It lives in-tree as a template: bump
# `url` and `sha256` with each release (the crates.io tarball is
# immutable per version), then install it directly or copy it into a
# tap:
#
#   brew install --formula ./packaging/homebrew/expressir.rb
#   brew test expressir
#
# See docs/distribution.md for the full distribution guide.
class Expressir < Formula
  desc "Rust engine for EXPRESS (ISO 10303-11) schemas and Part 21 populations"
  homepage "https://github.com/expressir/expressir-rs"
  url "https://static.crates.io/crates/expressir/expressir-2.5.35.crate"
  sha256 "8c275028045275d99893658e1cf8221a64f1aeeac46d22dc1a6244752ab79f9d"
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
