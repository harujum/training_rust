//! Runs the built binary. No test here opens a listening port: `BIND_ADDR` is invalid, so even a
//! regression that starts the server stops before binding.
#![allow(clippy::expect_used)]

use std::{
    ffi::OsStr,
    process::{Command, Output},
};

fn run<S: AsRef<OsStr>>(args: &[S]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_server"))
        .args(args)
        .env("BIND_ADDR", "invalid")
        .output()
        .expect("run the server binary")
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("UTF-8 output")
}

fn assert_usage_error(output: &Output) {
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).starts_with("エラー: "));
}

#[test]
fn prints_the_version() {
    for flag in ["--version", "-V"] {
        let output = run(&[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        assert_eq!(
            text(&output.stdout),
            format!("image-converter {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn prints_help() {
    for flag in ["--help", "-h"] {
        let output = run(&[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        let help = text(&output.stdout);
        for expected in [
            "環境変数",
            "BIND_ADDR",
            "ALLOWED_HOSTS",
            "TEMP_DIR",
            "MAX_CONCURRENT_JOBS",
            "README",
        ] {
            assert!(help.contains(expected), "{flag}: {expected}");
        }
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn rejects_unknown_and_multiple_arguments() {
    assert_usage_error(&run(&["--port"]));
    assert_usage_error(&run(&["--help", "--version"]));
}

#[cfg(unix)]
#[test]
fn rejects_non_utf8_argument_without_panicking() {
    use std::os::unix::ffi::OsStrExt;

    assert_usage_error(&run(&[OsStr::from_bytes(b"-\xff")]));
}

#[test]
fn starts_the_server_without_arguments() {
    let output = run::<&str>(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("BIND_ADDR"));
}
