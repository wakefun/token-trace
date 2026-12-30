//! Native OS desktop installation, uninstallation, startup `.old` cleanup,
//! compile-time npm platform package identity, and ephemeral/unwritable path detection.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_DISPLAY_NAME: &str = "Token Trace";
pub const WINDOWS_EXE_NAME: &str = "token-trace.exe";
pub const WINDOWS_SHORTCUT_NAME: &str = "Token Trace.lnk";
pub const MACOS_APP_BUNDLE_NAME: &str = "Token Trace.app";
pub const UNIX_BIN_NAME: &str = "token-trace";
pub const LINUX_DESKTOP_FILE_NAME: &str = "token-trace.desktop";
pub const LINUX_ICON_FILE_NAME: &str = "icon.png";

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Explicit target directories used by all desktop installation and uninstallation operations.
///
/// Intentionally does **not** implement `Default` so callers must explicitly choose between
/// [`InstallPaths::resolve_host`] (production CLI/self-updater) and [`InstallPaths::for_test_root`]
/// (hermetic test sandboxes), preventing automated tests from ever mutating real host directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPaths {
    /// Windows per-user application directory (`%LOCALAPPDATA%\Programs\Token Trace`).
    pub win_install_dir: PathBuf,
    /// Windows Start Menu Programs directory (`FOLDERID_Programs`).
    pub win_start_menu_dir: PathBuf,
    /// Windows Desktop directory (`FOLDERID_Desktop`, honoring OneDrive redirection).
    pub win_desktop_dir: PathBuf,
    /// Scratch/temp directory used for fallback deferred cleanup when self-uninstalling on Windows.
    pub temp_dir: PathBuf,
    /// macOS system Applications directory (`/Applications`).
    pub macos_system_applications_dir: PathBuf,
    /// macOS per-user Applications fallback directory (`~/Applications`).
    pub macos_user_applications_dir: PathBuf,
    /// Linux XDG data home (`$XDG_DATA_HOME` or `~/.local/share`).
    pub linux_xdg_data_dir: PathBuf,
}

impl InstallPaths {
    /// Constructs a completely isolated set of target directories rooted strictly inside `root`.
    ///
    /// Intended for automated unit and integration tests backed by `tempfile::TempDir`.
    pub fn for_test_root(root: &Path) -> Self {
        Self {
            win_install_dir: root
                .join("win")
                .join("localappdata")
                .join("Programs")
                .join(APP_DISPLAY_NAME),
            win_start_menu_dir: root.join("win").join("start-menu").join("Programs"),
            win_desktop_dir: root.join("win").join("desktop"),
            temp_dir: root.join("tmp"),
            macos_system_applications_dir: root.join("macos").join("Applications"),
            macos_user_applications_dir: root.join("macos").join("home").join("Applications"),
            linux_xdg_data_dir: root.join("linux").join("xdg-data"),
        }
    }

    /// Resolves real production host directories for the current operating system.
    pub fn resolve_host() -> Result<Self, String> {
        #[cfg(windows)]
        {
            Self::resolve_host_windows()
        }
        #[cfg(not(windows))]
        {
            Self::resolve_host_unix()
        }
    }

    #[cfg(windows)]
    fn resolve_host_windows() -> Result<Self, String> {
        use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs};

        let local_app_data = non_empty_env_path("LOCALAPPDATA")
            .or_else(|| {
                non_empty_env_path("USERPROFILE").map(|home| home.join("AppData").join("Local"))
            })
            .ok_or_else(|| {
                "unable to resolve %LOCALAPPDATA% or %USERPROFILE% for Windows installation"
                    .to_string()
            })?;

        let win_install_dir = local_app_data.join("Programs").join(APP_DISPLAY_NAME);

        let win_start_menu_dir = resolve_windows_known_folder(&FOLDERID_Programs)
            .or_else(|| {
                non_empty_env_path("APPDATA").map(|roaming| {
                    roaming
                        .join("Microsoft")
                        .join("Windows")
                        .join("Start Menu")
                        .join("Programs")
                })
            })
            .ok_or_else(|| "unable to resolve Windows Start Menu Programs folder".to_string())?;

        let win_desktop_dir = resolve_windows_known_folder(&FOLDERID_Desktop)
            .or_else(|| non_empty_env_path("USERPROFILE").map(|home| home.join("Desktop")))
            .ok_or_else(|| "unable to resolve Windows Desktop folder".to_string())?;

        let home_fallback = non_empty_env_path("USERPROFILE").unwrap_or(local_app_data);

        Ok(Self {
            win_install_dir,
            win_start_menu_dir,
            win_desktop_dir,
            temp_dir: env::temp_dir(),
            macos_system_applications_dir: PathBuf::from("/Applications"),
            macos_user_applications_dir: home_fallback.join("Applications"),
            linux_xdg_data_dir: home_fallback.join(".local").join("share"),
        })
    }

    #[cfg(not(windows))]
    fn resolve_host_unix() -> Result<Self, String> {
        let home = non_empty_env_path("HOME")
            .ok_or_else(|| "unable to resolve $HOME directory".to_string())?;
        let linux_xdg_data_dir = non_empty_env_path("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local").join("share"));

        Ok(Self {
            win_install_dir: home
                .join("AppData")
                .join("Local")
                .join("Programs")
                .join(APP_DISPLAY_NAME),
            win_start_menu_dir: home
                .join("AppData")
                .join("Roaming")
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
            win_desktop_dir: home.join("Desktop"),
            temp_dir: env::temp_dir(),
            macos_system_applications_dir: PathBuf::from("/Applications"),
            macos_user_applications_dir: home.join("Applications"),
            linux_xdg_data_dir,
        })
    }

    /// Canonical Windows installed executable path (`<win_install_dir>\token-trace.exe`).
    pub fn windows_exe_path(&self) -> PathBuf {
        self.win_install_dir.join(WINDOWS_EXE_NAME)
    }

    /// Canonical Windows Start Menu shortcut path (`<win_start_menu_dir>\Token Trace.lnk`).
    pub fn windows_start_menu_shortcut_path(&self) -> PathBuf {
        self.win_start_menu_dir.join(WINDOWS_SHORTCUT_NAME)
    }

    /// Canonical Windows Desktop shortcut path (`<win_desktop_dir>\Token Trace.lnk`).
    pub fn windows_desktop_shortcut_path(&self) -> PathBuf {
        self.win_desktop_dir.join(WINDOWS_SHORTCUT_NAME)
    }

    /// Canonical macOS system application bundle path (`<macos_system_applications_dir>/Token Trace.app`).
    pub fn macos_system_app_path(&self) -> PathBuf {
        self.macos_system_applications_dir
            .join(MACOS_APP_BUNDLE_NAME)
    }

    /// Canonical macOS user fallback application bundle path (`<macos_user_applications_dir>/Token Trace.app`).
    pub fn macos_user_app_path(&self) -> PathBuf {
        self.macos_user_applications_dir.join(MACOS_APP_BUNDLE_NAME)
    }

    /// Returns the executable path inside a macOS `Token Trace.app` bundle.
    pub fn macos_app_executable_path(app_bundle: &Path) -> PathBuf {
        app_bundle
            .join("Contents")
            .join("MacOS")
            .join(UNIX_BIN_NAME)
    }

    /// Canonical Linux application data directory (`<linux_xdg_data_dir>/token-trace`).
    pub fn linux_app_dir(&self) -> PathBuf {
        self.linux_xdg_data_dir.join(UNIX_BIN_NAME)
    }

    /// Canonical Linux installed executable path (`<linux_xdg_data_dir>/token-trace/token-trace`).
    pub fn linux_exe_path(&self) -> PathBuf {
        self.linux_app_dir().join(UNIX_BIN_NAME)
    }

    /// Canonical Linux installed icon path (`<linux_xdg_data_dir>/token-trace/icon.png`).
    pub fn linux_icon_path(&self) -> PathBuf {
        self.linux_app_dir().join(LINUX_ICON_FILE_NAME)
    }

    /// Canonical Linux XDG applications directory (`<linux_xdg_data_dir>/applications`).
    pub fn linux_applications_dir(&self) -> PathBuf {
        self.linux_xdg_data_dir.join("applications")
    }

    /// Canonical Linux desktop entry file (`<linux_xdg_data_dir>/applications/token-trace.desktop`).
    pub fn linux_desktop_entry_path(&self) -> PathBuf {
        self.linux_applications_dir().join(LINUX_DESKTOP_FILE_NAME)
    }

    /// Resolves the canonical installed executable path for the current host OS under `self`.
    pub fn canonical_installed_exe_path(&self) -> PathBuf {
        #[cfg(windows)]
        {
            self.windows_exe_path()
        }
        #[cfg(target_os = "macos")]
        {
            let system_app = self.macos_system_app_path();
            if system_app.exists() {
                return Self::macos_app_executable_path(&system_app);
            }
            let user_app = self.macos_user_app_path();
            if user_app.exists() {
                return Self::macos_app_executable_path(&user_app);
            }
            if probe_directory_writable(&self.macos_system_applications_dir) {
                Self::macos_app_executable_path(&system_app)
            } else {
                Self::macos_app_executable_path(&user_app)
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.linux_exe_path()
        }
    }
}

