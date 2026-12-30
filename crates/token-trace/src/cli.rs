//! Structured CLI argument parser and help/version formatters for `token-trace`.

use std::fmt;

const USAGE_HINT: &str = "Usage: token-trace [--install [--quiet] | --uninstall [--quiet] | --verify-local [--json] [--reset-cache] | --version | --help]\nRun 'token-trace --help' for more information.";

/// Parsed CLI command to execute instead of (or as) launching the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    /// Launch the native desktop GUI application.
    LaunchGui,
    /// Install Token Trace as a native desktop application (binary/bundle + shortcuts/menu entry).
    Install { quiet: bool },
    /// Remove installed desktop application files and shortcuts/menu entries.
    Uninstall { quiet: bool },
    /// Run local telemetry inspection and zero-intrusion verification.
    VerifyLocal { json: bool, reset_cache: bool },
    /// Print the SemVer-parseable version string (`token-trace <version>`) and exit.
    Version,
    /// Print CLI usage information and exit.
    Help,
}

/// Error returned when CLI arguments contain unrecognized or incompatible flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliParseError {
    message: String,
    usage_hint: &'static str,
}

impl CliParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            usage_hint: USAGE_HINT,
        }
    }

    /// Returns the human-readable reason argument parsing failed.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the concise usage hint shown alongside the error on stderr.
    pub fn usage_hint(&self) -> &'static str {
        self.usage_hint
    }
}

impl fmt::Display for CliParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error: {}\n{}", self.message, self.usage_hint)
    }
}

impl std::error::Error for CliParseError {}

/// Returns `true` when `arg` is a macOS LaunchServices process serial number token (`-psn_*`).
pub fn is_macos_launchservices_arg(arg: &str) -> bool {
    arg.starts_with("-psn_")
}

/// Returns `true` when `args` (excluding `argv[0]`) contain at least one non-LaunchServices
/// argument, meaning the invocation should be treated as a CLI run (either a CLI command or a
/// CLI parse error) rather than a silent GUI launch.
pub fn has_cli_invocation_args<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter()
        .any(|arg| !is_macos_launchservices_arg(arg.as_ref()))
}

/// Formats the canonical SemVer-parseable version line printed by `--version` / `-V`.
pub fn format_version_line() -> String {
    format!("token-trace {}", env!("CARGO_PKG_VERSION"))
}

