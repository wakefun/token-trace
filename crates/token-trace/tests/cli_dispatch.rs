use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};

use tempfile::TempDir;
use token_trace::{format_version_line, old_executable_path};

fn token_trace_bin() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_token-trace"))
}

#[test]
fn version_flags_emit_semver_identifier_over_pipe() {
    let expected = format_version_line();
    for flag in ["--version", "-V"] {
        let output = Command::new(token_trace_bin())
            .arg(flag)
            .output()
            .expect("spawn token-trace binary");
        assert!(
            output.status.success(),
            "expected exit 0 for {flag}, got {:?}",
            output.status
        );
        let stdout = String::from_utf8(output.stdout).expect("valid utf-8 stdout");
        let stderr = String::from_utf8(output.stderr).expect("valid utf-8 stderr");
        assert_eq!(stdout.trim(), expected);
        assert!(
            stderr.is_empty(),
            "expected empty stderr for {flag}, got: {stderr}"
        );
    }
}

#[test]
fn help_flags_emit_usage_covering_all_supported_options() {
    for flag in ["--help", "-h"] {
        let output = Command::new(token_trace_bin())
            .arg(flag)
            .output()
            .expect("spawn token-trace binary");
        assert!(
            output.status.success(),
            "expected exit 0 for {flag}, got {:?}",
            output.status
        );
        let stdout = String::from_utf8(output.stdout).expect("valid utf-8 stdout");
        let stderr = String::from_utf8(output.stderr).expect("valid utf-8 stderr");
        assert!(
            stderr.is_empty(),
            "expected empty stderr for {flag}, got: {stderr}"
        );
        for required in [
            "--install",
            "--uninstall",
            "--quiet",
            "--verify-local",
            "--json",
            "--reset-cache",
            "--version",
            "--help",
        ] {
            assert!(
                stdout.contains(required),
                "expected {flag} output to mention {required}, got:\n{stdout}"
            );
        }
    }
}

#[test]
fn unknown_and_incompatible_flags_exit_nonzero_with_stderr_usage_hint() {
    for args in [
        vec!["--unknown-flag"],
        vec!["--quiet"],
        vec!["--json"],
        vec!["--install", "--uninstall"],
    ] {
        let output = Command::new(token_trace_bin())
            .args(&args)
            .output()
            .expect("spawn token-trace binary");
        assert!(
            !output.status.success(),
            "expected non-zero exit for {args:?}"
        );
        let stdout = String::from_utf8(output.stdout).expect("valid utf-8 stdout");
        let stderr = String::from_utf8(output.stderr).expect("valid utf-8 stderr");
        assert!(
            stdout.is_empty(),
            "expected empty stdout for invalid args {args:?}, got: {stdout}"
        );
        assert!(
            stderr.contains("Usage: token-trace") && stderr.contains("--help"),
            "expected usage hint on stderr for {args:?}, got:\n{stderr}"
        );
    }
}

#[test]
fn startup_cleans_up_sibling_old_executable_inside_temp_dir() {
    let temp = TempDir::new().expect("temp dir");
    let exe_name = token_trace_bin().file_name().expect("binary has file name");
    let copied_exe = temp.path().join(exe_name);
    fs::copy(token_trace_bin(), &copied_exe).expect("copy binary into temp dir");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(token_trace_bin())
            .expect("stat bin")
            .permissions()
            .mode();
        fs::set_permissions(&copied_exe, fs::Permissions::from_mode(mode | 0o755))
            .expect("ensure copied binary executable");
    }

    let old_file = old_executable_path(&copied_exe);
    fs::write(&old_file, b"stale-previous-executable").expect("create .old residue");
    assert!(old_file.is_file());

    let output = Command::new(&copied_exe)
        .arg("--version")
        .output()
        .expect("run temp-copied binary");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format_version_line()
    );
    assert!(
        !old_file.exists(),
        "expected startup cleanup to delete {}",
        old_file.display()
    );
    assert!(copied_exe.is_file());

    // Subsequent launch without `.old` must also succeed cleanly.
    let second = Command::new(&copied_exe)
        .arg("--version")
        .output()
        .expect("run temp-copied binary second time");
    assert!(second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stdout).trim(),
        format_version_line()
    );
}

#[test]
fn file_redirection_captures_full_stdout_and_stderr_including_single_stream_cases() {
    let temp = TempDir::new().expect("temp dir");

    // 1. Both stdout and stderr redirected to disk files (`--version`).
    let out_path = temp.path().join("version.out");
    let err_path = temp.path().join("version.err");
    let status = Command::new(token_trace_bin())
        .arg("--version")
        .stdout(Stdio::from(File::create(&out_path).expect("create out")))
        .stderr(Stdio::from(File::create(&err_path).expect("create err")))
        .status()
        .expect("run with file redirection");
    assert!(status.success());
    assert_eq!(
        fs::read_to_string(&out_path).expect("read out").trim(),
        format_version_line()
    );
    assert!(fs::read_to_string(&err_path).expect("read err").is_empty());

    // 2. Both stdout and stderr redirected to disk files (unknown flag -> stderr captured).
    let bad_out = temp.path().join("bad.out");
    let bad_err = temp.path().join("bad.err");
    let bad_status = Command::new(token_trace_bin())
        .arg("--unknown-file-redirect-flag")
        .stdout(Stdio::from(File::create(&bad_out).expect("create bad out")))
        .stderr(Stdio::from(File::create(&bad_err).expect("create bad err")))
        .status()
        .expect("run unknown flag with file redirection");
    assert!(!bad_status.success());
    assert!(
        fs::read_to_string(&bad_out)
            .expect("read bad out")
            .is_empty()
    );
    let bad_err_text = fs::read_to_string(&bad_err).expect("read bad err");
    assert!(bad_err_text.contains("Usage: token-trace"));

    // 3. Single-stream redirection: stdout redirected to file while stderr is inherited.
    let only_out = temp.path().join("only_stdout.out");
    let only_out_status = Command::new(token_trace_bin())
        .arg("--help")
        .stdout(Stdio::from(
            File::create(&only_out).expect("create only out"),
        ))
        .status()
        .expect("run with stdout-only file redirection");
    assert!(only_out_status.success());
    let only_out_text = fs::read_to_string(&only_out).expect("read only out");
    assert!(only_out_text.contains("--install"));
    assert!(only_out_text.contains("--uninstall"));

    // 4. Single-stream redirection: stderr redirected to file while stdout is inherited.
    let only_err = temp.path().join("only_stderr.err");
    let only_err_status = Command::new(token_trace_bin())
        .arg("--unknown-stderr-only-flag")
        .stderr(Stdio::from(
            File::create(&only_err).expect("create only err"),
        ))
        .status()
        .expect("run with stderr-only file redirection");
    assert!(!only_err_status.success());
    let only_err_text = fs::read_to_string(&only_err).expect("read only err");
    assert!(only_err_text.contains("Usage: token-trace"));
}