/// Options controlling desktop installation behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    /// Suppresses CLI stdout summary output when `true`.
    pub quiet: bool,
    /// When `true` (default), macOS installations run `/usr/bin/xattr -cr` and
    /// `/usr/bin/codesign --force --deep --sign -` on the staged bundle. Tests may set this to
    /// `false` exclusively for synthetic non-Mach-O fixture bundles.
    pub run_macos_codesign: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            quiet: false,
            run_macos_codesign: true,
        }
    }
}

impl InstallOptions {
    /// Constructs production options with the requested `quiet` mode.
    pub fn new(quiet: bool) -> Self {
        Self {
            quiet,
            ..Self::default()
        }
    }
}

/// Result of a successful native desktop installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    /// Canonical path to the installed executable ready to be launched directly.
    pub installed_exe: PathBuf,
    /// Path to the installed macOS `.app` bundle, when installed on macOS.
    pub installed_bundle: Option<PathBuf>,
    /// `true` when macOS `/Applications` was not writable and installation fell back to `~/Applications`.
    pub used_user_applications_fallback: bool,
    /// `true` when `source_exe` already resolved to the installed destination (binary copy skipped).
    pub skipped_self_copy: bool,
    /// `true` when an in-use target executable was rotated to `.old` before replacing it.
    pub replaced_locked_target: bool,
    /// Shortcuts, desktop entries, or icons created or refreshed during installation.
    pub created_entries: Vec<PathBuf>,
}

impl InstallOutcome {
    /// Formats the stdout summary line for CLI `--install`, returning `None` when `quiet` is `true`.
    pub fn summary_line(&self, quiet: bool) -> Option<String> {
        if quiet {
            return None;
        }
        let target = self
            .installed_bundle
            .as_deref()
            .unwrap_or(self.installed_exe.as_path());
        let mut lines = Vec::new();
        if self.used_user_applications_fallback {
            lines.push(format!(
                "Installed Token Trace to {} (user fallback: /Applications is not writable)",
                target.display()
            ));
        } else {
            lines.push(format!("Installed Token Trace to {}", target.display()));
        }
        for entry in &self.created_entries {
            lines.push(format!("  - {}", entry.display()));
        }
        Some(lines.join("\n"))
    }
}

/// Result of a native desktop uninstallation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOutcome {
    /// Files, shortcuts, bundles, or directories removed during uninstallation.
    pub removed_paths: Vec<PathBuf>,
    /// Path where a self-locked running executable was moved aside as `.old`, if applicable.
    pub deferred_self_cleanup_path: Option<PathBuf>,
}

impl UninstallOutcome {
    /// Formats the stdout summary line for CLI `--uninstall`, returning `None` when `quiet` is `true`.
    pub fn summary_line(&self, quiet: bool) -> Option<String> {
        if quiet {
            return None;
        }
        if self.removed_paths.is_empty() && self.deferred_self_cleanup_path.is_none() {
            return Some("Token Trace desktop installation was already absent.".to_string());
        }
        let mut lines = vec!["Uninstalled Token Trace desktop integration:".to_string()];
        for path in &self.removed_paths {
            lines.push(format!("  - removed {}", path.display()));
        }
        if let Some(deferred) = &self.deferred_self_cleanup_path {
            lines.push(format!(
                "  - scheduled locked executable cleanup at {}",
                deferred.display()
            ));
        }
        Some(lines.join("\n"))
    }
}

