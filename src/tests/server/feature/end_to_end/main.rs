//! End-to-end tests of the release binary that `cargo xtask check` has built.

use std::path::PathBuf;
use std::process::Command;

fn binary() -> PathBuf {
    let path = std::env::var_os("ARGANI_TEST_BINARY");
    assert!(
        path.is_some(),
        "ARGANI_TEST_BINARY is not set; run 'cargo xtask check --stage end-to-end-tests'"
    );
    PathBuf::from(path.unwrap_or_default())
}

#[test]
fn reports_the_product_version() {
    let output = Command::new(binary()).arg("--version").output().unwrap();

    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    // The stage builds for this machine, statically against musl on Linux.
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    let expected = format!(
        "argani {} {}-{system}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    );
    assert_eq!(text, expected);
}
