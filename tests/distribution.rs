//! Distribution artifact drift gate (expressir#1097): the Dockerfile, the
//! Homebrew formula template, and the distribution workflow must keep the
//! published surface contract documented in `docs/distribution.md`.

use regex::Regex;

// Normalize CRLF so the checks hold on Windows checkouts too.
fn normalized(text: String) -> String {
    text.replace("\r\n", "\n")
}

fn repo_file(relative: &str) -> String {
    let text = std::fs::read_to_string(format!("{}/{relative}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("{relative} is readable: {e}"));
    normalized(text)
}

#[test]
fn dockerfile_ships_the_cli_header_library_as_a_non_root_user() {
    let dockerfile = repo_file("Dockerfile");
    for needle in [
        "FROM rust:1-bookworm AS builder",
        "cargo build --release --locked --bin expressir --lib",
        "FROM debian:bookworm-slim AS runtime",
        "ARG EXPRESSIR_VERSION=",
        "org.opencontainers.image.source=\"https://github.com/expressir/expressir-rs\"",
        "COPY --from=builder /src/target/release/expressir /usr/local/bin/expressir",
        "COPY --from=builder /src/target/release/libexpressir.so /usr/local/lib/libexpressir.so",
        "COPY include/expressir.h /usr/local/include/expressir.h",
        "USER expressir",
    ] {
        assert!(dockerfile.contains(needle), "Dockerfile lacks `{needle}`");
    }
}

#[test]
fn homebrew_formula_pins_the_immutable_crates_io_tarball() {
    let formula = repo_file("packaging/homebrew/expressir.rb");
    assert!(formula.contains("class Expressir < Formula"));
    let url = Regex::new(
        r#"(?m)^  url "https://static\.crates\.io/crates/expressir/expressir-(\d+\.\d+\.\d+)\.crate"$"#,
    )
    .expect("url regex");
    assert!(
        url.is_match(&formula),
        "the formula pins a static.crates.io expressir tarball"
    );
    let sha = Regex::new(r#"(?m)^  sha256 "[0-9a-f]{64}"$"#).expect("sha regex");
    assert!(
        sha.is_match(&formula),
        "the formula pins a 64-hex tarball sha256"
    );
    assert!(formula.contains("depends_on \"rust\" => :build"));
    assert!(formula.contains("system \"cargo\", \"install\", *std_cargo_args"));
    assert!(formula.contains("#{bin}/expressir version"));
    assert!(formula.contains("assert_match \"SCHEMA demo;\""));
}

#[test]
fn distribution_workflow_publishes_the_container_image_and_formula() {
    let workflow = repo_file(".github/workflows/distribution.yml");
    for needle in [
        "\"v*\"",
        "packages: write",
        "ghcr.io/${{ github.repository }}",
        "linux/amd64",
        "linux/arm64",
        "ubuntu-22.04-arm",
        "scripts/container_smoke_test.sh",
        "docker buildx imagetools create",
        "scripts/update_homebrew_formula.sh",
        "brew install",
        "brew test",
        "expressir/homebrew-tap",
        "gh release upload",
        "EXPRESSIR_CI_PAT_TOKEN",
    ] {
        assert!(
            workflow.contains(needle),
            "distribution.yml lacks `{needle}`"
        );
    }
}

#[test]
fn distribution_scripts_and_docs_are_present() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for relative in [
        "scripts/container_smoke_test.sh",
        "scripts/update_homebrew_formula.sh",
    ] {
        let path = root.join(relative);
        let contents = normalized(
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{relative}: {e}")),
        );
        assert!(contents.starts_with("#!/usr/bin/env bash\n"));
        assert!(contents.contains("set -euo pipefail"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .expect("script metadata")
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0, "{relative} is executable");
        }
    }
    let guide = repo_file("docs/distribution.md");
    for needle in [
        "ghcr.io/expressir/expressir-rs",
        "expressir/tap/expressir",
        "scripts/update_homebrew_formula.sh",
        "scripts/container_smoke_test.sh",
    ] {
        assert!(
            guide.contains(needle),
            "docs/distribution.md lacks `{needle}`"
        );
    }
}