/// Resolves the canonical installed desktop executable path for the current host.
pub fn canonical_installed_desktop_path() -> Result<PathBuf, String> {
    Ok(InstallPaths::resolve_host()?.canonical_installed_exe_path())
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|val| !val.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn resolve_windows_known_folder(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    use windows::core::PWSTR;

    struct CoTaskMemPwstr(PWSTR);

    impl Drop for CoTaskMemPwstr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` using the COM task allocator.
                unsafe {
                    CoTaskMemFree(Some(self.0.0.cast()));
                }
            }
        }
    }

    // SAFETY: `folder_id` is a valid Win32 KNOWNFOLDERID GUID and `None` requests the current user.
    let raw = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }.ok()?;
    let guard = CoTaskMemPwstr(raw);
    if guard.0.is_null() {
        return None;
    }
    // SAFETY: `SHGetKnownFolderPath` returns a null-terminated UTF-16 string valid until `CoTaskMemFree`.
    let wide = unsafe { guard.0.as_wide() };
    if wide.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(wide)))
}

/// Returns the sibling `.old` backup path for an executable (for example,
/// `token-trace.exe` -> `token-trace.exe.old`).
pub fn old_executable_path(exe_path: &Path) -> PathBuf {
    let mut os = OsString::from(exe_path.as_os_str());
    os.push(".old");
    PathBuf::from(os)
}

/// Attempts to silently delete the sibling `<exe_path>.old` residual file, ignoring
/// missing-file, permission, and active file-lock errors.
pub fn cleanup_old_executable_for(exe_path: &Path) {
    let old_path = old_executable_path(exe_path);
    let _ = fs::remove_file(old_path);
}

/// Attempts to silently delete `<current_exe>.old` at process startup.
///
/// Never panics and never reports errors if the file does not exist or is still locked.
pub fn cleanup_current_exe_old() {
    if let Ok(exe_path) = std::env::current_exe() {
        cleanup_old_executable_for(&exe_path);
    }
}

/// Resolves the canonical `@token-trace/<os>-<arch>` npm platform package name for a given
/// Rust target `(OS, ARCH)` pair (matching `std::env::consts::{OS, ARCH}`).
pub fn npm_package_for_target(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("@token-trace/win32-x64"),
        ("windows", "aarch64") => Some("@token-trace/win32-arm64"),
        ("macos", "aarch64") => Some("@token-trace/darwin-arm64"),
        ("macos", "x86_64") => Some("@token-trace/darwin-x64"),
        ("linux", "x86_64") => Some("@token-trace/linux-x64"),
        ("linux", "aarch64") => Some("@token-trace/linux-arm64"),
        _ => None,
    }
}

/// Returns the canonical npm platform package name for the compiled target platform.
pub fn platform_npm_package() -> Option<&'static str> {
    npm_package_for_target(std::env::consts::OS, std::env::consts::ARCH)
}

/// Returns `true` when `path` contains an `_npx` directory component (using either `/` or `\`),
/// indicating execution from an ephemeral `npx` cache directory.
pub fn is_npx_cache_path(path: &Path) -> bool {
    path.to_string_lossy()
        .split(['/', '\\'])
        .any(|segment| segment.eq_ignore_ascii_case("_npx"))
}

/// Probes whether the current user can actually create and remove entries inside `dir`.
///
/// Returns `false` if `dir` does not exist, is not a directory, or rejects entry creation
/// (for example due to filesystem ACLs, read-only mounts, or insufficient permissions).
pub fn probe_directory_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe_dir = dir.join(unique_temp_name(".token-trace-probe"));
    match fs::create_dir(&probe_dir) {
        Ok(()) => fs::remove_dir(&probe_dir).is_ok(),
        Err(_) => false,
    }
}

/// Alias for [`probe_directory_writable`].
pub fn is_directory_writable(dir: &Path) -> bool {
    probe_directory_writable(dir)
}

/// Locates the enclosing `<Name>.app` bundle directory if `exe_path` lives at
/// `<Name>.app/Contents/MacOS/<binary>` and `<Name>.app/Contents/Info.plist` exists.
pub fn find_enclosing_app_bundle(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    let app_name = app_dir.file_name()?.to_str()?;
    if !app_name.ends_with(".app") {
        return None;
    }
    if !contents_dir.join("Info.plist").is_file() {
        return None;
    }
    Some(app_dir.to_path_buf())
}

/// Returns `true` when `exe_path` cannot safely self-update in place and should instead fall
/// back to a native desktop installation (either because it runs from an ephemeral `_npx`
/// cache or because its effective install parent directory is not writable by the current user).
pub fn requires_desktop_install_fallback(exe_path: &Path) -> bool {
    if is_npx_cache_path(exe_path) {
        return true;
    }
    let effective_parent = if let Some(bundle) = find_enclosing_app_bundle(exe_path) {
        bundle.parent().map(Path::to_path_buf)
    } else {
        exe_path.parent().map(Path::to_path_buf)
    };
    match effective_parent {
        Some(parent) => !probe_directory_writable(&parent),
        None => true,
    }
}

/// Alias for [`requires_desktop_install_fallback`].
pub fn is_ephemeral_or_readonly_exe_location(exe_path: &Path) -> bool {
    requires_desktop_install_fallback(exe_path)
}

pub(crate) fn unique_temp_name(prefix: &str) -> String {
    let seq = PROBE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}-{}-{nanos}-{seq}", std::process::id())
}

/// Returns `true` if `a` and `b` resolve to the same existing filesystem path.
pub(crate) fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if !a.exists() || !b.exists() {
        return false;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        if cfg!(windows) {
            return ca
                .to_string_lossy()
                .eq_ignore_ascii_case(&cb.to_string_lossy());
        }
        return ca == cb;
    }
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Installs Token Trace on Windows into `paths.win_install_dir` and creates native Start Menu
/// and Desktop `.lnk` shortcuts via Win32 COM (`IShellLinkW` + `IPersistFile`) without spawning
/// external shell or script interpreters.
#[cfg(windows)]
pub fn install_windows_with_paths(
    source_exe: &Path,
    paths: &InstallPaths,
    _options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    if !source_exe.is_file() {
        return Err(format!(
            "source executable does not exist or is not a file: {}",
            source_exe.display()
        ));
    }

    fs::create_dir_all(&paths.win_install_dir).map_err(|e| {
        format!(
            "failed to create Windows install directory '{}': {e}",
            paths.win_install_dir.display()
        )
    })?;

    let dest_exe = paths.windows_exe_path();
    let (skipped_self_copy, replaced_locked_target) = if paths_refer_to_same_file(
        source_exe, &dest_exe,
    ) {
        (true, false)
    } else {
        let staged = paths
            .win_install_dir
            .join(unique_temp_name("token-trace.exe.tmp"));
        if let Err(err) = fs::copy(source_exe, &staged) {
            let _ = fs::remove_file(&staged);
            return Err(format!(
                "failed to stage executable from '{}' to '{}': {err}",
                source_exe.display(),
                staged.display()
            ));
        }

        let replaced_locked = match fs::rename(&staged, &dest_exe) {
            Ok(()) => false,
            Err(initial_err) => {
                if dest_exe.exists() {
                    let old_path = old_executable_path(&dest_exe);
                    let _ = fs::remove_file(&old_path);
                    if let Err(rotate_err) = fs::rename(&dest_exe, &old_path) {
                        let _ = fs::remove_file(&staged);
                        return Err(format!(
                            "failed to replace '{}' ({initial_err}) and failed to rename locked executable to '{}' ({rotate_err})",
                            dest_exe.display(),
                            old_path.display()
                        ));
                    }
                    if let Err(swap_err) = fs::rename(&staged, &dest_exe) {
                        // Best-effort rollback so the existing executable is not lost.
                        let _ = fs::rename(&old_path, &dest_exe);
                        let _ = fs::remove_file(&staged);
                        return Err(format!(
                            "failed to move staged executable into '{}': {swap_err}",
                            dest_exe.display()
                        ));
                    }
                    true
                } else {
                    let _ = fs::remove_file(&staged);
                    return Err(format!(
                        "failed to move staged executable into '{}': {initial_err}",
                        dest_exe.display()
                    ));
                }
            }
        };
        (false, replaced_locked)
    };

    let start_menu_lnk = paths.windows_start_menu_shortcut_path();
    let desktop_lnk = paths.windows_desktop_shortcut_path();

    create_windows_shortcut(
        &start_menu_lnk,
        &dest_exe,
        &paths.win_install_dir,
        APP_DISPLAY_NAME,
    )?;
    create_windows_shortcut(
        &desktop_lnk,
        &dest_exe,
        &paths.win_install_dir,
        APP_DISPLAY_NAME,
    )?;

    Ok(InstallOutcome {
        installed_exe: dest_exe,
        installed_bundle: None,
        used_user_applications_fallback: false,
        skipped_self_copy,
        replaced_locked_target,
        created_entries: vec![start_menu_lnk, desktop_lnk],
    })
}

/// Removes Windows Start Menu and Desktop shortcuts plus `paths.win_install_dir` idempotently.
///
/// When invoked from the installed `token-trace.exe` itself (or when `token-trace.exe` is locked
/// by a running instance), the locked binary is moved aside with a `.old` suffix rather than
/// failing the uninstall.
#[cfg(windows)]
pub fn uninstall_windows_with_paths(
    current_exe: Option<&Path>,
    paths: &InstallPaths,
) -> Result<UninstallOutcome, String> {
    let mut removed_paths = Vec::new();
    let mut deferred_self_cleanup_path = None;

    for shortcut in [
        paths.windows_start_menu_shortcut_path(),
        paths.windows_desktop_shortcut_path(),
    ] {
        if remove_file_if_exists(&shortcut)? {
            removed_paths.push(shortcut);
        }
    }

    if paths.win_install_dir.exists() {
        let mut retained_locked_inside_install_dir = false;
        let entries = fs::read_dir(&paths.win_install_dir).map_err(|e| {
            format!(
                "failed to read Windows install directory '{}': {e}",
                paths.win_install_dir.display()
            )
        })?;

        for entry_res in entries {
            let entry = entry_res.map_err(|e| {
                format!(
                    "failed to inspect entry inside '{}': {e}",
                    paths.win_install_dir.display()
                )
            })?;
            let entry_path = entry.path();
            if entry_path.is_dir() {
                fs::remove_dir_all(&entry_path).map_err(|e| {
                    format!("failed to remove directory '{}': {e}", entry_path.display())
                })?;
                removed_paths.push(entry_path);
                continue;
            }

            let is_running_self =
                current_exe.is_some_and(|cur| paths_refer_to_same_file(cur, &entry_path));

            if is_running_self {
                // On Windows a running executable cannot be deleted in place; move it aside to
                // `temp_dir` (allowing `win_install_dir` to be removed immediately) or `<exe>.old`.
                if let Some((moved_to, stayed_in_install_dir)) =
                    move_locked_windows_file_aside(&entry_path, paths)
                {
                    deferred_self_cleanup_path = Some(moved_to);
                    retained_locked_inside_install_dir |= stayed_in_install_dir;
                    continue;
                }
            }

            match fs::remove_file(&entry_path) {
                Ok(()) => {
                    removed_paths.push(entry_path);
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    // Target binary is locked (e.g., another Token Trace window is open):
                    // move it aside with a `.old` suffix rather than failing `--uninstall`.
                    if let Some((moved_to, stayed_in_install_dir)) =
                        move_locked_windows_file_aside(&entry_path, paths)
                    {
                        deferred_self_cleanup_path = Some(moved_to);
                        retained_locked_inside_install_dir |= stayed_in_install_dir;
                    } else {
                        return Err(format!(
                            "failed to remove '{}': {err}",
                            entry_path.display()
                        ));
                    }
                }
            }
        }

        if !retained_locked_inside_install_dir {
            match fs::remove_dir(&paths.win_install_dir) {
                Ok(()) => removed_paths.push(paths.win_install_dir.clone()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(format!(
                        "failed to remove Windows install directory '{}': {err}",
                        paths.win_install_dir.display()
                    ));
                }
            }
        }
    }

    Ok(UninstallOutcome {
        removed_paths,
        deferred_self_cleanup_path,
    })
}

#[cfg(windows)]
fn move_locked_windows_file_aside(
    locked_file: &Path,
    paths: &InstallPaths,
) -> Option<(PathBuf, bool)> {
    // Prefer moving to `paths.temp_dir` (same volume on typical Windows hosts) so
    // `paths.win_install_dir` itself can still be cleanly removed immediately.
    if fs::create_dir_all(&paths.temp_dir).is_ok() {
        let temp_old = paths.temp_dir.join(format!(
            "{}.exe.old",
            unique_temp_name("token-trace-uninstalled")
        ));
        if fs::rename(locked_file, &temp_old).is_ok() {
            return Some((temp_old, false));
        }
    }

    // Fallback when temp is on another volume: rename in place to `<file>.old`.
    let sibling_old = old_executable_path(locked_file);
    let _ = fs::remove_file(&sibling_old);
    if fs::rename(locked_file, &sibling_old).is_ok() {
        return Some((sibling_old, true));
    }
    None
}

fn remove_file_if_exists(path: &Path) -> Result<bool, String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("failed to remove '{}': {err}", path.display())),
    }
}

#[cfg(windows)]
struct ComApartmentGuard {
    should_uninitialize: bool,
}

#[cfg(windows)]
impl ComApartmentGuard {
    fn init() -> Result<Self, String> {
        use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

        // SAFETY: Initializes COM STA for the current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninitialize: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninitialize: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: {}", hr.message()))
        }
    }
}

#[cfg(windows)]
impl Drop for ComApartmentGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: Balanced with `CoInitializeEx` returning `S_OK` / `S_FALSE` on this thread.
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
fn create_windows_shortcut(
    shortcut_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    description: &str,
) -> Result<(), String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};

    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create shortcut directory '{}': {e}",
                parent.display()
            )
        })?;
    }

    let _com = ComApartmentGuard::init()?;

    // SAFETY: COM is initialized on the current thread and `ShellLink` implements both
    // `IShellLinkW` and `IPersistFile`.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;

        let target_h = HSTRING::from(target_exe.as_os_str());
        let workdir_h = HSTRING::from(working_dir.as_os_str());
        let desc_h = HSTRING::from(description);
        let lnk_h = HSTRING::from(shortcut_path.as_os_str());

        link.SetPath(&target_h)
            .map_err(|e| format!("IShellLinkW::SetPath failed: {e}"))?;
        link.SetWorkingDirectory(&workdir_h)
            .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;
        link.SetDescription(&desc_h)
            .map_err(|e| format!("IShellLinkW::SetDescription failed: {e}"))?;
        link.SetIconLocation(&target_h, 0)
            .map_err(|e| format!("IShellLinkW::SetIconLocation failed: {e}"))?;

        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
        persist.Save(&lnk_h, true).map_err(|e| {
            format!(
                "IPersistFile::Save('{}') failed: {e}",
                shortcut_path.display()
            )
        })?;
    }

    Ok(())
}

/// Installs the enclosing macOS `Token Trace.app` bundle to `paths.macos_system_applications_dir`
/// when writable, or automatically falls back to `paths.macos_user_applications_dir` (creating it
/// if absent). Omits `._*` AppleDouble sidecar files, preserves permissions and internal symlinks,
/// and invokes `/usr/bin/xattr -cr` plus `/usr/bin/codesign --force --deep --sign -` on macOS hosts.
pub fn install_macos_with_paths(
    source_exe: &Path,
    paths: &InstallPaths,
    options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    let source_bundle = find_enclosing_app_bundle(source_exe).ok_or_else(|| {
        format!(
            "macOS --install must be run from inside a packaged '{MACOS_APP_BUNDLE_NAME}' bundle \
             (<Name>.app/Contents/MacOS/<binary> with Contents/Info.plist); '{}' is not inside an .app bundle",
            source_exe.display()
        )
    })?;

    let (dest_parent, used_user_applications_fallback) =
        if probe_directory_writable(&paths.macos_system_applications_dir) {
            (paths.macos_system_applications_dir.clone(), false)
        } else {
            fs::create_dir_all(&paths.macos_user_applications_dir).map_err(|e| {
                format!(
                    "failed to create macOS user Applications directory '{}': {e}",
                    paths.macos_user_applications_dir.display()
                )
            })?;
            (paths.macos_user_applications_dir.clone(), true)
        };

    let dest_bundle = dest_parent.join(MACOS_APP_BUNDLE_NAME);
    let exe_name = source_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(UNIX_BIN_NAME);
    let installed_exe = dest_bundle.join("Contents").join("MacOS").join(exe_name);

    let skipped_self_copy =
        if dest_bundle.exists() && paths_refer_to_same_file(&source_bundle, &dest_bundle) {
            if options.run_macos_codesign {
                scrub_and_codesign_macos_bundle(&dest_bundle)?;
            }
            true
        } else {
            let staged_bundle = dest_parent.join(unique_temp_name(".Token Trace.app.staging"));
            if let Err(err) = copy_bundle_tree(&source_bundle, &staged_bundle) {
                let _ = fs::remove_dir_all(&staged_bundle);
                return Err(err);
            }

            #[cfg(unix)]
            {
                let staged_exe = staged_bundle.join("Contents").join("MacOS").join(exe_name);
                if staged_exe.is_file() {
                    ensure_unix_executable(&staged_exe)?;
                }
            }

            if options.run_macos_codesign
                && let Err(err) = scrub_and_codesign_macos_bundle(&staged_bundle)
            {
                let _ = fs::remove_dir_all(&staged_bundle);
                return Err(err);
            }

            // Replace any previous bundle safely via backup swap so failures never leave a partial app.
            let backup_bundle = if dest_bundle.exists() {
                let backup = dest_parent.join(unique_temp_name(".Token Trace.app.backup"));
                if let Err(err) = fs::rename(&dest_bundle, &backup) {
                    let _ = fs::remove_dir_all(&staged_bundle);
                    return Err(format!(
                        "failed to move previous bundle '{}' aside: {err}",
                        dest_bundle.display()
                    ));
                }
                Some(backup)
            } else {
                None
            };

            if let Err(err) = fs::rename(&staged_bundle, &dest_bundle) {
                if let Some(backup) = &backup_bundle {
                    let _ = fs::rename(backup, &dest_bundle);
                }
                let _ = fs::remove_dir_all(&staged_bundle);
                return Err(format!(
                    "failed to move staged bundle into '{}': {err}",
                    dest_bundle.display()
                ));
            }

            if let Some(backup) = backup_bundle {
                let _ = fs::remove_dir_all(backup);
            }
            false
        };

    Ok(InstallOutcome {
        installed_exe,
        installed_bundle: Some(dest_bundle.clone()),
        used_user_applications_fallback,
        skipped_self_copy,
        replaced_locked_target: false,
        created_entries: vec![dest_bundle],
    })
}

/// Removes installed macOS `Token Trace.app` bundles from system and/or user Applications
/// directories idempotently.
pub fn uninstall_macos_with_paths(paths: &InstallPaths) -> Result<UninstallOutcome, String> {
    let mut removed_paths = Vec::new();
    let system_app = paths.macos_system_app_path();
    let user_app = paths.macos_user_app_path();

    let mut targets = vec![system_app.clone()];
    if user_app != system_app {
        targets.push(user_app);
    }

    for bundle in targets {
        if remove_dir_all_if_exists(&bundle)? {
            removed_paths.push(bundle);
        }
    }

    Ok(UninstallOutcome {
        removed_paths,
        deferred_self_cleanup_path: None,
    })
}

/// Renders the freedesktop `.desktop` file content for Linux desktop integration.
pub fn render_linux_desktop_entry(exec_path: &Path, icon_path: &Path) -> String {
    let exec_value = format_desktop_exec_path(exec_path);
    let icon_value = icon_path.to_string_lossy();
    format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name={APP_DISPLAY_NAME}\n\
         Comment=Local AI compute telemetry and Token consumption analyzer\n\
         Exec={exec_value}\n\
         Icon={icon_value}\n\
         Terminal=false\n\
         Categories=Development;Utility;\n\
         StartupWMClass=token-trace\n"
    )
}

/// Installs Token Trace (`0755`), embedded `icon.png`, and `applications/token-trace.desktop`
/// under `paths.linux_xdg_data_dir` using atomic sibling temporary-file renames.
pub fn install_linux_with_paths(
    source_exe: &Path,
    paths: &InstallPaths,
    _options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    if !source_exe.is_file() {
        return Err(format!(
            "source executable does not exist or is not a file: {}",
            source_exe.display()
        ));
    }

    let app_dir = paths.linux_app_dir();
    let applications_dir = paths.linux_applications_dir();
    fs::create_dir_all(&app_dir).map_err(|e| {
        format!(
            "failed to create Linux application directory '{}': {e}",
            app_dir.display()
        )
    })?;
    fs::create_dir_all(&applications_dir).map_err(|e| {
        format!(
            "failed to create Linux desktop applications directory '{}': {e}",
            applications_dir.display()
        )
    })?;

    let dest_exe = paths.linux_exe_path();
    let skipped_self_copy = if paths_refer_to_same_file(source_exe, &dest_exe) {
        #[cfg(unix)]
        ensure_unix_executable(&dest_exe)?;
        true
    } else {
        let staged_exe = app_dir.join(unique_temp_name(".token-trace.tmp"));
        if let Err(err) = fs::copy(source_exe, &staged_exe) {
            let _ = fs::remove_file(&staged_exe);
            return Err(format!(
                "failed to stage Linux executable from '{}' to '{}': {err}",
                source_exe.display(),
                staged_exe.display()
            ));
        }
        #[cfg(unix)]
        if let Err(err) = set_unix_mode(&staged_exe, 0o755) {
            let _ = fs::remove_file(&staged_exe);
            return Err(err);
        }
        if let Err(err) = fs::rename(&staged_exe, &dest_exe) {
            let _ = fs::remove_file(&staged_exe);
            return Err(format!(
                "failed to install Linux executable to '{}': {err}",
                dest_exe.display()
            ));
        }
        false
    };

    let icon_path = paths.linux_icon_path();
    write_file_atomically(&icon_path, crate::icon::icon_png_bytes(), 0o644)?;

    let desktop_path = paths.linux_desktop_entry_path();
    let desktop_content = render_linux_desktop_entry(&dest_exe, &icon_path);
    write_file_atomically(&desktop_path, desktop_content.as_bytes(), 0o644)?;

    Ok(InstallOutcome {
        installed_exe: dest_exe,
        installed_bundle: None,
        used_user_applications_fallback: false,
        skipped_self_copy,
        replaced_locked_target: false,
        created_entries: vec![icon_path, desktop_path],
    })
}

/// Removes the Linux `.desktop` entry and XDG application directory under `paths.linux_xdg_data_dir`
/// idempotently.
pub fn uninstall_linux_with_paths(paths: &InstallPaths) -> Result<UninstallOutcome, String> {
    let mut removed_paths = Vec::new();
    let desktop_entry = paths.linux_desktop_entry_path();
    if remove_file_if_exists(&desktop_entry)? {
        removed_paths.push(desktop_entry);
    }
    let app_dir = paths.linux_app_dir();
    if remove_dir_all_if_exists(&app_dir)? {
        removed_paths.push(app_dir);
    }
    Ok(UninstallOutcome {
        removed_paths,
        deferred_self_cleanup_path: None,
    })
}

/// Installs Token Trace from `source_exe` into the explicit target directories in `paths` for
/// the current host operating system.
pub fn install_with_paths(
    source_exe: &Path,
    paths: &InstallPaths,
    options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    #[cfg(windows)]
    {
        install_windows_with_paths(source_exe, paths, options)
    }
    #[cfg(target_os = "macos")]
    {
        install_macos_with_paths(source_exe, paths, options)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        install_linux_with_paths(source_exe, paths, options)
    }
}

/// Removes installed Token Trace desktop artifacts under the explicit target directories in
/// `paths` for the current host operating system.
pub fn uninstall_with_paths(
    current_exe: Option<&Path>,
    paths: &InstallPaths,
) -> Result<UninstallOutcome, String> {
    #[cfg(windows)]
    {
        uninstall_windows_with_paths(current_exe, paths)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = current_exe;
        uninstall_macos_with_paths(paths)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = current_exe;
        uninstall_linux_with_paths(paths)
    }
}

/// Production entrypoint: installs Token Trace from `source_exe` into the real host OS directories.
pub fn install_desktop_app(
    source_exe: &Path,
    options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    let paths = InstallPaths::resolve_host()?;
    install_with_paths(source_exe, &paths, options)
}

/// Production entrypoint: removes installed Token Trace desktop integration from the real host OS.
pub fn uninstall_desktop_app(current_exe: Option<&Path>) -> Result<UninstallOutcome, String> {
    let paths = InstallPaths::resolve_host()?;
    uninstall_with_paths(current_exe, &paths)
}

fn format_desktop_exec_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let needs_quoting = raw.is_empty()
        || raw.chars().any(|ch| {
            matches!(
                ch,
                ' ' | '\t'
                    | '\n'
                    | '"'
                    | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
                    | '%'
            )
        });
    if !needs_quoting {
        return raw.into_owned();
    }

    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn write_file_atomically(dest: &Path, content: &[u8], unix_mode: u32) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("cannot determine parent directory for '{}'", dest.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create directory '{}': {e}", parent.display()))?;
    let staged = parent.join(unique_temp_name(".token-trace-stage"));
    if let Err(err) = fs::write(&staged, content) {
        let _ = fs::remove_file(&staged);
        return Err(format!(
            "failed to write temporary file '{}': {err}",
            staged.display()
        ));
    }
    #[cfg(unix)]
    if let Err(err) = set_unix_mode(&staged, unix_mode) {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    #[cfg(not(unix))]
    let _ = unix_mode;

    if let Err(err) = fs::rename(&staged, dest) {
        let _ = fs::remove_file(&staged);
        return Err(format!(
            "failed to atomically replace '{}': {err}",
            dest.display()
        ));
    }
    Ok(())
}

fn remove_dir_all_if_exists(path: &Path) -> Result<bool, String> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!(
            "failed to remove directory '{}': {err}",
            path.display()
        )),
    }
}

fn is_appledouble_name(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with("._")
}

pub(crate) fn copy_bundle_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| {
        format!(
            "failed to create bundle staging directory '{}': {e}",
            dst.display()
        )
    })?;

    let entries = fs::read_dir(src)
        .map_err(|e| format!("failed to read bundle directory '{}': {e}", src.display()))?;

    for entry_res in entries {
        let entry = entry_res.map_err(|e| {
            format!(
                "failed to iterate bundle directory '{}': {e}",
                src.display()
            )
        })?;
        let name = entry.file_name();
        if is_appledouble_name(&name) {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        let meta = fs::symlink_metadata(&src_path)
            .map_err(|e| format!("failed to read metadata for '{}': {e}", src_path.display()))?;
        let file_type = meta.file_type();

        if file_type.is_symlink() {
            copy_symlink(&src_path, &dst_path)?;
        } else if file_type.is_dir() {
            copy_bundle_tree(&src_path, &dst_path)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                set_unix_mode(&dst_path, meta.permissions().mode())?;
            }
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "failed to copy bundle file '{}' to '{}': {e}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                set_unix_mode(&dst_path, meta.permissions().mode())?;
            }
        }
    }

    Ok(())
}

fn copy_symlink(src: &Path, dst: &Path) -> Result<(), String> {
    let target = fs::read_link(src)
        .map_err(|e| format!("failed to read symlink '{}': {e}", src.display()))?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&target, dst).map_err(|e| {
            format!(
                "failed to recreate symlink '{}' -> '{}': {e}",
                dst.display(),
                target.display()
            )
        })
    }
    #[cfg(windows)]
    {
        // On non-developer Windows hosts, symlink creation may require SeCreateSymbolicLinkPrivilege;
        // try native symlink first and fall back to copying target content if privileged symlinks are denied.
        let link_res = if src.is_dir() {
            std::os::windows::fs::symlink_dir(&target, dst)
        } else {
            std::os::windows::fs::symlink_file(&target, dst)
        };
        if link_res.is_ok() {
            return Ok(());
        }
        if src.is_dir() {
            copy_bundle_tree(src, dst)
        } else {
            fs::copy(src, dst).map(|_| ()).map_err(|e| {
                format!(
                    "failed to copy symlink target '{}' to '{}': {e}",
                    src.display(),
                    dst.display()
                )
            })
        }
    }
}

#[cfg(unix)]
pub(crate) fn set_unix_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|e| format!("failed to set mode {:o} on '{}': {e}", mode, path.display()))
}

#[cfg(unix)]
fn ensure_unix_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let current_mode = fs::metadata(path)
        .map_err(|e| format!("failed to stat '{}': {e}", path.display()))?
        .permissions()
        .mode();
    let desired = current_mode | 0o755;
    set_unix_mode(path, desired)
}

#[cfg(target_os = "macos")]
pub(crate) fn scrub_and_codesign_macos_bundle(bundle_path: &Path) -> Result<(), String> {
    use std::process::Command;

    let xattr = Command::new("/usr/bin/xattr")
        .arg("-cr")
        .arg(bundle_path)
        .output()
        .map_err(|e| format!("failed to execute /usr/bin/xattr: {e}"))?;
    if !xattr.status.success() {
        let stderr = String::from_utf8_lossy(&xattr.stderr);
        return Err(format!(
            "/usr/bin/xattr -cr '{}' failed (status {}): {}",
            bundle_path.display(),
            xattr.status,
            stderr.trim()
        ));
    }

    let codesign = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(bundle_path)
        .output()
        .map_err(|e| format!("failed to execute /usr/bin/codesign: {e}"))?;
    if !codesign.status.success() {
        let stderr = String::from_utf8_lossy(&codesign.stderr);
        return Err(format!(
            "/usr/bin/codesign --force --deep --sign - '{}' failed (status {}): {}",
            bundle_path.display(),
            codesign.status,
            stderr.trim()
        ));
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn scrub_and_codesign_macos_bundle(_bundle_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn old_executable_path_appends_dot_old_suffix() {
        assert_eq!(
            old_executable_path(Path::new("C:\\Apps\\Token Trace\\token-trace.exe")),
            PathBuf::from("C:\\Apps\\Token Trace\\token-trace.exe.old")
        );
        assert_eq!(
            old_executable_path(Path::new("/usr/local/bin/token-trace")),
            PathBuf::from("/usr/local/bin/token-trace.old")
        );
    }

    #[test]
    fn cleanup_old_executable_deletes_stale_file_and_ignores_missing_or_locked() {
        let dir = TempDir::new().expect("temp dir");
        let exe = dir.path().join("token-trace.exe");
        let old = old_executable_path(&exe);

        // Missing `.old` must succeed silently.
        cleanup_old_executable_for(&exe);
        assert!(!old.exists());

        // Existing `.old` must be removed cleanly.
        fs::write(&exe, b"current").expect("write exe");
        fs::write(&old, b"stale").expect("write old");
        assert!(old.exists());
        cleanup_old_executable_for(&exe);
        assert!(!old.exists());
        assert!(exe.exists(), "current executable must remain untouched");

        // Non-empty directory masquerading as `.old` (triggers remove_file error on all OSes)
        // must be ignored without panicking.
        fs::create_dir(&old).expect("create blocking dir");
        fs::write(old.join("lock"), b"busy").expect("write inner file");
        cleanup_old_executable_for(&exe);
        assert!(old.exists(), "non-removable entry is safely ignored");
    }

    #[test]
    fn npm_package_for_target_covers_all_six_platforms() {
        assert_eq!(
            npm_package_for_target("windows", "x86_64"),
            Some("@token-trace/win32-x64")
        );
        assert_eq!(
            npm_package_for_target("windows", "aarch64"),
            Some("@token-trace/win32-arm64")
        );
        assert_eq!(
            npm_package_for_target("macos", "aarch64"),
            Some("@token-trace/darwin-arm64")
        );
        assert_eq!(
            npm_package_for_target("macos", "x86_64"),
            Some("@token-trace/darwin-x64")
        );
        assert_eq!(
            npm_package_for_target("linux", "x86_64"),
            Some("@token-trace/linux-x64")
        );
        assert_eq!(
            npm_package_for_target("linux", "aarch64"),
            Some("@token-trace/linux-arm64")
        );
        assert_eq!(npm_package_for_target("freebsd", "x86_64"), None);
        assert_eq!(npm_package_for_target("linux", "riscv64"), None);

        // On any supported CI/dev host, `platform_npm_package()` resolves to `Some(...)`.
        if matches!(
            (std::env::consts::OS, std::env::consts::ARCH),
            ("windows" | "macos" | "linux", "x86_64" | "aarch64")
        ) {
            assert!(platform_npm_package().is_some());
        }
    }

    #[test]
    fn is_npx_cache_path_matches_unix_and_windows_separators_only_on_segment() {
        assert!(is_npx_cache_path(Path::new(
            "/Users/alice/.npm/_npx/abcdef1234/node_modules/@token-trace/darwin-arm64/Token Trace.app/Contents/MacOS/token-trace"
        )));
        assert!(is_npx_cache_path(Path::new(
            r"C:\Users\alice\AppData\Local\npm-cache\_npx\abcdef1234\node_modules\@token-trace\win32-x64\bin\token-trace.exe"
        )));
        assert!(is_npx_cache_path(Path::new(
            r"C:\Users\alice\AppData\Local\npm-cache\_NPX\hash\token-trace.exe"
        )));

        assert!(!is_npx_cache_path(Path::new(
            r"C:\Users\alice\AppData\Local\Programs\Token Trace\token-trace.exe"
        )));
        assert!(!is_npx_cache_path(Path::new(
            "/home/alice/.local/share/token-trace/token-trace"
        )));
        assert!(!is_npx_cache_path(Path::new(
            "/tmp/my_npx_cache/token-trace"
        )));
    }

    #[test]
    fn probe_directory_writable_and_fallback_detection_work_in_temp_dir() {
        let temp = TempDir::new().expect("temp dir");
        assert!(probe_directory_writable(temp.path()));
        assert!(is_directory_writable(temp.path()));

        // Writable user directory -> no fallback required.
        let installed_exe = temp.path().join("token-trace.exe");
        fs::write(&installed_exe, b"bin").expect("write exe");
        assert!(!requires_desktop_install_fallback(&installed_exe));
        assert!(!is_ephemeral_or_readonly_exe_location(&installed_exe));

        // Ephemeral `_npx` cache inside a writable directory -> fallback required!
        let npx_dir = temp.path().join("_npx").join("deadbeef");
        fs::create_dir_all(&npx_dir).expect("create npx dir");
        let npx_exe = npx_dir.join("token-trace.exe");
        fs::write(&npx_exe, b"bin").expect("write npx exe");
        assert!(requires_desktop_install_fallback(&npx_exe));

        // Nonexistent or non-directory parent -> unwritable -> fallback required!
        let missing_dir = temp.path().join("does-not-exist");
        assert!(!probe_directory_writable(&missing_dir));
        assert!(requires_desktop_install_fallback(
            &missing_dir.join("token-trace.exe")
        ));

        let blocking_file = temp.path().join("not-a-dir");
        fs::write(&blocking_file, b"file").expect("write blocking file");
        assert!(!probe_directory_writable(&blocking_file));
        assert!(requires_desktop_install_fallback(
            &blocking_file.join("token-trace.exe")
        ));

        // Also test POSIX chmod 0o555 on Unix (skipped when running as root).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro_dir = temp.path().join("readonly-dir");
            fs::create_dir(&ro_dir).expect("create ro dir");
            let ro_exe = ro_dir.join("token-trace");
            fs::write(&ro_exe, b"bin").expect("write ro exe");
            fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
            // On non-root Unix accounts, probing must fail and flag fallback.
            let can_write_as_current_user = probe_directory_writable(&ro_dir);
            if !can_write_as_current_user {
                assert!(requires_desktop_install_fallback(&ro_exe));
            }
            // Restore write permission so TempDir cleanup succeeds cleanly.
            let _ = fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o755));
        }

        // Verify macOS bundle parent is probed rather than `Contents/MacOS`.
        let bundle_root = temp.path().join("apps");
        let macos_dir = bundle_root
            .join("Token Trace.app")
            .join("Contents")
            .join("MacOS");
        fs::create_dir_all(&macos_dir).expect("create app bundle");
        fs::write(
            bundle_root
                .join("Token Trace.app")
                .join("Contents")
                .join("Info.plist"),
            b"<plist/>",
        )
        .expect("write plist");
        let bundled_exe = macos_dir.join("token-trace");
        fs::write(&bundled_exe, b"bin").expect("write bundled exe");
        assert_eq!(
            find_enclosing_app_bundle(&bundled_exe),
            Some(bundle_root.join("Token Trace.app"))
        );
        assert!(!requires_desktop_install_fallback(&bundled_exe));
    }

    #[test]
    fn install_paths_for_test_root_confines_all_destinations_inside_temp_dir() {
        let temp = TempDir::new().expect("temp dir");
        let root = temp.path();
        let paths = InstallPaths::for_test_root(root);

        let all_paths = [
            paths.win_install_dir.clone(),
            paths.win_start_menu_dir.clone(),
            paths.win_desktop_dir.clone(),
            paths.temp_dir.clone(),
            paths.macos_system_applications_dir.clone(),
            paths.macos_user_applications_dir.clone(),
            paths.linux_xdg_data_dir.clone(),
            paths.windows_exe_path(),
            paths.windows_start_menu_shortcut_path(),
            paths.windows_desktop_shortcut_path(),
            paths.macos_system_app_path(),
            paths.macos_user_app_path(),
            InstallPaths::macos_app_executable_path(&paths.macos_system_app_path()),
            InstallPaths::macos_app_executable_path(&paths.macos_user_app_path()),
            paths.linux_app_dir(),
            paths.linux_exe_path(),
            paths.linux_icon_path(),
            paths.linux_applications_dir(),
            paths.linux_desktop_entry_path(),
            paths.canonical_installed_exe_path(),
        ];

        for candidate in &all_paths {
            assert!(
                candidate.starts_with(root),
                "expected {} to be strictly inside test root {}",
                candidate.display(),
                root.display()
            );
        }

        // Verify quiet summary suppression vs non-quiet summary output.
        let outcome = InstallOutcome {
            installed_exe: paths.windows_exe_path(),
            installed_bundle: None,
            used_user_applications_fallback: false,
            skipped_self_copy: false,
            replaced_locked_target: false,
            created_entries: vec![
                paths.windows_start_menu_shortcut_path(),
                paths.windows_desktop_shortcut_path(),
            ],
        };
        assert_eq!(outcome.summary_line(true), None);
        let summary = outcome.summary_line(false).expect("non-quiet summary");
        assert!(summary.contains("Installed Token Trace"));
        assert!(summary.contains("Token Trace.lnk"));

        let empty_uninstall = UninstallOutcome {
            removed_paths: Vec::new(),
            deferred_self_cleanup_path: None,
        };
        assert_eq!(empty_uninstall.summary_line(true), None);
        assert!(
            empty_uninstall
                .summary_line(false)
                .expect("non-quiet summary")
                .contains("already absent")
        );
    }

    #[test]
    fn resolve_host_returns_valid_non_empty_paths_without_mutating_filesystem() {
        let paths = InstallPaths::resolve_host().expect("resolve_host should succeed on host");
        assert!(!paths.win_install_dir.as_os_str().is_empty());
        assert!(!paths.win_start_menu_dir.as_os_str().is_empty());
        assert!(!paths.win_desktop_dir.as_os_str().is_empty());
        assert!(paths.windows_exe_path().ends_with("token-trace.exe"));
        assert!(
            paths
                .windows_start_menu_shortcut_path()
                .ends_with("Token Trace.lnk")
        );
        assert!(
            paths
                .windows_desktop_shortcut_path()
                .ends_with("Token Trace.lnk")
        );
    }

    #[cfg(windows)]
    #[derive(Debug)]
    struct ShortcutDetails {
        target: PathBuf,
        working_dir: PathBuf,
        description: String,
        icon_path: PathBuf,
        icon_index: i32,
    }

    #[cfg(windows)]
    fn read_windows_shortcut(shortcut_path: &Path) -> Result<ShortcutDetails, String> {
        use std::os::windows::ffi::OsStringExt;
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
        use windows::core::{HSTRING, Interface};

        fn decode_utf16_z(buf: &[u16]) -> OsString {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            OsString::from_wide(&buf[..len])
        }

        let _com = ComApartmentGuard::init()?;
        // SAFETY: COM is initialized and buffers are zero-initialized UTF-16 slices.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            let persist: IPersistFile = link
                .cast()
                .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
            let lnk_h = HSTRING::from(shortcut_path.as_os_str());
            persist
                .Load(&lnk_h, STGM(0))
                .map_err(|e| format!("IPersistFile::Load failed: {e}"))?;

            let mut target_buf = [0u16; 1024];
            link.GetPath(&mut target_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .map_err(|e| format!("IShellLinkW::GetPath failed: {e}"))?;

            let mut workdir_buf = [0u16; 1024];
            link.GetWorkingDirectory(&mut workdir_buf)
                .map_err(|e| format!("IShellLinkW::GetWorkingDirectory failed: {e}"))?;

            let mut desc_buf = [0u16; 512];
            link.GetDescription(&mut desc_buf)
                .map_err(|e| format!("IShellLinkW::GetDescription failed: {e}"))?;

            let mut icon_buf = [0u16; 1024];
            let mut icon_index = 0i32;
            link.GetIconLocation(&mut icon_buf, &mut icon_index)
                .map_err(|e| format!("IShellLinkW::GetIconLocation failed: {e}"))?;

            Ok(ShortcutDetails {
                target: PathBuf::from(decode_utf16_z(&target_buf)),
                working_dir: PathBuf::from(decode_utf16_z(&workdir_buf)),
                description: decode_utf16_z(&desc_buf).to_string_lossy().into_owned(),
                icon_path: PathBuf::from(decode_utf16_z(&icon_buf)),
                icon_index,
            })
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_install_creates_binary_and_com_shortcuts_and_uninstalls_idempotently() {
        let temp = TempDir::new().expect("temp dir");
        let paths = InstallPaths::for_test_root(temp.path());

        let staging_dir = temp.path().join("staging");
        fs::create_dir_all(&staging_dir).expect("create staging");
        let source_exe = staging_dir.join("token-trace.exe");
        fs::write(&source_exe, b"MZ-v1-binary-payload").expect("write source exe");

        // Fresh install (non-quiet)
        let outcome = install_windows_with_paths(&source_exe, &paths, &InstallOptions::new(false))
            .expect("fresh windows install");
        assert_eq!(outcome.installed_exe, paths.windows_exe_path());
        assert!(!outcome.skipped_self_copy);
        assert!(!outcome.replaced_locked_target);
        assert_eq!(
            fs::read(&outcome.installed_exe).expect("read installed"),
            b"MZ-v1-binary-payload"
        );
        assert!(outcome.summary_line(false).is_some());
        assert_eq!(outcome.summary_line(true), None);

        // Verify both Start Menu and Desktop `.lnk` shortcuts via Win32 COM IPersistFile::Load + IShellLinkW::GetPath.
        let expected_target = paths.windows_exe_path();
        for lnk in [
            paths.windows_start_menu_shortcut_path(),
            paths.windows_desktop_shortcut_path(),
        ] {
            assert!(lnk.is_file(), "expected shortcut at {}", lnk.display());
            let details = read_windows_shortcut(&lnk).expect("read COM shortcut");
            assert!(
                paths_refer_to_same_file(&details.target, &expected_target),
                "shortcut target mismatch: got {}, expected {}",
                details.target.display(),
                expected_target.display()
            );
            assert!(
                details
                    .working_dir
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&paths.win_install_dir.to_string_lossy()),
                "working dir mismatch: got {}, expected {}",
                details.working_dir.display(),
                paths.win_install_dir.display()
            );
            assert_eq!(details.description, APP_DISPLAY_NAME);
            assert!(
                paths_refer_to_same_file(&details.icon_path, &expected_target),
                "icon path mismatch: got {}",
                details.icon_path.display()
            );
            assert_eq!(details.icon_index, 0);
        }

        // Self-install from the already-installed executable must be a no-op copy that refreshes shortcuts.
        fs::remove_file(paths.windows_desktop_shortcut_path()).expect("remove desktop shortcut");
        let self_outcome =
            install_windows_with_paths(&expected_target, &paths, &InstallOptions::new(true))
                .expect("self-install should succeed");
        assert!(self_outcome.skipped_self_copy);
        assert!(!self_outcome.replaced_locked_target);
        assert_eq!(self_outcome.summary_line(true), None);
        assert_eq!(
            fs::read(&expected_target).expect("installed exe untouched"),
            b"MZ-v1-binary-payload"
        );
        assert!(
            paths.windows_desktop_shortcut_path().is_file(),
            "self-install must recreate missing shortcut"
        );

        // Uninstall cleanly removes shortcuts and install dir.
        let uninstall1 =
            uninstall_windows_with_paths(None, &paths).expect("first uninstall should succeed");
        assert!(!paths.windows_start_menu_shortcut_path().exists());
        assert!(!paths.windows_desktop_shortcut_path().exists());
        assert!(!paths.win_install_dir.exists());
        assert!(!uninstall1.removed_paths.is_empty());
        assert_eq!(uninstall1.deferred_self_cleanup_path, None);

        // Second uninstall on already-clean sandbox succeeds idempotently.
        let uninstall2 = uninstall_windows_with_paths(None, &paths)
            .expect("second uninstall must be idempotent");
        assert!(uninstall2.removed_paths.is_empty());
        assert_eq!(uninstall2.deferred_self_cleanup_path, None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_install_rotates_locked_target_to_old_and_handles_locked_self_uninstall() {
        let temp = TempDir::new().expect("temp dir");
        let paths = InstallPaths::for_test_root(temp.path());

        let staging_dir = temp.path().join("staging");
        fs::create_dir_all(&staging_dir).expect("create staging");
        let v1_exe = staging_dir.join("v1.exe");
        let v2_exe = staging_dir.join("v2.exe");
        fs::write(&v1_exe, b"MZ-v1-locked").expect("write v1");
        fs::write(&v2_exe, b"MZ-v2-upgraded").expect("write v2");

        install_windows_with_paths(&v1_exe, &paths, &InstallOptions::new(true))
            .expect("initial install");

        let installed = paths.windows_exe_path();
        // Setting `readonly` on NTFS blocks `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` overwrite
        // (returning `ERROR_ACCESS_DENIED`, identical to a mapped running image) while allowing
        // renaming the target to `token-trace.exe.old`.
        let mut perms = fs::metadata(&installed).expect("meta").permissions();
        perms.set_readonly(true);
        fs::set_permissions(&installed, perms).expect("set readonly");

        let upgrade = install_windows_with_paths(&v2_exe, &paths, &InstallOptions::new(true))
            .expect("upgrade over locked target must succeed via .exe.old rotation");
        assert!(upgrade.replaced_locked_target);
        assert!(!upgrade.skipped_self_copy);
        assert_eq!(
            fs::read(&installed).expect("read upgraded exe"),
            b"MZ-v2-upgraded"
        );
        let old_exe = old_executable_path(&installed);
        assert!(old_exe.is_file(), "expected rotated .exe.old backup");
        assert_eq!(fs::read(&old_exe).expect("read old exe"), b"MZ-v1-locked");

        // Clear readonly on the old backup (Windows-only test) so cleanup_old_executable_for can remove it.
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut old_perms = fs::metadata(&old_exe).expect("old meta").permissions();
            old_perms.set_readonly(false);
            fs::set_permissions(&old_exe, old_perms).expect("clear readonly on old");
        }
        cleanup_old_executable_for(&installed);
        assert!(!old_exe.exists());

        // Now simulate in-place self-uninstall invoked from the installed executable itself:
        // shortcuts and install directory are removed while the self executable is moved aside as `.old`.
        let uninstall = uninstall_windows_with_paths(Some(&installed), &paths)
            .expect("self-uninstall of running executable must succeed via move-aside");
        assert!(!paths.windows_start_menu_shortcut_path().exists());
        assert!(!paths.windows_desktop_shortcut_path().exists());
        assert!(
            !paths.win_install_dir.exists(),
            "install dir should be removed when self exe moves to same-volume temp_dir"
        );
        let deferred = uninstall
            .deferred_self_cleanup_path
            .expect("expected deferred .old path");
        assert!(deferred.is_file());
        assert!(deferred.starts_with(&paths.temp_dir));
        assert!(deferred.to_string_lossy().ends_with(".old"));

        // Also test cross-volume fallback (when temp_dir cannot be created) -> renames in place to `.old`.
        install_windows_with_paths(&v2_exe, &paths, &InstallOptions::new(true))
            .expect("reinstall for sibling fallback test");
        let blocking_temp = temp.path().join("blocked-temp-file");
        fs::write(&blocking_temp, b"not-a-dir").expect("write blocking temp");
        let mut fallback_paths = paths.clone();
        fallback_paths.temp_dir = blocking_temp;
        let installed2 = fallback_paths.windows_exe_path();
        let uninstall2 = uninstall_windows_with_paths(Some(&installed2), &fallback_paths)
            .expect("in-place sibling .old fallback should succeed");
        let sibling_old = uninstall2
            .deferred_self_cleanup_path
            .expect("expected sibling .old path");
        assert_eq!(sibling_old, old_executable_path(&installed2));
        assert!(sibling_old.is_file());
    }

    fn create_synthetic_macos_bundle(parent: &Path, payload: &[u8]) -> (PathBuf, PathBuf) {
        let bundle = parent.join(MACOS_APP_BUNDLE_NAME);
        let contents = bundle.join("Contents");
        let macos = contents.join("MacOS");
        let resources = contents.join("Resources");
        fs::create_dir_all(&macos).expect("create MacOS dir");
        fs::create_dir_all(&resources).expect("create Resources dir");
        fs::write(
            contents.join("Info.plist"),
            b"<?xml version=\"1.0\"?><plist><dict><key>CFBundleName</key><string>Token Trace</string></dict></plist>",
        )
        .expect("write Info.plist");
        fs::write(contents.join("._Info.plist"), b"appledouble-junk").expect("write ._Info.plist");
        let exe = macos.join(UNIX_BIN_NAME);
        fs::write(&exe, payload).expect("write macos exe");
        fs::write(macos.join("._token-trace"), b"appledouble-bin").expect("write ._token-trace");
        fs::write(resources.join("AppIcon.icns"), b"icns-bytes").expect("write icns");
        fs::write(resources.join("._AppIcon.icns"), b"appledouble-icon")
            .expect("write ._AppIcon.icns");
        (bundle, exe)
    }

    #[test]
    fn macos_install_omits_appledouble_falls_back_when_system_unwritable_and_uninstalls_idempotently()
     {
        let temp = TempDir::new().expect("temp dir");
        let paths = InstallPaths::for_test_root(temp.path());
        fs::create_dir_all(&paths.macos_system_applications_dir)
            .expect("create writable system apps dir");

        let staging = temp.path().join("macos-staging");
        let (_src_bundle, src_exe) = create_synthetic_macos_bundle(&staging, b"macho-v1");

        // Synthetic non-Mach-O fixture disables `/usr/bin/codesign` while still exercising full
        // bundle discovery, probe, clean copy, swap, and uninstall logic.
        let opts = InstallOptions {
            quiet: false,
            run_macos_codesign: false,
        };

        // 1. Writable system Applications -> installs to system `/Applications/Token Trace.app`.
        let sys_out = install_macos_with_paths(&src_exe, &paths, &opts)
            .expect("install to writable system apps");
        assert!(!sys_out.used_user_applications_fallback);
        assert!(!sys_out.skipped_self_copy);
        let expected_sys_bundle = paths.macos_system_app_path();
        assert_eq!(sys_out.installed_bundle, Some(expected_sys_bundle.clone()));
        assert_eq!(
            sys_out.installed_exe,
            InstallPaths::macos_app_executable_path(&expected_sys_bundle)
        );
        assert_eq!(
            fs::read(&sys_out.installed_exe).expect("read installed macos exe"),
            b"macho-v1"
        );
        assert!(
            expected_sys_bundle
                .join("Contents")
                .join("Info.plist")
                .is_file()
        );
        assert!(
            expected_sys_bundle
                .join("Contents")
                .join("Resources")
                .join("AppIcon.icns")
                .is_file()
        );
        // Zero `._*` AppleDouble files copied!
        assert!(
            !expected_sys_bundle
                .join("Contents")
                .join("._Info.plist")
                .exists()
        );
        assert!(
            !expected_sys_bundle
                .join("Contents")
                .join("MacOS")
                .join("._token-trace")
                .exists()
        );
        assert!(
            !expected_sys_bundle
                .join("Contents")
                .join("Resources")
                .join("._AppIcon.icns")
                .exists()
        );

        // 2. Self-install from already-installed bundle skips copy cleanly.
        let self_out = install_macos_with_paths(&sys_out.installed_exe, &paths, &opts)
            .expect("self-install macos bundle");
        assert!(self_out.skipped_self_copy);
        assert_eq!(self_out.installed_bundle, Some(expected_sys_bundle.clone()));

        // 3. Unbundled raw executable is rejected with clear actionable error.
        let raw_bin = temp.path().join("raw-token-trace");
        fs::write(&raw_bin, b"raw").expect("write raw bin");
        let err = install_macos_with_paths(&raw_bin, &paths, &opts)
            .expect_err("unbundled binary must fail macos install");
        assert!(err.contains("Token Trace.app"));

        // 4. Unwritable system Applications -> automatically creates `~/Applications` and falls back.
        let mut fallback_paths = paths.clone();
        let unwritable_sys = temp.path().join("unwritable-applications-file");
        fs::write(&unwritable_sys, b"not-writable-dir").expect("create blocking file");
        fallback_paths.macos_system_applications_dir = unwritable_sys;
        assert!(!fallback_paths.macos_user_applications_dir.exists());

        let user_out = install_macos_with_paths(&src_exe, &fallback_paths, &opts)
            .expect("fallback install to ~/Applications");
        assert!(user_out.used_user_applications_fallback);
        let expected_user_bundle = fallback_paths.macos_user_app_path();
        assert_eq!(
            user_out.installed_bundle,
            Some(expected_user_bundle.clone())
        );
        assert!(
            expected_user_bundle
                .join("Contents")
                .join("Info.plist")
                .is_file()
        );
        let fallback_summary = user_out.summary_line(false).expect("fallback summary");
        assert!(fallback_summary.contains("user fallback"));
        assert_eq!(user_out.summary_line(true), None);

        // 5. Uninstall removes both system and user bundles cleanly and is idempotent on repeat.
        let mut combined_paths = paths;
        combined_paths.macos_user_applications_dir = fallback_paths.macos_user_applications_dir;
        let u1 = uninstall_macos_with_paths(&combined_paths).expect("first macos uninstall");
        assert_eq!(u1.removed_paths.len(), 2);
        assert!(!combined_paths.macos_system_app_path().exists());
        assert!(!combined_paths.macos_user_app_path().exists());

        let u2 = uninstall_macos_with_paths(&combined_paths).expect("second macos uninstall");
        assert!(u2.removed_paths.is_empty());
    }

    #[test]
    fn linux_install_writes_binary_embedded_icon_and_desktop_entry_and_uninstalls_idempotently() {
        let temp = TempDir::new().expect("temp dir");
        let paths = InstallPaths::for_test_root(temp.path());

        let staging = temp.path().join("linux-staging");
        fs::create_dir_all(&staging).expect("create staging");
        let src_exe = staging.join("token-trace");
        fs::write(&src_exe, b"\x7fELF-fake-v1").expect("write fake linux binary");

        let out = install_linux_with_paths(&src_exe, &paths, &InstallOptions::new(false))
            .expect("linux install");
        assert_eq!(out.installed_exe, paths.linux_exe_path());
        assert_eq!(out.installed_bundle, None);
        assert!(!out.skipped_self_copy);
        assert_eq!(
            fs::read(paths.linux_exe_path()).expect("read installed linux bin"),
            b"\x7fELF-fake-v1"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(paths.linux_exe_path())
                .expect("stat linux bin")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755, "Linux executable must have 0755 permissions");
        }

        // Embedded icon PNG written verbatim.
        let icon_bytes = fs::read(paths.linux_icon_path()).expect("read installed icon.png");
        assert!(icon_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(icon_bytes, crate::icon::icon_png_bytes());

        // `.desktop` file contains all required freedesktop keys.
        let desktop_text =
            fs::read_to_string(paths.linux_desktop_entry_path()).expect("read .desktop file");
        assert!(desktop_text.contains("[Desktop Entry]"));
        assert!(desktop_text.contains("Type=Application"));
        assert!(desktop_text.contains("Name=Token Trace"));
        assert!(desktop_text.contains("Categories=Development;Utility;"));
        assert!(desktop_text.contains("StartupWMClass=token-trace"));
        assert!(desktop_text.contains(&format!("Icon={}", paths.linux_icon_path().display())));
        assert!(desktop_text.contains("Exec="));
        assert!(desktop_text.contains("token-trace"));

        // Verify Exec quoting for paths with and without spaces.
        let bare = render_linux_desktop_entry(
            Path::new("/home/alice/.local/share/token-trace/token-trace"),
            Path::new("/home/alice/.local/share/token-trace/icon.png"),
        );
        assert!(bare.contains("Exec=/home/alice/.local/share/token-trace/token-trace\n"));
        let quoted = render_linux_desktop_entry(
            Path::new("/home/alice smith/.local/share/token-trace/token-trace"),
            Path::new("/home/alice smith/.local/share/token-trace/icon.png"),
        );
        assert!(
            quoted.contains("Exec=\"/home/alice smith/.local/share/token-trace/token-trace\"\n")
        );

        // Self-install from already-installed binary skips copy and refreshes desktop entry.
        let self_out =
            install_linux_with_paths(&paths.linux_exe_path(), &paths, &InstallOptions::new(true))
                .expect("linux self-install");
        assert!(self_out.skipped_self_copy);
        assert_eq!(self_out.summary_line(true), None);

        // Upgrade replaces binary atomically.
        let src_v2 = staging.join("token-trace-v2");
        fs::write(&src_v2, b"\x7fELF-fake-v2").expect("write v2");
        install_linux_with_paths(&src_v2, &paths, &InstallOptions::new(true))
            .expect("linux upgrade");
        assert_eq!(
            fs::read(paths.linux_exe_path()).expect("read upgraded linux bin"),
            b"\x7fELF-fake-v2"
        );

        // Uninstall removes `.desktop` and `token-trace/` directory cleanly and is idempotent.
        let u1 = uninstall_linux_with_paths(&paths).expect("first linux uninstall");
        assert!(!paths.linux_desktop_entry_path().exists());
        assert!(!paths.linux_app_dir().exists());
        assert_eq!(u1.removed_paths.len(), 2);

        let u2 = uninstall_linux_with_paths(&paths).expect("second linux uninstall");
        assert!(u2.removed_paths.is_empty());
    }
}