/// Formats the concise CLI usage text printed by `--help` / `-h`.
pub fn format_help_text() -> String {
    format!(
        "{version}\n\
         Local AI compute telemetry and Token consumption analyzer.\n\
         \n\
         USAGE:\n\
         \x20   token-trace [OPTIONS]\n\
         \n\
         OPTIONS:\n\
         \x20   --install                 Install Token Trace as a native desktop app and create shortcuts\n\
         \x20   --uninstall               Remove the installed desktop app and shortcuts/menu entries\n\
         \x20   --quiet                   Suppress stdout summary output (used with --install or --uninstall)\n\
         \x20   --verify-local            Inspect local telemetry sources and verify zero-intrusion scanning\n\
         \x20   --json                    Emit --verify-local report as formatted JSON\n\
         \x20   --reset-cache             Clear the scan cache before running --verify-local\n\
         \x20   -V, --version             Print version information (`token-trace <version>`) and exit\n\
         \x20   -h, --help                Print this help message and exit\n\
         \n\
         Running without options opens the Token Trace desktop window.",
        version = format_version_line(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrimaryMode {
    Install,
    Uninstall,
    VerifyLocal,
    Version,
    Help,
}

impl PrimaryMode {
    fn flag_name(self) -> &'static str {
        match self {
            Self::Install => "--install",
            Self::Uninstall => "--uninstall",
            Self::VerifyLocal => "--verify-local",
            Self::Version => "--version",
            Self::Help => "--help",
        }
    }
}

/// Parses process arguments (excluding `argv[0]`) into a [`CliAction`].
///
/// macOS LaunchServices `-psn_*` tokens are silently ignored so Finder/Launchpad launches enter
/// [`CliAction::LaunchGui`]. Unrecognized arguments or incompatible flag combinations return a
/// [`CliParseError`] with an error description and usage hint.
pub fn parse_cli_args<S: AsRef<str>>(args: &[S]) -> Result<CliAction, CliParseError> {
    let mut mode: Option<PrimaryMode> = None;
    let mut quiet = false;
    let mut json = false;
    let mut reset_cache = false;

    for raw in args {
        let arg = raw.as_ref();
        if is_macos_launchservices_arg(arg) {
            continue;
        }

        let next_mode = match arg {
            "--install" => Some(PrimaryMode::Install),
            "--uninstall" => Some(PrimaryMode::Uninstall),
            "--verify-local" => Some(PrimaryMode::VerifyLocal),
            "--version" | "-V" => Some(PrimaryMode::Version),
            "--help" | "-h" => Some(PrimaryMode::Help),
            "--quiet" => {
                quiet = true;
                None
            }
            "--json" => {
                json = true;
                None
            }
            "--reset-cache" => {
                reset_cache = true;
                None
            }
            _ => {
                return Err(CliParseError::new(format!("unrecognized argument '{arg}'")));
            }
        };

        if let Some(candidate) = next_mode {
            if let Some(existing) = mode {
                if existing != candidate {
                    return Err(CliParseError::new(format!(
                        "conflicting flags: '{}' cannot be combined with '{}'",
                        candidate.flag_name(),
                        existing.flag_name()
                    )));
                }
            } else {
                mode = Some(candidate);
            }
        }
    }

    match mode {
        None => {
            if quiet {
                return Err(CliParseError::new(
                    "'--quiet' requires '--install' or '--uninstall'",
                ));
            }
            if json {
                return Err(CliParseError::new("'--json' requires '--verify-local'"));
            }
            if reset_cache {
                return Err(CliParseError::new(
                    "'--reset-cache' requires '--verify-local'",
                ));
            }
            Ok(CliAction::LaunchGui)
        }
        Some(PrimaryMode::Install) => {
            if json {
                return Err(CliParseError::new(
                    "'--json' is only valid with '--verify-local'",
                ));
            }
            if reset_cache {
                return Err(CliParseError::new(
                    "'--reset-cache' is only valid with '--verify-local'",
                ));
            }
            Ok(CliAction::Install { quiet })
        }
        Some(PrimaryMode::Uninstall) => {
            if json {
                return Err(CliParseError::new(
                    "'--json' is only valid with '--verify-local'",
                ));
            }
            if reset_cache {
                return Err(CliParseError::new(
                    "'--reset-cache' is only valid with '--verify-local'",
                ));
            }
            Ok(CliAction::Uninstall { quiet })
        }
        Some(PrimaryMode::VerifyLocal) => {
            if quiet {
                return Err(CliParseError::new(
                    "'--quiet' is only valid with '--install' or '--uninstall'",
                ));
            }
            Ok(CliAction::VerifyLocal { json, reset_cache })
        }
        Some(PrimaryMode::Version) => {
            if quiet || json || reset_cache {
                return Err(CliParseError::new(
                    "'--version' cannot be combined with other options",
                ));
            }
            Ok(CliAction::Version)
        }
        Some(PrimaryMode::Help) => {
            if quiet || json || reset_cache {
                return Err(CliParseError::new(
                    "'--help' cannot be combined with other options",
                ));
            }
            Ok(CliAction::Help)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_args_and_macos_psn_launch_gui() {
        let empty: [&str; 0] = [];
        assert_eq!(parse_cli_args(&empty), Ok(CliAction::LaunchGui));
        assert!(!has_cli_invocation_args(&empty));

        let psn = ["-psn_0_123456"];
        assert_eq!(parse_cli_args(&psn), Ok(CliAction::LaunchGui));
        assert!(!has_cli_invocation_args(&psn));

        let multiple_psn = ["-psn_0_1", "-psn_0_2"];
        assert_eq!(parse_cli_args(&multiple_psn), Ok(CliAction::LaunchGui));
        assert!(!has_cli_invocation_args(&multiple_psn));
    }

    #[test]
    fn install_and_uninstall_parse_with_optional_quiet() {
        assert_eq!(
            parse_cli_args(&["--install"]),
            Ok(CliAction::Install { quiet: false })
        );
        assert_eq!(
            parse_cli_args(&["--install", "--quiet"]),
            Ok(CliAction::Install { quiet: true })
        );
        assert_eq!(
            parse_cli_args(&["--quiet", "--install"]),
            Ok(CliAction::Install { quiet: true })
        );

        assert_eq!(
            parse_cli_args(&["--uninstall"]),
            Ok(CliAction::Uninstall { quiet: false })
        );
        assert_eq!(
            parse_cli_args(&["--uninstall", "--quiet"]),
            Ok(CliAction::Uninstall { quiet: true })
        );
        assert_eq!(
            parse_cli_args(&["--quiet", "--uninstall"]),
            Ok(CliAction::Uninstall { quiet: true })
        );
    }

    #[test]
    fn version_and_help_flags_parse_long_and_short_forms() {
        assert_eq!(parse_cli_args(&["--version"]), Ok(CliAction::Version));
        assert_eq!(parse_cli_args(&["-V"]), Ok(CliAction::Version));
        assert_eq!(parse_cli_args(&["--help"]), Ok(CliAction::Help));
        assert_eq!(parse_cli_args(&["-h"]), Ok(CliAction::Help));
        assert_eq!(
            parse_cli_args(&["-psn_0_999", "--version"]),
            Ok(CliAction::Version)
        );
        assert!(has_cli_invocation_args(&["-psn_0_999", "--version"]));
    }

    #[test]
    fn verify_local_preserves_json_and_reset_cache_modifiers() {
        assert_eq!(
            parse_cli_args(&["--verify-local"]),
            Ok(CliAction::VerifyLocal {
                json: false,
                reset_cache: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["--verify-local", "--json"]),
            Ok(CliAction::VerifyLocal {
                json: true,
                reset_cache: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["--verify-local", "--reset-cache"]),
            Ok(CliAction::VerifyLocal {
                json: false,
                reset_cache: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["--reset-cache", "--json", "--verify-local"]),
            Ok(CliAction::VerifyLocal {
                json: true,
                reset_cache: true,
            })
        );
    }

    #[test]
    fn unknown_and_incompatible_flags_return_usage_hint_errors() {
        for invalid in [
            vec!["--unknown-flag"],
            vec!["--foo", "--bar"],
            vec!["--quiet"],
            vec!["--json"],
            vec!["--reset-cache"],
            vec!["--install", "--uninstall"],
            vec!["--install", "--json"],
            vec!["--uninstall", "--reset-cache"],
            vec!["--verify-local", "--quiet"],
            vec!["--version", "--quiet"],
            vec!["--help", "--json"],
            vec!["--version", "--help"],
        ] {
            let err = parse_cli_args(&invalid)
                .expect_err(&format!("expected error for args {invalid:?}"));
            let rendered = err.to_string();
            assert!(
                !err.message().is_empty(),
                "error message must not be empty for {invalid:?}"
            );
            assert!(
                rendered.contains("Usage: token-trace") && rendered.contains("--help"),
                "expected usage hint in error display for {invalid:?}, got:\n{rendered}"
            );
            assert!(has_cli_invocation_args(&invalid));
        }
    }

    #[test]
    fn version_and_help_formatters_match_spec() {
        assert_eq!(
            format_version_line(),
            format!("token-trace {}", env!("CARGO_PKG_VERSION"))
        );

        let help = format_help_text();
        for required_flag in [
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
                help.contains(required_flag),
                "help text missing required flag {required_flag}:\n{help}"
            );
        }
    }
}
