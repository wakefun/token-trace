//! Pure-Rust npm Registry update checking, automatic mirror fallback, bounded streaming
//! downloads with mandatory pre-extraction `SHA-512` verification, hardened archive staging,
//! and per-OS atomic hot-swap with `_npx` / read-only desktop installation fallback.

use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha512};
use tar::{Archive, EntryType};
use token_trace_engine::AppSettings;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::desktop_install::{
    InstallOptions, InstallOutcome, InstallPaths, MACOS_APP_BUNDLE_NAME, UNIX_BIN_NAME,
    WINDOWS_EXE_NAME, cleanup_old_executable_for, copy_bundle_tree, find_enclosing_app_bundle,
    install_linux_with_paths, install_macos_with_paths, install_with_paths, old_executable_path,
    platform_npm_package, requires_desktop_install_fallback, scrub_and_codesign_macos_bundle,
    unique_temp_name,
};

pub const PRIMARY_REGISTRY_BASE: &str = "https://registry.npmjs.org";
pub const MIRROR_REGISTRY_BASE: &str = "https://registry.npmmirror.com";

/// Default metadata JSON size cap (2 MiB — `/latest` payloads are typically a few KiB).
pub const MAX_METADATA_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum allowed `.tgz` download size buffered in memory (64 MiB).
pub const MAX_TARBALL_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum cumulative unpacked payload size allowed during tar extraction (128 MiB).
pub const MAX_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;
/// Automatic background update check cooldown interval (6 hours = 21,600,000 ms).
pub const AUTO_UPDATE_COOLDOWN_MS: i64 = 21_600_000;
const DOWNLOAD_CHUNK_SIZE: usize = 32 * 1024;
const PROGRESS_EMIT_STEP_BYTES: u64 = 64 * 1024;
/// Default connection timeout for registry & tarball requests.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Default response header timeout for registry & tarball requests.
pub const DEFAULT_RECV_RESPONSE_TIMEOUT: Duration = Duration::from_secs(15);
/// Default body streaming timeout for `.tgz` downloads.
pub const DEFAULT_RECV_BODY_TIMEOUT: Duration = Duration::from_secs(120);

/// Primary and fallback npm Registry base URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterEndpoints {
    pub primary_base: String,
    pub mirror_base: String,
    /// When `true` (loopback test endpoints), permits `http://127.0.0.1` / `http://[::1]`
    /// and disables environment HTTP proxies so local tests never leak through system proxies.
    pub allow_loopback_http: bool,
}

impl Default for UpdaterEndpoints {
    fn default() -> Self {
        Self {
            primary_base: PRIMARY_REGISTRY_BASE.to_string(),
            mirror_base: MIRROR_REGISTRY_BASE.to_string(),
            allow_loopback_http: false,
        }
    }
}

impl UpdaterEndpoints {
    /// Constructs custom endpoints for hermetic loopback tests (`http://127.0.0.1:<port>`).
    pub fn for_loopback_test(
        primary_base: impl Into<String>,
        mirror_base: impl Into<String>,
    ) -> Self {
        Self {
            primary_base: primary_base.into(),
            mirror_base: mirror_base.into(),
            allow_loopback_http: true,
        }
    }

    pub fn latest_url(&self, source: RegistrySource, package_name: &str) -> String {
        let base = match source {
            RegistrySource::Primary => self.primary_base.trim_end_matches('/'),
            RegistrySource::Mirror => self.mirror_base.trim_end_matches('/'),
        };
        let pkg = package_name.trim_start_matches('/');
        format!("{base}/{pkg}/latest")
    }
}

/// Identifies which registry supplied a release descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrySource {
    Primary,
    Mirror,
}

impl RegistrySource {
    pub fn label_zh(self) -> &'static str {
        match self {
            RegistrySource::Primary => "npm 官方源",
            RegistrySource::Mirror => "npmmirror 镜像源",
        }
    }
}

/// Verified metadata for a newer remote release discovered from the npm Registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub package_name: String,
    pub tarball_url: String,
    pub integrity: String,
    pub expected_sha512: [u8; 64],
    pub source: RegistrySource,
}

/// Outcome of an npm Registry `/latest` version check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate,
    Available(ReleaseInfo),
}

#[derive(Debug, Deserialize)]
struct NpmLatestMetadata {
    version: String,
    dist: Option<NpmDistMetadata>,
}

#[derive(Debug, Deserialize)]
struct NpmDistMetadata {
    tarball: Option<String>,
    integrity: Option<String>,
}

/// Builds a pure-Rust `ureq::Agent` backed explicitly by `rustls` + `ring` + `webpki-roots`
/// with zero user telemetry headers and bounded network timeouts.
pub fn build_update_agent(allow_loopback_http: bool) -> Agent {
    build_update_agent_with_timeouts(
        allow_loopback_http,
        DEFAULT_CONNECT_TIMEOUT,
        DEFAULT_RECV_RESPONSE_TIMEOUT,
        DEFAULT_RECV_BODY_TIMEOUT,
    )
}

/// Builds a pure-Rust `ureq::Agent` with explicit timeout budgets.
pub fn build_update_agent_with_timeouts(
    allow_loopback_http: bool,
    connect_timeout: Duration,
    recv_response_timeout: Duration,
    recv_body_timeout: Duration,
) -> Agent {
    // Intentionally pin `ring` instead of `aws-lc-rs` so ARM64 Linux/Windows cross-compilation
    // succeeds with zero OpenSSL, zero CMake, and zero NASM build dependencies.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls_config = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(crypto)
        .build();

    let mut builder = Agent::config_builder()
        .tls_config(tls_config)
        .http_status_as_error(false)
        .https_only(!allow_loopback_http)
        .user_agent(format!("token-trace/{}", env!("CARGO_PKG_VERSION")))
        .accept("application/json")
        .timeout_connect(Some(connect_timeout))
        .timeout_recv_response(Some(recv_response_timeout))
        .timeout_recv_body(Some(recv_body_timeout));

    if allow_loopback_http {
        builder = builder.proxy(None);
    }

    builder.build().new_agent()
}

/// Parses an npm `dist.integrity` Subresource Integrity string and extracts the 64-byte `SHA-512`
/// digest from a `sha512-<base64>` token.
///
/// Rejects empty strings, missing `sha512-` entries (for example `sha1-` or `sha256-` only),
/// invalid Base64 payloads, and digests whose decoded length is not exactly 64 bytes.
pub fn parse_sha512_integrity(integrity: &str) -> Result<[u8; 64], String> {
    let trimmed = integrity.trim();
    if trimmed.is_empty() {
        return Err("更新元数据缺少 dist.integrity (sha512) 完整性摘要".to_string());
    }

    for token in trimmed.split_ascii_whitespace() {
        if let Some(encoded) = token.strip_prefix("sha512-") {
            if encoded.is_empty() {
                return Err("更新元数据 dist.integrity 中的 sha512 摘要为空".to_string());
            }
            let decoded = BASE64_STANDARD
                .decode(encoded)
                .map_err(|e| format!("更新元数据 dist.integrity Base64 解码失败: {e}"))?;
            let digest: [u8; 64] = decoded.try_into().map_err(|v: Vec<u8>| {
                format!(
                    "更新元数据 dist.integrity SHA-512 摘要长度无效（期望 64 字节，实际 {} 字节）",
                    v.len()
                )
            })?;
            return Ok(digest);
        }
    }

    Err(format!(
        "更新元数据 dist.integrity 未使用受支持的 sha512- 算法: {trimmed}"
    ))
}

/// Validates that a registry or tarball URL uses `https://`, or (only when `allow_loopback_http`
/// is enabled for hermetic tests) `http://127.0.0.1` / `http://[::1]` / `http://localhost`.
pub fn validate_http_url(url: &str, allow_loopback_http: bool) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("更新地址为空".to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if host_end == 0 {
            return Err(format!("无效的 HTTPS 更新地址: {trimmed}"));
        }
        return Ok(());
    }
    if allow_loopback_http && let Some(rest) = trimmed.strip_prefix("http://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let is_loopback = authority == "127.0.0.1"
            || authority.starts_with("127.0.0.1:")
            || authority == "[::1]"
            || authority.starts_with("[::1]:")
            || authority.eq_ignore_ascii_case("localhost")
            || authority
                .get(..10)
                .is_some_and(|p| p.eq_ignore_ascii_case("localhost:"));
        if is_loopback {
            return Ok(());
        }
    }
    Err(format!("拒绝非 HTTPS 更新地址: {trimmed}"))
}

/// Checks the compiled host platform's npm Registry `/latest` endpoint against
/// `env!("CARGO_PKG_VERSION")` using default production endpoints.
pub fn check_for_update_default() -> Result<UpdateCheckOutcome, String> {
    let package_name = platform_npm_package().ok_or_else(|| {
        format!(
            "当前平台 ({}/{}) 暂不支持应用内自动更新",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let endpoints = UpdaterEndpoints::default();
    let agent = build_update_agent(endpoints.allow_loopback_http);
    check_for_update_with(&agent, &endpoints, package_name, env!("CARGO_PKG_VERSION"))
}

/// Checks `<primary_base>/<package_name>/latest` with automatic fallback to
/// `<mirror_base>/<package_name>/latest`, comparing `version` against `running_version` using
/// Semantic Versioning.
pub fn check_for_update_with(
    agent: &Agent,
    endpoints: &UpdaterEndpoints,
    package_name: &str,
    running_version: &str,
) -> Result<UpdateCheckOutcome, String> {
    let current_ver = Version::parse(running_version.trim())
        .map_err(|e| format!("当前应用版本号无效 '{running_version}': {e}"))?;

    let primary_err =
        match fetch_latest_metadata(agent, endpoints, RegistrySource::Primary, package_name)
            .and_then(|meta| {
                evaluate_metadata(
                    meta,
                    &current_ver,
                    package_name,
                    RegistrySource::Primary,
                    endpoints.allow_loopback_http,
                )
            }) {
            Ok(outcome) => return Ok(outcome),
            Err(err) => err,
        };

    match fetch_latest_metadata(agent, endpoints, RegistrySource::Mirror, package_name).and_then(
        |meta| {
            evaluate_metadata(
                meta,
                &current_ver,
                package_name,
                RegistrySource::Mirror,
                endpoints.allow_loopback_http,
            )
        },
    ) {
        Ok(outcome) => Ok(outcome),
        Err(mirror_err) => Err(format!(
            "主源与镜像源检查更新均失败（主源: {primary_err}；镜像源: {mirror_err}）"
        )),
    }
}

fn fetch_latest_metadata(
    agent: &Agent,
    endpoints: &UpdaterEndpoints,
    source: RegistrySource,
    package_name: &str,
) -> Result<NpmLatestMetadata, String> {
    let url = endpoints.latest_url(source, package_name);
    validate_http_url(&url, endpoints.allow_loopback_http)?;

    let mut response = agent
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| format!("请求 {} 失败: {e}", source.label_zh()))?;

    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("{} 返回 HTTP {status}", source.label_zh()));
    }

    let meta: NpmLatestMetadata = response
        .body_mut()
        .with_config()
        .limit(MAX_METADATA_BYTES)
        .read_json()
        .map_err(|e| format!("解析 {} 元数据 JSON 失败: {e}", source.label_zh()))?;

    // Validate SemVer early so malformed primary metadata triggers mirror fallback cleanly.
    Version::parse(meta.version.trim()).map_err(|e| {
        format!(
            "{} 返回无效版本号 '{}': {e}",
            source.label_zh(),
            meta.version
        )
    })?;

    Ok(meta)
}

fn evaluate_metadata(
    meta: NpmLatestMetadata,
    current_ver: &Version,
    package_name: &str,
    source: RegistrySource,
    allow_loopback_http: bool,
) -> Result<UpdateCheckOutcome, String> {
    let remote_ver = Version::parse(meta.version.trim())
        .map_err(|e| format!("远端版本号无效 '{}': {e}", meta.version))?;

    if remote_ver <= *current_ver {
        return Ok(UpdateCheckOutcome::UpToDate);
    }

    let dist = meta
        .dist
        .ok_or_else(|| "更新元数据缺少 dist 字段".to_string())?;
    let tarball_url = dist
        .tarball
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新元数据缺少 dist.tarball 下载地址".to_string())?;
    validate_http_url(&tarball_url, allow_loopback_http)?;

    let integrity = dist
        .integrity
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新元数据缺少 dist.integrity (sha512) 完整性摘要".to_string())?;
    let expected_sha512 = parse_sha512_integrity(&integrity)?;

    Ok(UpdateCheckOutcome::Available(ReleaseInfo {
        version: remote_ver.to_string(),
        package_name: package_name.to_string(),
        tarball_url,
        integrity,
        expected_sha512,
        source,
    }))
}

/// Computes `SHA-512` over the complete in-memory `.tgz` payload and verifies an exact match
/// against `expected_integrity` (`sha512-<base64>`) and `expected_sha512`.
///
/// MUST be invoked strictly before gzip decompression or any filesystem extraction.
pub fn verify_tgz_sha512(
    tgz_bytes: &[u8],
    expected_integrity: &str,
    expected_sha512: &[u8; 64],
) -> Result<(), String> {
    let parsed = parse_sha512_integrity(expected_integrity)?;
    if parsed != *expected_sha512 {
        return Err("更新元数据中的 SHA-512 校验摘要不一致，已中止更新".to_string());
    }
    let actual = Sha512::digest(tgz_bytes);
    if actual.as_slice() != expected_sha512.as_slice() {
        return Err("更新包 SHA-512 完整性校验失败，已中止更新以防止损坏或篡改文件".to_string());
    }
    Ok(())
}

enum DownloadFailure {
    Oversized(String),
    TransportOrHttp(String),
}

impl DownloadFailure {
    fn into_message(self) -> String {
        match self {
            DownloadFailure::Oversized(msg) | DownloadFailure::TransportOrHttp(msg) => msg,
        }
    }
}

/// Downloads a confirmed release `.tgz` into a bounded in-memory buffer (`<= max_tarball_bytes`),
/// emitting monotonic `(downloaded_bytes, total_bytes)` progress callbacks, automatically falling
/// back to the mirror registry's `dist.tarball` (for the exact same version) on primary transfer
/// failure, and verifying `SHA-512` against `release.expected_sha512` before returning.
pub fn download_and_verify_release<F>(
    agent: &Agent,
    endpoints: &UpdaterEndpoints,
    release: &ReleaseInfo,
    max_tarball_bytes: u64,
    mut on_progress: F,
) -> Result<Vec<u8>, String>
where
    F: FnMut(u64, Option<u64>),
{
    // Re-verify integrity metadata before any network transfer starts.
    let parsed_sha = parse_sha512_integrity(&release.integrity)?;
    if parsed_sha != release.expected_sha512 {
        return Err("更新元数据中的 SHA-512 校验摘要不一致，已中止下载".to_string());
    }
    validate_http_url(&release.tarball_url, endpoints.allow_loopback_http)?;

    let tgz_bytes = match download_tarball_bounded(
        agent,
        &release.tarball_url,
        endpoints.allow_loopback_http,
        max_tarball_bytes,
        &mut on_progress,
    ) {
        Ok(bytes) => bytes,
        Err(DownloadFailure::Oversized(msg)) => return Err(msg),
        Err(DownloadFailure::TransportOrHttp(primary_err)) => {
            if release.source != RegistrySource::Primary {
                return Err(primary_err);
            }
            let mirror_tarball_url = resolve_mirror_tarball_for_version(agent, endpoints, release)
                .map_err(|mirror_err| {
                    format!(
                        "主源下载更新包失败（{primary_err}），且回退镜像源解析失败（{mirror_err}）"
                    )
                })?;
            download_tarball_bounded(
                agent,
                &mirror_tarball_url,
                endpoints.allow_loopback_http,
                max_tarball_bytes,
                &mut on_progress,
            )
            .map_err(|mirror_dl_err| {
                format!(
                    "主源下载更新包失败（{primary_err}），镜像源下载也失败（{}）",
                    mirror_dl_err.into_message()
                )
            })?
        }
    };

    verify_tgz_sha512(&tgz_bytes, &release.integrity, &release.expected_sha512)?;
    Ok(tgz_bytes)
}

fn resolve_mirror_tarball_for_version(
    agent: &Agent,
    endpoints: &UpdaterEndpoints,
    release: &ReleaseInfo,
) -> Result<String, String> {
    let target_ver = Version::parse(release.version.trim())
        .map_err(|e| format!("目标版本号无效 '{}': {e}", release.version))?;
    let mirror_meta = fetch_latest_metadata(
        agent,
        endpoints,
        RegistrySource::Mirror,
        &release.package_name,
    )?;
    let mirror_ver = Version::parse(mirror_meta.version.trim())
        .map_err(|e| format!("镜像源版本号无效 '{}': {e}", mirror_meta.version))?;
    if mirror_ver != target_ver {
        return Err(format!(
            "镜像源最新版本 ({mirror_ver}) 与目标版本 ({target_ver}) 不一致"
        ));
    }
    let tarball_url = mirror_meta
        .dist
        .and_then(|d| d.tarball)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "镜像源元数据缺少 dist.tarball 下载地址".to_string())?;
    validate_http_url(&tarball_url, endpoints.allow_loopback_http)?;
    Ok(tarball_url)
}

fn download_tarball_bounded<F>(
    agent: &Agent,
    url: &str,
    allow_loopback_http: bool,
    max_tarball_bytes: u64,
    on_progress: &mut F,
) -> Result<Vec<u8>, DownloadFailure>
where
    F: FnMut(u64, Option<u64>),
{
    validate_http_url(url, allow_loopback_http).map_err(DownloadFailure::TransportOrHttp)?;

    let mut response = agent
        .get(url)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|e| DownloadFailure::TransportOrHttp(format!("下载更新包请求失败: {e}")))?;

    let status = response.status().as_u16();
    if status != 200 {
        return Err(DownloadFailure::TransportOrHttp(format!(
            "下载更新包返回 HTTP {status}"
        )));
    }

    let total_bytes = response
        .headers()
        .get("Content-Length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());

    if let Some(len) = total_bytes
        && len > max_tarball_bytes
    {
        return Err(DownloadFailure::Oversized(format!(
            "更新包大小 ({len} 字节) 超出安全上限 ({max_tarball_bytes} 字节)，已中止下载"
        )));
    }

    let initial_cap = total_bytes
        .map(|n| n.min(max_tarball_bytes) as usize)
        .unwrap_or(64 * 1024);
    let mut buffer = Vec::with_capacity(initial_cap);
    let mut chunk = [0u8; DOWNLOAD_CHUNK_SIZE];
    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;

    on_progress(0, total_bytes);

    let mut limited_reader = response
        .body_mut()
        .as_reader()
        .take(max_tarball_bytes.saturating_add(1));

    loop {
        let read_n = limited_reader
            .read(&mut chunk)
            .map_err(|e| DownloadFailure::TransportOrHttp(format!("读取更新包数据流失败: {e}")))?;
        if read_n == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(read_n as u64);
        if downloaded > max_tarball_bytes {
            return Err(DownloadFailure::Oversized(format!(
                "更新包数据流超出安全上限 ({max_tarball_bytes} 字节)，已中止下载"
            )));
        }
        buffer.extend_from_slice(&chunk[..read_n]);
        if downloaded.saturating_sub(last_reported) >= PROGRESS_EMIT_STEP_BYTES {
            on_progress(downloaded, total_bytes);
            last_reported = downloaded;
        }
    }

    if let Some(expected_len) = total_bytes
        && downloaded < expected_len
    {
        return Err(DownloadFailure::TransportOrHttp(format!(
            "更新包下载不完整（仅收到 {downloaded} / {expected_len} 字节）"
        )));
    }

    if downloaded != last_reported {
        on_progress(downloaded, total_bytes);
    }

    Ok(buffer)
}

/// Target operating system layout validated during archive extraction and hot-swap application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdaterPlatform {
    Windows,
    MacOs,
    Linux,
}

impl UpdaterPlatform {
    /// Returns the compile-time target platform for the running binary.
    pub const fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            Self::Linux
        }
    }
}

/// RAII guard that removes an isolated extraction staging directory on drop.
#[derive(Debug)]
struct StagingDirGuard {
    path: PathBuf,
}

impl StagingDirGuard {
    fn create_in(parent_root: &Path) -> Result<Self, String> {
        fs::create_dir_all(parent_root)
            .map_err(|e| format!("创建更新暂存根目录 '{}' 失败: {e}", parent_root.display()))?;
        let dir = parent_root.join(unique_temp_name("token-trace-update-stage"));
        fs::create_dir(&dir)
            .map_err(|e| format!("创建隔离暂存目录 '{}' 失败: {e}", dir.display()))?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Verified, extracted platform payload residing inside an RAII-managed temporary staging directory.
#[derive(Debug)]
pub struct StagedUpdatePayload {
    pub platform: UpdaterPlatform,
    pub executable_path: PathBuf,
    pub macos_app_bundle: Option<PathBuf>,
    staging_guard: StagingDirGuard,
}

impl StagedUpdatePayload {
    /// Returns the isolated temporary staging directory holding the extracted payload.
    pub fn staging_dir(&self) -> &Path {
        self.staging_guard.path()
    }
}

/// Verifies `SHA-512` over `tgz_bytes` and unpacks the `.tgz` payload strictly inside an isolated
/// RAII-cleaned temporary directory under `staging_root`, rejecting tar-slip traversal, absolute or
/// drive-prefixed paths, hardlinks, device/FIFO entries, escaping symlinks, and unpacked payloads
/// exceeding `max_extracted_bytes`, then validates the expected per-OS payload structure.
pub fn extract_verified_tgz_to_staging(
    tgz_bytes: &[u8],
    expected_integrity: &str,
    expected_sha512: &[u8; 64],
    staging_root: &Path,
    platform: UpdaterPlatform,
    max_extracted_bytes: u64,
) -> Result<StagedUpdatePayload, String> {
    // Enforce pre-extraction SHA-512 verification BEFORE creating any staging directory or invoking gzip/tar.
    verify_tgz_sha512(tgz_bytes, expected_integrity, expected_sha512)?;

    let staging_guard = StagingDirGuard::create_in(staging_root)?;
    let stage_root = staging_guard.path();

    let gz = GzDecoder::new(Cursor::new(tgz_bytes));
    let mut archive = Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("读取更新压缩包 tar 目录失败: {e}"))?;

    let mut extracted_bytes: u64 = 0;
    #[cfg(windows)]
    let mut deferred_macos_symlinks: Vec<(PathBuf, PathBuf)> = Vec::new();

    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("解析更新压缩包 tar 条目失败: {e}"))?;
        let entry_type = entry.header().entry_type();

        // Skip PAX/GNU metadata pseudo-entries if surfaced.
        if entry_type.is_pax_global_extensions()
            || entry_type.is_pax_local_extensions()
            || entry_type.is_gnu_longname()
            || entry_type.is_gnu_longlink()
        {
            continue;
        }

        let raw_path_bytes = entry.path_bytes();
        let Some(rel_segments) = sanitize_tar_entry_path(raw_path_bytes.as_ref())? else {
            continue;
        };

        // Omit macOS AppleDouble (`._*`) sidecar entries cleanly.
        if rel_segments.iter().any(|seg| seg.starts_with("._")) {
            continue;
        }

        let mut dest_path = stage_root.to_path_buf();
        for seg in &rel_segments {
            dest_path.push(seg);
        }

        ensure_no_symlink_ancestors(stage_root, &dest_path)?;

        match entry_type {
            EntryType::Directory => {
                fs::create_dir_all(&dest_path)
                    .map_err(|e| format!("创建暂存目录 '{}' 失败: {e}", dest_path.display()))?;
            }
            EntryType::Regular => {
                if let Some(parent) = dest_path.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("创建暂存父目录 '{}' 失败: {e}", parent.display()))?;
                }
                let entry_mode = entry.header().mode().ok();
                let remaining = max_extracted_bytes.saturating_sub(extracted_bytes);
                let mut file = File::create(&dest_path)
                    .map_err(|e| format!("创建暂存文件 '{}' 失败: {e}", dest_path.display()))?;
                let mut limited = entry.take(remaining.saturating_add(1));
                let written = io::copy(&mut limited, &mut file)
                    .map_err(|e| format!("解压更新文件 '{}' 失败: {e}", dest_path.display()))?;
                drop(file);

                extracted_bytes = extracted_bytes.saturating_add(written);
                if extracted_bytes > max_extracted_bytes {
                    return Err(format!(
                        "更新包解压总大小超出安全上限 ({max_extracted_bytes} 字节)，已中止更新"
                    ));
                }

                #[cfg(unix)]
                {
                    let unix_mode = if entry_mode.is_some_and(|m| (m & 0o111) != 0) {
                        0o755
                    } else {
                        0o644
                    };
                    crate::desktop_install::set_unix_mode(&dest_path, unix_mode)?;
                }
                #[cfg(not(unix))]
                let _ = entry_mode;
            }
            EntryType::Symlink => {
                let raw_link = entry
                    .link_name_bytes()
                    .ok_or_else(|| "拒绝缺少目标路径的符号链接条目".to_string())?;
                let link_target_str = validate_relative_symlink(&rel_segments, raw_link.as_ref())?;
                if let Some(parent) = dest_path.parent() {
                    fs::create_dir_all(parent).map_err(|e| {
                        format!("创建符号链接父目录 '{}' 失败: {e}", parent.display())
                    })?;
                }

                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(&link_target_str, &dest_path).map_err(|e| {
                        format!(
                            "创建符号链接 '{}' -> '{link_target_str}' 失败: {e}",
                            dest_path.display()
                        )
                    })?;
                }
                #[cfg(windows)]
                {
                    let symlink_attempt = if link_target_str.ends_with('/') {
                        std::os::windows::fs::symlink_dir(&link_target_str, &dest_path)
                    } else {
                        std::os::windows::fs::symlink_file(&link_target_str, &dest_path)
                    };
                    if let Err(err) = symlink_attempt {
                        if platform == UpdaterPlatform::MacOs
                            && err.kind() == io::ErrorKind::PermissionDenied
                        {
                            // Non-elevated Windows hosts executing cross-platform macOS tests may
                            // lack SeCreateSymbolicLinkPrivilege; defer copying the validated
                            // internal target once extraction finishes.
                            let resolved = resolve_symlink_inside_stage(
                                stage_root,
                                &rel_segments,
                                &link_target_str,
                            )?;
                            deferred_macos_symlinks.push((dest_path, resolved));
                        } else {
                            return Err(format!(
                                "创建符号链接 '{}' -> '{link_target_str}' 失败: {err}",
                                dest_path.display()
                            ));
                        }
                    }
                }
            }
            EntryType::Link => {
                return Err(format!(
                    "安全校验拒绝更新包中的硬链接条目: {}",
                    rel_segments.join("/")
                ));
            }
            EntryType::Char | EntryType::Block | EntryType::Fifo => {
                return Err(format!(
                    "安全校验拒绝更新包中的特殊设备/FIFO 条目: {}",
                    rel_segments.join("/")
                ));
            }
            other => {
                return Err(format!(
                    "安全校验拒绝不受支持的 tar 条目类型 ({other:?}): {}",
                    rel_segments.join("/")
                ));
            }
        }
    }

    #[cfg(windows)]
    for (link_dst, target_src) in deferred_macos_symlinks {
        if target_src.is_file() {
            fs::copy(&target_src, &link_dst).map_err(|e| {
                format!(
                    "复制符号链接目标 '{}' 到 '{}' 失败: {e}",
                    target_src.display(),
                    link_dst.display()
                )
            })?;
        }
    }

    validate_staged_payload(staging_guard, platform)
}

/// Validates and normalizes a tar entry path relative to `<stage_dir>`, enforcing that:
/// - the path is valid UTF-8 with no NUL bytes or backslashes,
/// - it is strictly relative (no leading `/`, no Windows drive prefix, no `..` components),
/// - its first normal path component is `"package"`.
fn sanitize_tar_entry_path(raw_bytes: &[u8]) -> Result<Option<Vec<String>>, String> {
    if raw_bytes.contains(&0) {
        return Err("安全校验拒绝包含 NUL 字节的 tar 路径".to_string());
    }
    let raw = std::str::from_utf8(raw_bytes)
        .map_err(|_| "安全校验拒绝非 UTF-8 编码的 tar 路径".to_string())?;
    if raw.starts_with('/') {
        return Err(format!("安全校验拒绝绝对路径 tar 条目: {raw}"));
    }
    if raw.contains('\\') {
        return Err(format!("安全校验拒绝包含反斜杠的 tar 条目: {raw}"));
    }

    let mut segments = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("安全校验拒绝包含路径穿越 (..) 的 tar 条目: {raw}"));
        }
        if segments.is_empty() && looks_like_windows_drive_prefix(seg) {
            return Err(format!("安全校验拒绝包含盘符前缀的 tar 条目: {raw}"));
        }
        segments.push(seg.to_string());
    }

    if segments.is_empty() {
        return Ok(None);
    }

    // Secondary check using `std::path::Path::components` to guard OS-specific prefix rules.
    let mut joined = PathBuf::new();
    for seg in &segments {
        joined.push(seg);
    }
    for comp in joined.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(format!("安全校验拒绝非常规路径组件 tar 条目: {raw}"));
        }
    }

    if segments[0] != "package" {
        return Err(format!("安全校验拒绝 package/ 目录外的 tar 条目: {raw}"));
    }

    Ok(Some(segments))
}

fn looks_like_windows_drive_prefix(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn validate_relative_symlink(entry_segments: &[String], raw_link: &[u8]) -> Result<String, String> {
    if raw_link.contains(&0) {
        return Err("安全校验拒绝包含 NUL 字节的符号链接目标".to_string());
    }
    let target = std::str::from_utf8(raw_link)
        .map_err(|_| "安全校验拒绝非 UTF-8 符号链接目标".to_string())?;
    if target.is_empty() {
        return Err("安全校验拒绝空符号链接目标".to_string());
    }
    if target.starts_with('/') || target.contains('\\') {
        return Err(format!("安全校验拒绝绝对或反斜杠符号链接目标: {target}"));
    }

    // Start lexical stack at the parent directory of the symlink entry (always inside `package`).
    let mut stack: Vec<String> = entry_segments[..entry_segments.len().saturating_sub(1)].to_vec();
    for (idx, seg) in target.split('/').enumerate() {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if idx == 0 && looks_like_windows_drive_prefix(seg) {
            return Err(format!("安全校验拒绝包含盘符前缀的符号链接目标: {target}"));
        }
        if seg == ".." {
            // Never allow popping above `<stage_root>/package` (`stack.len() == 1` is `["package"]`).
            if stack.len() <= 1 {
                return Err(format!(
                    "安全校验拒绝逃逸暂存目录的符号链接: {} -> {target}",
                    entry_segments.join("/")
                ));
            }
            stack.pop();
        } else {
            stack.push(seg.to_string());
        }
    }

    if stack.first().map(String::as_str) != Some("package") {
        return Err(format!(
            "安全校验拒绝逃逸 package 目录的符号链接: {} -> {target}",
            entry_segments.join("/")
        ));
    }

    Ok(target.to_string())
}

#[cfg(windows)]
fn resolve_symlink_inside_stage(
    stage_root: &Path,
    entry_segments: &[String],
    target: &str,
) -> Result<PathBuf, String> {
    let mut stack: Vec<String> = entry_segments[..entry_segments.len().saturating_sub(1)].to_vec();
    for seg in target.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if stack.len() <= 1 {
                return Err(format!("符号链接逃逸暂存根目录: {target}"));
            }
            stack.pop();
        } else {
            stack.push(seg.to_string());
        }
    }
    let mut resolved = stage_root.to_path_buf();
    for seg in stack {
        resolved.push(seg);
    }
    Ok(resolved)
}

/// Ensures no existing ancestor directory between `stage_root` and `dest_path` is a symlink.
fn ensure_no_symlink_ancestors(stage_root: &Path, dest_path: &Path) -> Result<(), String> {
    let rel = dest_path
        .strip_prefix(stage_root)
        .map_err(|_| "目标解压路径不在暂存根目录内".to_string())?;
    let mut current = stage_root.to_path_buf();
    let components: Vec<_> = rel.components().collect();
    for comp in &components[..components.len().saturating_sub(1)] {
        current.push(comp);
        if let Ok(meta) = fs::symlink_metadata(&current)
            && meta.file_type().is_symlink()
        {
            return Err(format!(
                "安全校验拒绝穿过符号链接祖先目录写入文件: {}",
                dest_path.display()
            ));
        }
    }
    Ok(())
}

fn validate_staged_payload(
    staging_guard: StagingDirGuard,
    platform: UpdaterPlatform,
) -> Result<StagedUpdatePayload, String> {
    let package_root = staging_guard.path().join("package");
    match platform {
        UpdaterPlatform::Windows => {
            let exe = package_root.join("bin").join(WINDOWS_EXE_NAME);
            let meta = fs::symlink_metadata(&exe).map_err(|_| {
                format!("更新包缺少预期的 Windows 可执行文件 package/bin/{WINDOWS_EXE_NAME}")
            })?;
            if !meta.file_type().is_file() || meta.len() == 0 {
                return Err(format!(
                    "更新包中的 package/bin/{WINDOWS_EXE_NAME} 不是有效的非空文件"
                ));
            }
            Ok(StagedUpdatePayload {
                platform,
                executable_path: exe,
                macos_app_bundle: None,
                staging_guard,
            })
        }
        UpdaterPlatform::MacOs => {
            let bundle = package_root.join(MACOS_APP_BUNDLE_NAME);
            if !bundle.is_dir() {
                return Err(format!(
                    "更新包缺少预期的 macOS 应用包 package/{MACOS_APP_BUNDLE_NAME}"
                ));
            }
            let plist = bundle.join("Contents").join("Info.plist");
            let plist_meta = fs::symlink_metadata(&plist)
                .map_err(|_| "更新包中的 macOS 应用包缺少 Contents/Info.plist".to_string())?;
            if !plist_meta.file_type().is_file() {
                return Err("更新包中的 Contents/Info.plist 不是有效文件".to_string());
            }
            let exe = bundle.join("Contents").join("MacOS").join(UNIX_BIN_NAME);
            let exe_meta = fs::symlink_metadata(&exe).map_err(|_| {
                format!("更新包中的 macOS 应用包缺少 Contents/MacOS/{UNIX_BIN_NAME}")
            })?;
            if !exe_meta.file_type().is_file() || exe_meta.len() == 0 {
                return Err(format!(
                    "更新包中的 Contents/MacOS/{UNIX_BIN_NAME} 不是有效的非空文件"
                ));
            }
            #[cfg(unix)]
            crate::desktop_install::set_unix_mode(&exe, 0o755)?;
            Ok(StagedUpdatePayload {
                platform,
                executable_path: exe,
                macos_app_bundle: Some(bundle),
                staging_guard,
            })
        }
        UpdaterPlatform::Linux => {
            let exe = package_root.join("bin").join(UNIX_BIN_NAME);
            let meta = fs::symlink_metadata(&exe).map_err(|_| {
                format!("更新包缺少预期的 Linux 可执行文件 package/bin/{UNIX_BIN_NAME}")
            })?;
            if !meta.file_type().is_file() || meta.len() == 0 {
                return Err(format!(
                    "更新包中的 package/bin/{UNIX_BIN_NAME} 不是有效的非空文件"
                ));
            }
            #[cfg(unix)]
            crate::desktop_install::set_unix_mode(&exe, 0o755)?;
            Ok(StagedUpdatePayload {
                platform,
                executable_path: exe,
                macos_app_bundle: None,
                staging_guard,
            })
        }
    }
}

/// Target launched after an update has been applied cleanly to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelaunchTarget {
    Executable(PathBuf),
    MacOsBundle(PathBuf),
}

impl RelaunchTarget {
    pub fn path(&self) -> &Path {
        match self {
            RelaunchTarget::Executable(path) | RelaunchTarget::MacOsBundle(path) => path,
        }
    }
}

/// Injectable process launcher seam so automated tests never spawn real GUI processes.
pub trait ProcessLauncher: Send + Sync {
    fn launch(&self, target: &RelaunchTarget) -> Result<(), String>;
}

/// Production launcher: spawns the updated executable directly on Windows/Linux or invokes
/// `/usr/bin/open -n <bundle_path>` on macOS.
#[derive(Debug, Default)]
pub struct SystemProcessLauncher;

impl ProcessLauncher for SystemProcessLauncher {
    fn launch(&self, target: &RelaunchTarget) -> Result<(), String> {
        use std::process::{Command, Stdio};

        match target {
            RelaunchTarget::MacOsBundle(bundle) => {
                let status = Command::new("/usr/bin/open")
                    .arg("-n")
                    .arg(bundle)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|e| {
                        format!("启动更新后的 macOS 应用包失败 (/usr/bin/open -n): {e}")
                    })?;
                if !status.success() {
                    return Err(format!(
                        "/usr/bin/open -n '{}' 退出异常 ({status})",
                        bundle.display()
                    ));
                }
                Ok(())
            }
            RelaunchTarget::Executable(exe) => {
                let mut cmd = Command::new(exe);
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                if let Some(parent) = exe.parent() {
                    cmd.current_dir(parent);
                }
                cmd.spawn()
                    .map(|_| ())
                    .map_err(|e| format!("启动更新后的应用 '{}' 失败: {e}", exe.display()))
            }
        }
    }
}

/// Runtime context controlling where and how a verified update payload is applied and relaunched.
#[derive(Clone)]
pub struct UpdateApplyContext {
    pub current_exe: PathBuf,
    pub platform: UpdaterPlatform,
    pub staging_root: PathBuf,
    pub install_paths: InstallPaths,
    pub install_options: InstallOptions,
    pub launcher: Arc<dyn ProcessLauncher>,
}

impl UpdateApplyContext {
    /// Constructs the production apply context targeting the running executable and host OS paths.
    pub fn production() -> Result<Self, String> {
        let current_exe =
            std::env::current_exe().map_err(|e| format!("无法获取当前可执行文件路径: {e}"))?;
        let install_paths = InstallPaths::resolve_host()?;
        Ok(Self {
            current_exe,
            platform: UpdaterPlatform::current(),
            staging_root: std::env::temp_dir(),
            install_paths,
            install_options: InstallOptions::new(true),
            launcher: Arc::new(SystemProcessLauncher),
        })
    }
}

/// Outcome returned after a verified update has been applied to disk and relaunched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyUpdateOutcome {
    pub target: RelaunchTarget,
    pub used_desktop_install_fallback: bool,
    pub used_user_applications_fallback: bool,
}

/// End-to-end download -> pre-extraction `SHA-512` verification -> hardened tar extraction ->
/// per-OS atomic hot-swap (or `_npx`/read-only desktop install fallback) -> relaunch pipeline.
pub fn download_verify_and_apply_release<F, V>(
    agent: &Agent,
    endpoints: &UpdaterEndpoints,
    release: &ReleaseInfo,
    ctx: &UpdateApplyContext,
    max_tarball_bytes: u64,
    on_progress: F,
    on_verifying_and_applying: V,
) -> Result<ApplyUpdateOutcome, String>
where
    F: FnMut(u64, Option<u64>),
    V: FnOnce(),
{
    let tgz_bytes =
        download_and_verify_release(agent, endpoints, release, max_tarball_bytes, on_progress)?;

    on_verifying_and_applying();

    let staged = extract_verified_tgz_to_staging(
        &tgz_bytes,
        &release.integrity,
        &release.expected_sha512,
        &ctx.staging_root,
        ctx.platform,
        MAX_EXTRACTED_BYTES,
    )?;

    apply_staged_update(staged, ctx)
}

/// Applies an already-verified and staged platform payload either via full native desktop
/// installation fallback (`_npx` cache or unwritable parent directory) or via per-OS atomic
/// in-place hot-swap, cleans up the temporary staging directory, and launches the updated copy.
pub fn apply_staged_update(
    staged: StagedUpdatePayload,
    ctx: &UpdateApplyContext,
) -> Result<ApplyUpdateOutcome, String> {
    if staged.platform != ctx.platform {
        return Err(format!(
            "暂存更新包平台 ({:?}) 与目标平台 ({:?}) 不匹配",
            staged.platform, ctx.platform
        ));
    }

    let outcome = if requires_desktop_install_fallback(&ctx.current_exe) {
        let install_outcome = install_fallback_for_platform(
            ctx.platform,
            &staged.executable_path,
            &ctx.install_paths,
            &ctx.install_options,
        )?;
        let target = match install_outcome.installed_bundle {
            Some(bundle) => RelaunchTarget::MacOsBundle(bundle),
            None => RelaunchTarget::Executable(install_outcome.installed_exe),
        };
        ApplyUpdateOutcome {
            target,
            used_desktop_install_fallback: true,
            used_user_applications_fallback: install_outcome.used_user_applications_fallback,
        }
    } else {
        let target = match ctx.platform {
            UpdaterPlatform::Windows => {
                apply_windows_hot_swap(&staged.executable_path, &ctx.current_exe)?
            }
            UpdaterPlatform::MacOs => {
                apply_macos_hot_swap(&staged, &ctx.current_exe, &ctx.install_options)?
            }
            UpdaterPlatform::Linux => {
                apply_unix_binary_hot_swap(&staged.executable_path, &ctx.current_exe)?
            }
        };
        ApplyUpdateOutcome {
            target,
            used_desktop_install_fallback: false,
            used_user_applications_fallback: false,
        }
    };

    // Release and remove the temporary extraction directory before spawning the updated app.
    drop(staged);

    ctx.launcher.launch(&outcome.target)?;
    Ok(outcome)
}

fn install_fallback_for_platform(
    platform: UpdaterPlatform,
    staged_exe: &Path,
    paths: &InstallPaths,
    options: &InstallOptions,
) -> Result<InstallOutcome, String> {
    if platform == UpdaterPlatform::current() {
        return install_with_paths(staged_exe, paths, options);
    }
    match platform {
        UpdaterPlatform::MacOs => install_macos_with_paths(staged_exe, paths, options),
        UpdaterPlatform::Linux => install_linux_with_paths(staged_exe, paths, options),
        UpdaterPlatform::Windows => {
            #[cfg(windows)]
            {
                install_with_paths(staged_exe, paths, options)
            }
            #[cfg(not(windows))]
            {
                Err("非 Windows 主机无法执行 Windows 桌面快捷方式安装回退".to_string())
            }
        }
    }
}

fn apply_windows_hot_swap(staged_exe: &Path, current_exe: &Path) -> Result<RelaunchTarget, String> {
    let exe_dir = current_exe.parent().ok_or_else(|| {
        format!(
            "无法确定当前可执行文件所在目录: '{}'",
            current_exe.display()
        )
    })?;
    let staged_sibling = exe_dir.join(unique_temp_name(".token-trace-new.exe.tmp"));
    if let Err(err) = fs::copy(staged_exe, &staged_sibling) {
        let _ = fs::remove_file(&staged_sibling);
        return Err(format!(
            "复制更新文件到 '{}' 失败: {err}",
            staged_sibling.display()
        ));
    }

    swap_windows_exe_with_mover(current_exe, &staged_sibling, |from, to| {
        fs::rename(from, to)
    })?;

    Ok(RelaunchTarget::Executable(current_exe.to_path_buf()))
}

fn swap_windows_exe_with_mover<M>(
    current_exe: &Path,
    staged_sibling: &Path,
    mover: M,
) -> Result<(), String>
where
    M: FnOnce(&Path, &Path) -> io::Result<()>,
{
    cleanup_old_executable_for(current_exe);
    let old_path = old_executable_path(current_exe);

    let rotated = if current_exe.exists() {
        if let Err(err) = fs::rename(current_exe, &old_path) {
            let _ = fs::remove_file(staged_sibling);
            return Err(format!(
                "无法将当前运行文件 '{}' 重命名为 '{}': {err}",
                current_exe.display(),
                old_path.display()
            ));
        }
        true
    } else {
        false
    };

    if let Err(err) = mover(staged_sibling, current_exe) {
        if rotated {
            let _ = fs::rename(&old_path, current_exe);
        }
        let _ = fs::remove_file(staged_sibling);
        return Err(format!(
            "替换可执行文件 '{}' 失败，已回滚原版本: {err}",
            current_exe.display()
        ));
    }

    Ok(())
}

fn apply_macos_hot_swap(
    staged: &StagedUpdatePayload,
    current_exe: &Path,
    options: &InstallOptions,
) -> Result<RelaunchTarget, String> {
    let Some(target_bundle) = find_enclosing_app_bundle(current_exe) else {
        // Standalone unbundled Mach-O executable in a writable directory: atomic sibling rename.
        return apply_unix_binary_hot_swap(&staged.executable_path, current_exe);
    };

    let source_bundle = staged
        .macos_app_bundle
        .as_deref()
        .ok_or_else(|| "暂存更新包缺少 macOS .app 应用包路径".to_string())?;
    let bundle_parent = target_bundle
        .parent()
        .ok_or_else(|| format!("无法确定 macOS 应用包父目录: '{}'", target_bundle.display()))?;

    let updating_bundle = bundle_parent.join(unique_temp_name(".Token Trace.app.updating"));
    if let Err(err) = copy_bundle_tree(source_bundle, &updating_bundle) {
        let _ = fs::remove_dir_all(&updating_bundle);
        return Err(err);
    }

    #[cfg(unix)]
    {
        let updating_exe = updating_bundle
            .join("Contents")
            .join("MacOS")
            .join(UNIX_BIN_NAME);
        if updating_exe.is_file()
            && let Err(err) = crate::desktop_install::set_unix_mode(&updating_exe, 0o755)
        {
            let _ = fs::remove_dir_all(&updating_bundle);
            return Err(err);
        }
    }

    if options.run_macos_codesign
        && let Err(err) = scrub_and_codesign_macos_bundle(&updating_bundle)
    {
        let _ = fs::remove_dir_all(&updating_bundle);
        return Err(err);
    }

    swap_macos_bundle_with_mover(&target_bundle, &updating_bundle, |from, to| {
        fs::rename(from, to)
    })?;

    Ok(RelaunchTarget::MacOsBundle(target_bundle))
}

fn swap_macos_bundle_with_mover<M>(
    target_bundle: &Path,
    updating_bundle: &Path,
    mover: M,
) -> Result<(), String>
where
    M: FnOnce(&Path, &Path) -> io::Result<()>,
{
    let bundle_parent = target_bundle
        .parent()
        .ok_or_else(|| format!("无法确定 macOS 应用包父目录: '{}'", target_bundle.display()))?;
    let backup_bundle = if target_bundle.exists() {
        let backup = bundle_parent.join(unique_temp_name(".Token Trace.app.backup"));
        if let Err(err) = fs::rename(target_bundle, &backup) {
            let _ = fs::remove_dir_all(updating_bundle);
            return Err(format!(
                "无法备份旧 macOS 应用包 '{}': {err}",
                target_bundle.display()
            ));
        }
        Some(backup)
    } else {
        None
    };

    if let Err(err) = mover(updating_bundle, target_bundle) {
        if let Some(backup) = &backup_bundle {
            let _ = fs::rename(backup, target_bundle);
        }
        let _ = fs::remove_dir_all(updating_bundle);
        return Err(format!(
            "替换 macOS 应用包 '{}' 失败，已回滚原版本: {err}",
            target_bundle.display()
        ));
    }

    if let Some(backup) = backup_bundle {
        let _ = fs::remove_dir_all(backup);
    }

    Ok(())
}

fn apply_unix_binary_hot_swap(
    staged_exe: &Path,
    current_exe: &Path,
) -> Result<RelaunchTarget, String> {
    let exe_dir = current_exe.parent().ok_or_else(|| {
        format!(
            "无法确定当前可执行文件所在目录: '{}'",
            current_exe.display()
        )
    })?;
    let staged_sibling = exe_dir.join(unique_temp_name(".token-trace-new.tmp"));
    if let Err(err) = fs::copy(staged_exe, &staged_sibling) {
        let _ = fs::remove_file(&staged_sibling);
        return Err(format!(
            "复制更新文件到 '{}' 失败: {err}",
            staged_sibling.display()
        ));
    }

    #[cfg(unix)]
    if let Err(err) = crate::desktop_install::set_unix_mode(&staged_sibling, 0o755) {
        let _ = fs::remove_file(&staged_sibling);
        return Err(err);
    }

    if let Err(err) = fs::rename(&staged_sibling, current_exe) {
        let _ = fs::remove_file(&staged_sibling);
        return Err(format!(
            "原子替换可执行文件 '{}' 失败: {err}",
            current_exe.display()
        ));
    }

    Ok(RelaunchTarget::Executable(current_exe.to_path_buf()))
}

/// Evaluates whether an automatic background update check should run at `now_ms` according to
/// the persisted `auto_check_updates` toggle and 6-hour (`21,600,000 ms`) cooldown timestamp.
pub fn should_run_auto_update_check(settings: &AppSettings, now_ms: i64) -> bool {
    if !settings.auto_check_updates {
        return false;
    }
    match settings.last_update_check_ms {
        None => true,
        Some(last_ms) => now_ms.saturating_sub(last_ms) >= AUTO_UPDATE_COOLDOWN_MS,
    }
}

/// UI-facing state machine for in-app update checking, user-confirmed downloading, verification,
/// hot-swap application, and restart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateUiState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        release: ReleaseInfo,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    VerifyingAndApplying {
        release: ReleaseInfo,
    },
    Restarting {
        release: ReleaseInfo,
        target: RelaunchTarget,
    },
    Failed {
        release: Option<ReleaseInfo>,
        message: String,
    },
}

impl UpdateUiState {
    /// Returns the discovered release descriptor if an update is available, in progress, or
    /// failed after being discovered.
    pub fn available_release(&self) -> Option<&ReleaseInfo> {
        match self {
            UpdateUiState::Available(r)
            | UpdateUiState::Downloading { release: r, .. }
            | UpdateUiState::VerifyingAndApplying { release: r }
            | UpdateUiState::Restarting { release: r, .. } => Some(r),
            UpdateUiState::Failed { release, .. } => release.as_ref(),
            UpdateUiState::Idle | UpdateUiState::Checking | UpdateUiState::UpToDate => None,
        }
    }

    /// Returns `true` when an async check, download, verification, or restart is actively running.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            UpdateUiState::Checking
                | UpdateUiState::Downloading { .. }
                | UpdateUiState::VerifyingAndApplying { .. }
                | UpdateUiState::Restarting { .. }
        )
    }

    /// Returns `true` when a download/apply pipeline is actively executing.
    pub fn is_downloading_or_applying(&self) -> bool {
        matches!(
            self,
            UpdateUiState::Downloading { .. }
                | UpdateUiState::VerifyingAndApplying { .. }
                | UpdateUiState::Restarting { .. }
        )
    }
}

/// Asynchronous events published by background update worker threads back to the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEvent {
    CheckCompleted {
        generation: u64,
        result: Result<UpdateCheckOutcome, String>,
    },
    DownloadProgress {
        generation: u64,
        release: ReleaseInfo,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    VerifyingAndApplying {
        generation: u64,
        release: ReleaseInfo,
    },
    RestartReady {
        generation: u64,
        release: ReleaseInfo,
        outcome: ApplyUpdateOutcome,
    },
    ApplyFailed {
        generation: u64,
        release: ReleaseInfo,
        message: String,
    },
}

impl UpdateEvent {
    pub fn generation(&self) -> u64 {
        match self {
            UpdateEvent::CheckCompleted { generation, .. }
            | UpdateEvent::DownloadProgress { generation, .. }
            | UpdateEvent::VerifyingAndApplying { generation, .. }
            | UpdateEvent::RestartReady { generation, .. }
            | UpdateEvent::ApplyFailed { generation, .. } => *generation,
        }
    }
}

/// Configuration for [`UpdaterController`]. Defaults to production npm Registry endpoints and
/// lazy production [`UpdateApplyContext`] resolution (zero startup I/O).
#[derive(Clone)]
pub struct UpdaterConfig {
    pub endpoints: UpdaterEndpoints,
    pub package_name: Option<String>,
    pub running_version: String,
    pub max_tarball_bytes: u64,
    /// Optional explicit apply context for hermetic tests; when `None`, production host paths and
    /// `SystemProcessLauncher` are resolved lazily only upon user download confirmation.
    pub apply_context: Option<UpdateApplyContext>,
}

impl Default for UpdaterConfig {
    fn default() -> Self {
        Self {
            endpoints: UpdaterEndpoints::default(),
            package_name: platform_npm_package().map(str::to_string),
            running_version: env!("CARGO_PKG_VERSION").to_string(),
            max_tarball_bytes: MAX_TARBALL_BYTES,
            apply_context: None,
        }
    }
}

/// Lightweight `std::thread` + `std::sync::mpsc` + `cpui::Waker` background update worker manager.
pub struct UpdaterController {
    tx: mpsc::Sender<UpdateEvent>,
    rx: mpsc::Receiver<UpdateEvent>,
    generation: u64,
    config: UpdaterConfig,
    wake_callback: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for UpdaterController {
    fn default() -> Self {
        Self::new(UpdaterConfig::default())
    }
}

impl UpdaterController {
    pub fn new(config: UpdaterConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            generation: 0,
            config,
            wake_callback: None,
        }
    }

    /// Registers the live `cpui::Waker` so background update progress immediately wakes the UI.
    pub fn set_cpui_waker(&mut self, waker: cpui::Waker) {
        if self.wake_callback.is_none() {
            self.wake_callback = Some(Arc::new(move || waker.wake()));
        }
    }

    /// Registers a custom wake callback (primarily for unit tests).
    pub fn set_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake_callback = Some(wake);
    }

    pub fn config(&self) -> &UpdaterConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut UpdaterConfig {
        &mut self.config
    }

    pub fn active_generation(&self) -> u64 {
        self.generation
    }

    /// Returns `true` when applying an update from the current executable location will fall back
    /// to native desktop installation (`_npx` cache or unwritable parent directory).
    pub fn will_use_desktop_install_fallback(&self) -> bool {
        if let Some(ctx) = &self.config.apply_context {
            return requires_desktop_install_fallback(&ctx.current_exe);
        }
        std::env::current_exe()
            .map(|p| requires_desktop_install_fallback(&p))
            .unwrap_or(false)
    }

    /// Spawns a lightweight background thread to check `<registry>/<package>/latest` without
    /// ever downloading any `.tgz` archive.
    pub fn start_check(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        let tx = self.tx.clone();
        let wake = self.wake_callback.clone();
        let endpoints = self.config.endpoints.clone();
        let package_name = self.config.package_name.clone();
        let running_version = self.config.running_version.clone();

        let spawn_res = thread::Builder::new()
            .name("token-trace-update-check".to_string())
            .spawn(move || {
                let result = match package_name {
                    Some(pkg) => {
                        let agent = build_update_agent(endpoints.allow_loopback_http);
                        check_for_update_with(&agent, &endpoints, &pkg, &running_version)
                    }
                    None => Err(format!(
                        "当前平台 ({}/{}) 暂不支持应用内自动更新",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    )),
                };
                let _ = tx.send(UpdateEvent::CheckCompleted { generation, result });
                if let Some(w) = wake {
                    w();
                }
            });

        if let Err(err) = spawn_res {
            let _ = self.tx.send(UpdateEvent::CheckCompleted {
                generation,
                result: Err(format!("无法启动更新检查后台线程: {err}")),
            });
            if let Some(w) = &self.wake_callback {
                w();
            }
        }

        generation
    }

    /// Spawns a background thread to download the user-confirmed `.tgz`, verify `SHA-512` before
    /// extraction, extract and validate the platform payload, perform hot-swap or desktop install
    /// fallback, and launch the updated copy.
    pub fn start_download_and_apply(&mut self, release: ReleaseInfo) -> u64 {
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        let tx = self.tx.clone();
        let wake = self.wake_callback.clone();
        let endpoints = self.config.endpoints.clone();
        let max_tarball_bytes = self.config.max_tarball_bytes;
        let explicit_ctx = self.config.apply_context.clone();
        let release_for_thread = release.clone();

        let spawn_res = thread::Builder::new()
            .name("token-trace-update-apply".to_string())
            .spawn(move || {
                let release = release_for_thread;
                let notify = |w: &Option<Arc<dyn Fn() + Send + Sync>>| {
                    if let Some(cb) = w {
                        cb();
                    }
                };

                let apply_ctx = match explicit_ctx {
                    Some(ctx) => ctx,
                    None => match UpdateApplyContext::production() {
                        Ok(ctx) => ctx,
                        Err(message) => {
                            let _ = tx.send(UpdateEvent::ApplyFailed {
                                generation,
                                release,
                                message,
                            });
                            notify(&wake);
                            return;
                        }
                    },
                };

                let agent = build_update_agent(endpoints.allow_loopback_http);
                let tx_progress = tx.clone();
                let wake_progress = wake.clone();
                let release_for_progress = release.clone();

                let tx_verify = tx.clone();
                let wake_verify = wake.clone();
                let release_for_verify = release.clone();

                let outcome = download_verify_and_apply_release(
                    &agent,
                    &endpoints,
                    &release,
                    &apply_ctx,
                    max_tarball_bytes,
                    move |downloaded_bytes, total_bytes| {
                        let _ = tx_progress.send(UpdateEvent::DownloadProgress {
                            generation,
                            release: release_for_progress.clone(),
                            downloaded_bytes,
                            total_bytes,
                        });
                        if let Some(cb) = &wake_progress {
                            cb();
                        }
                    },
                    move || {
                        let _ = tx_verify.send(UpdateEvent::VerifyingAndApplying {
                            generation,
                            release: release_for_verify.clone(),
                        });
                        if let Some(cb) = &wake_verify {
                            cb();
                        }
                    },
                );

                match outcome {
                    Ok(outcome) => {
                        let _ = tx.send(UpdateEvent::RestartReady {
                            generation,
                            release,
                            outcome,
                        });
                    }
                    Err(message) => {
                        let _ = tx.send(UpdateEvent::ApplyFailed {
                            generation,
                            release,
                            message,
                        });
                    }
                }
                notify(&wake);
            });

        if let Err(err) = spawn_res {
            let _ = self.tx.send(UpdateEvent::ApplyFailed {
                generation,
                release,
                message: format!("无法启动更新下载后台线程: {err}"),
            });
            if let Some(w) = &self.wake_callback {
                w();
            }
        }

        generation
    }

    /// Non-blocking drain of the next queued background [`UpdateEvent`].
    pub fn try_recv(&self) -> Result<UpdateEvent, mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;

    #[derive(Clone)]
    struct MockResponse {
        status_line: String,
        content_type: String,
        body: Vec<u8>,
        /// Optional override for Content-Length header (tests oversized header or truncated body).
        declared_content_length: Option<u64>,
        /// When `true`, omits Content-Length and closes socket after sending body.
        omit_content_length: bool,
    }

    impl MockResponse {
        fn json(status_code: u16, body: impl Into<String>) -> Self {
            Self::raw(status_code, "application/json", body.into().into_bytes())
        }

        fn bytes(status_code: u16, body: Vec<u8>) -> Self {
            Self::raw(status_code, "application/octet-stream", body)
        }

        fn raw(status_code: u16, content_type: &str, body: Vec<u8>) -> Self {
            let reason = match status_code {
                200 => "OK",
                404 => "Not Found",
                500 => "Internal Server Error",
                502 => "Bad Gateway",
                503 => "Service Unavailable",
                _ => "Status",
            };
            Self {
                status_line: format!("HTTP/1.1 {status_code} {reason}"),
                content_type: content_type.to_string(),
                body,
                declared_content_length: None,
                omit_content_length: false,
            }
        }
    }

    struct CapturedRequest {
        request_line: String,
        headers: Vec<(String, String)>,
    }

    struct LoopbackMockServer {
        base_url: String,
        requests: Arc<Mutex<Vec<CapturedRequest>>>,
        hit_count: Arc<AtomicUsize>,
        shutdown: Arc<AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl LoopbackMockServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&str) -> MockResponse + Send + Sync + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
            listener
                .set_nonblocking(true)
                .expect("set_nonblocking on mock listener");
            let addr = listener.local_addr().expect("local_addr");
            let base_url = format!("http://127.0.0.1:{}", addr.port());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let hit_count = Arc::new(AtomicUsize::new(0));
            let shutdown = Arc::new(AtomicBool::new(false));

            let requests_clone = Arc::clone(&requests);
            let hit_count_clone = Arc::clone(&hit_count);
            let shutdown_clone = Arc::clone(&shutdown);
            let handler = Arc::new(handler);

            let handle = thread::spawn(move || {
                while !shutdown_clone.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                            if let Some(captured) = read_http_request(&mut stream) {
                                let path = captured
                                    .request_line
                                    .split_whitespace()
                                    .nth(1)
                                    .unwrap_or("/")
                                    .to_string();
                                hit_count_clone.fetch_add(1, Ordering::SeqCst);
                                requests_clone.lock().unwrap().push(captured);
                                let resp = handler(&path);
                                let length_header = if resp.omit_content_length {
                                    String::new()
                                } else {
                                    let cl = resp
                                        .declared_content_length
                                        .unwrap_or(resp.body.len() as u64);
                                    format!("Content-Length: {cl}\r\n")
                                };
                                let header = format!(
                                    "{}\r\nContent-Type: {}\r\n{}Connection: close\r\n\r\n",
                                    resp.status_line, resp.content_type, length_header,
                                );
                                let _ = stream.write_all(header.as_bytes());
                                let _ = stream.write_all(&resp.body);
                                let _ = stream.flush();
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });

            Self {
                base_url,
                requests,
                hit_count,
                shutdown,
                handle: Some(handle),
            }
        }

        fn hits(&self) -> usize {
            self.hit_count.load(Ordering::SeqCst)
        }
    }

    impl Drop for LoopbackMockServer {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn read_http_request(stream: &mut TcpStream) -> Option<CapturedRequest> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16 * 1024 {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let mut lines = text.lines();
        let request_line = lines.next()?.trim().to_string();
        let mut headers = Vec::new();
        for line in lines {
            if line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        Some(CapturedRequest {
            request_line,
            headers,
        })
    }

    fn sample_sha512_integrity() -> (String, [u8; 64]) {
        let bytes = [0xABu8; 64];
        let encoded = BASE64_STANDARD.encode(bytes);
        (format!("sha512-{encoded}"), bytes)
    }

    fn unused_loopback_base() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        format!("http://127.0.0.1:{port}")
    }

    fn fast_test_agent() -> Agent {
        build_update_agent_with_timeouts(
            true,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(5),
        )
    }

    #[test]
    fn parse_sha512_integrity_accepts_single_and_multi_token_sri_and_rejects_invalid() {
        let (integrity, expected) = sample_sha512_integrity();
        assert_eq!(parse_sha512_integrity(&integrity).unwrap(), expected);

        let multi = format!("sha256-ignored {integrity} sha384-also-ignored");
        assert_eq!(parse_sha512_integrity(&multi).unwrap(), expected);

        assert!(parse_sha512_integrity("").is_err());
        assert!(parse_sha512_integrity("sha1-deadbeef").is_err());
        assert!(parse_sha512_integrity("sha512-!!!not-base64!!!").is_err());
        let short_b64 = BASE64_STANDARD.encode([1u8; 32]);
        assert!(parse_sha512_integrity(&format!("sha512-{short_b64}")).is_err());
    }

    #[test]
    fn validate_http_url_enforces_https_in_production_and_loopback_only_in_tests() {
        assert!(
            validate_http_url(
                "https://registry.npmjs.org/@token-trace/win32-x64/latest",
                false
            )
            .is_ok()
        );
        assert!(validate_http_url("http://registry.npmjs.org/foo.tgz", false).is_err());
        assert!(validate_http_url("http://127.0.0.1:8080/foo.tgz", false).is_err());
        assert!(validate_http_url("http://127.0.0.1:8080/foo.tgz", true).is_ok());
        assert!(validate_http_url("http://[::1]:8080/foo.tgz", true).is_ok());
        assert!(validate_http_url("http://example.com/foo.tgz", true).is_err());
        assert!(validate_http_url("file:///etc/passwd", true).is_err());
    }

    #[test]
    fn primary_registry_returns_newer_version_without_touching_mirror_or_sending_telemetry() {
        let (integrity, expected_sha) = sample_sha512_integrity();
        let integrity_for_srv = integrity.clone();
        let primary = LoopbackMockServer::start(move |path| {
            assert_eq!(path, "/@token-trace/win32-x64/latest");
            MockResponse::json(
                200,
                format!(
                    r#"{{"version":"0.2.0","dist":{{"tarball":"http://127.0.0.1:9/pkg.tgz","integrity":"{integrity_for_srv}"}}}}"#
                ),
            )
        });
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));

        let endpoints = UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
        let outcome = check_for_update_with(
            &fast_test_agent(),
            &endpoints,
            "@token-trace/win32-x64",
            "0.1.1",
        )
        .expect("primary check succeeds");

        assert_eq!(
            outcome,
            UpdateCheckOutcome::Available(ReleaseInfo {
                version: "0.2.0".to_string(),
                package_name: "@token-trace/win32-x64".to_string(),
                tarball_url: "http://127.0.0.1:9/pkg.tgz".to_string(),
                integrity,
                expected_sha512: expected_sha,
                source: RegistrySource::Primary,
            })
        );
        assert_eq!(primary.hits(), 1);
        assert_eq!(
            mirror.hits(),
            0,
            "mirror must not be queried when primary succeeds"
        );

        // Verify zero telemetry headers and exact GET path without query parameters.
        let captured = primary.requests.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert!(
            captured[0]
                .request_line
                .starts_with("GET /@token-trace/win32-x64/latest HTTP/")
        );
        let ua = captured[0]
            .headers
            .iter()
            .find(|(k, _)| k == "user-agent")
            .map(|(_, v)| v.as_str());
        assert_eq!(ua, Some(concat!("token-trace/", env!("CARGO_PKG_VERSION"))));
        for (k, _) in &captured[0].headers {
            assert!(
                !k.starts_with("x-"),
                "zero custom telemetry headers allowed, saw: {k}"
            );
        }
    }

    #[test]
    fn primary_failure_falls_back_automatically_to_mirror_registry() {
        let (integrity, expected_sha) = sample_sha512_integrity();
        let integrity_for_srv = integrity.clone();

        // Case 1: Primary returns HTTP 503 -> falls back to mirror.
        let primary_503 =
            LoopbackMockServer::start(|_| MockResponse::json(503, r#"{"error":"down"}"#));
        let mirror = LoopbackMockServer::start(move |path| {
            assert_eq!(path, "/@token-trace/darwin-arm64/latest");
            MockResponse::json(
                200,
                format!(
                    r#"{{"version":"0.2.0","dist":{{"tarball":"http://127.0.0.1:9/mirror.tgz","integrity":"{integrity_for_srv}"}}}}"#
                ),
            )
        });
        let endpoints =
            UpdaterEndpoints::for_loopback_test(&primary_503.base_url, &mirror.base_url);
        let outcome = check_for_update_with(
            &fast_test_agent(),
            &endpoints,
            "@token-trace/darwin-arm64",
            "0.1.1",
        )
        .expect("mirror fallback on HTTP 503");
        assert_eq!(
            outcome,
            UpdateCheckOutcome::Available(ReleaseInfo {
                version: "0.2.0".to_string(),
                package_name: "@token-trace/darwin-arm64".to_string(),
                tarball_url: "http://127.0.0.1:9/mirror.tgz".to_string(),
                integrity: integrity.clone(),
                expected_sha512: expected_sha,
                source: RegistrySource::Mirror,
            })
        );
        assert_eq!(primary_503.hits(), 1);
        assert_eq!(mirror.hits(), 1);

        // Case 2: Primary refuses TCP connection -> falls back to mirror.
        let dead_primary = unused_loopback_base();
        let endpoints2 = UpdaterEndpoints::for_loopback_test(&dead_primary, &mirror.base_url);
        let outcome2 = check_for_update_with(
            &fast_test_agent(),
            &endpoints2,
            "@token-trace/darwin-arm64",
            "0.1.1",
        )
        .expect("mirror fallback on connection refusal");
        assert!(matches!(
            outcome2,
            UpdateCheckOutcome::Available(ref r) if r.source == RegistrySource::Mirror && r.version == "0.2.0"
        ));
        assert_eq!(mirror.hits(), 2);
    }

    #[test]
    fn equal_or_older_remote_version_reports_up_to_date() {
        let (integrity, _) = sample_sha512_integrity();
        let i1 = integrity.clone();
        let primary_same = LoopbackMockServer::start(move |_| {
            MockResponse::json(
                200,
                format!(
                    r#"{{"version":"0.1.1","dist":{{"tarball":"http://127.0.0.1:9/pkg.tgz","integrity":"{i1}"}}}}"#
                ),
            )
        });
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));
        let endpoints =
            UpdaterEndpoints::for_loopback_test(&primary_same.base_url, &mirror.base_url);

        assert_eq!(
            check_for_update_with(
                &fast_test_agent(),
                &endpoints,
                "@token-trace/linux-x64",
                "0.1.1"
            )
            .unwrap(),
            UpdateCheckOutcome::UpToDate
        );
        assert_eq!(
            check_for_update_with(
                &fast_test_agent(),
                &endpoints,
                "@token-trace/linux-x64",
                "0.2.0"
            )
            .unwrap(),
            UpdateCheckOutcome::UpToDate
        );
        assert_eq!(mirror.hits(), 0);
    }

    #[test]
    fn dual_endpoint_failure_and_malformed_integrity_return_non_fatal_errors() {
        // Both endpoints fail with HTTP errors.
        let p_err = LoopbackMockServer::start(|_| MockResponse::json(500, "boom"));
        let m_err = LoopbackMockServer::start(|_| MockResponse::json(404, "{}"));
        let ep1 = UpdaterEndpoints::for_loopback_test(&p_err.base_url, &m_err.base_url);
        let err =
            check_for_update_with(&fast_test_agent(), &ep1, "@token-trace/win32-x64", "0.1.1")
                .unwrap_err();
        assert!(err.contains("主源") && err.contains("镜像源"));

        // Missing or non-sha512 integrity metadata is rejected cleanly.
        let p_bad = LoopbackMockServer::start(|_| {
            MockResponse::json(
                200,
                r#"{"version":"0.2.0","dist":{"tarball":"http://127.0.0.1:9/a.tgz","integrity":"sha1-abc"}}"#,
            )
        });
        let ep2 = UpdaterEndpoints::for_loopback_test(&p_bad.base_url, &m_err.base_url);
        let err2 =
            check_for_update_with(&fast_test_agent(), &ep2, "@token-trace/win32-x64", "0.1.1")
                .unwrap_err();
        assert!(err2.contains("sha512"));
    }

    fn sha512_integrity_for(data: &[u8]) -> (String, [u8; 64]) {
        let digest: [u8; 64] = Sha512::digest(data).into();
        let integrity = format!("sha512-{}", BASE64_STANDARD.encode(digest));
        (integrity, digest)
    }

    #[test]
    fn valid_primary_download_emits_monotonic_progress_and_passes_sha512() {
        let payload: Vec<u8> = (0..(180 * 1024usize)).map(|i| (i % 251) as u8).collect();
        let (integrity, expected_sha) = sha512_integrity_for(&payload);
        let payload_clone = payload.clone();

        let primary = LoopbackMockServer::start(move |path| {
            if path == "/pkg.tgz" {
                MockResponse::bytes(200, payload_clone.clone())
            } else {
                MockResponse::json(404, "{}")
            }
        });
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));

        let endpoints = UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
        let release = ReleaseInfo {
            version: "0.2.0".to_string(),
            package_name: "@token-trace/win32-x64".to_string(),
            tarball_url: format!("{}/pkg.tgz", primary.base_url),
            integrity,
            expected_sha512: expected_sha,
            source: RegistrySource::Primary,
        };

        let mut progress = Vec::new();
        let downloaded = download_and_verify_release(
            &fast_test_agent(),
            &endpoints,
            &release,
            MAX_TARBALL_BYTES,
            |done, total| progress.push((done, total)),
        )
        .expect("primary download & SHA-512 succeed");

        assert_eq!(downloaded, payload);
        assert_eq!(mirror.hits(), 0);
        assert!(
            progress.len() >= 3,
            "expected multiple progress steps, got {progress:?}"
        );
        assert_eq!(progress.first(), Some(&(0, Some(payload.len() as u64))));
        assert_eq!(
            progress.last(),
            Some(&(payload.len() as u64, Some(payload.len() as u64)))
        );
        for pair in progress.windows(2) {
            assert!(
                pair[0].0 <= pair[1].0,
                "progress must be monotonic: {:?}",
                progress
            );
            assert_eq!(pair[0].1, Some(payload.len() as u64));
        }
    }

    #[test]
    fn primary_tarball_failure_falls_back_to_mirror_tarball_with_pinned_sha512() {
        let payload: Vec<u8> = (0..(150 * 1024usize))
            .map(|i| ((i * 7) % 253) as u8)
            .collect();
        let (integrity, expected_sha) = sha512_integrity_for(&payload);
        let payload_clone = payload.clone();
        let integrity_clone = integrity.clone();

        // Primary tarball endpoint returns HTTP 502.
        let primary = LoopbackMockServer::start(|_| MockResponse::json(502, "bad gateway"));

        // Mirror serves `/latest` metadata pointing to its own CDN tarball path and serves the `.tgz`.
        let mirror_url_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let mirror_url_for_handler = Arc::clone(&mirror_url_holder);
        let mirror = LoopbackMockServer::start(move |path| {
            if path == "/@token-trace/linux-x64/latest" {
                let base = mirror_url_for_handler.lock().unwrap().clone();
                MockResponse::json(
                    200,
                    format!(
                        r#"{{"version":"0.2.0","dist":{{"tarball":"{base}/cdn/linux-x64-0.2.0.tgz","integrity":"{integrity_clone}"}}}}"#
                    ),
                )
            } else if path == "/cdn/linux-x64-0.2.0.tgz" {
                MockResponse::bytes(200, payload_clone.clone())
            } else {
                MockResponse::json(404, "{}")
            }
        });
        *mirror_url_holder.lock().unwrap() = mirror.base_url.clone();

        let endpoints = UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
        let release = ReleaseInfo {
            version: "0.2.0".to_string(),
            package_name: "@token-trace/linux-x64".to_string(),
            tarball_url: format!("{}/broken.tgz", primary.base_url),
            integrity,
            expected_sha512: expected_sha,
            source: RegistrySource::Primary,
        };

        let mut progress = Vec::new();
        let downloaded = download_and_verify_release(
            &fast_test_agent(),
            &endpoints,
            &release,
            MAX_TARBALL_BYTES,
            |done, total| progress.push((done, total)),
        )
        .expect("mirror tarball fallback succeeds");

        assert_eq!(downloaded, payload);
        assert_eq!(primary.hits(), 1);
        assert_eq!(mirror.hits(), 2, "mirror must serve /latest then tarball");
        assert!(progress.len() >= 3);
        for pair in progress.windows(2) {
            assert!(pair[0].0 <= pair[1].0);
        }
        assert_eq!(
            progress.last(),
            Some(&(payload.len() as u64, Some(payload.len() as u64)))
        );
    }

    #[test]
    fn oversized_tampered_and_bad_integrity_tarballs_abort_in_memory() {
        let payload = vec![0x42u8; 4096];
        let (good_integrity, good_sha) = sha512_integrity_for(&payload);

        // 1. Oversized Content-Length header aborts immediately.
        let oversized_cl = LoopbackMockServer::start(|_| {
            let mut r = MockResponse::bytes(200, vec![0u8; 16]);
            r.declared_content_length = Some(1024 * 1024);
            r
        });
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));
        let ep_cl = UpdaterEndpoints::for_loopback_test(&oversized_cl.base_url, &mirror.base_url);
        let rel_cl = ReleaseInfo {
            version: "0.2.0".to_string(),
            package_name: "@token-trace/win32-x64".to_string(),
            tarball_url: format!("{}/big.tgz", oversized_cl.base_url),
            integrity: good_integrity.clone(),
            expected_sha512: good_sha,
            source: RegistrySource::Primary,
        };
        let err_cl =
            download_and_verify_release(&fast_test_agent(), &ep_cl, &rel_cl, 2048, |_, _| {})
                .unwrap_err();
        assert!(err_cl.contains("超出安全上限"), "unexpected err: {err_cl}");
        assert_eq!(
            mirror.hits(),
            0,
            "oversized response must abort without retrying mirror"
        );

        // 2. Oversized streamed body without Content-Length aborts cleanly.
        let oversized_stream = LoopbackMockServer::start(|_| {
            let mut r = MockResponse::bytes(200, vec![0x11u8; 8192]);
            r.omit_content_length = true;
            r
        });
        let ep_stream =
            UpdaterEndpoints::for_loopback_test(&oversized_stream.base_url, &mirror.base_url);
        let rel_stream = ReleaseInfo {
            tarball_url: format!("{}/stream.tgz", oversized_stream.base_url),
            ..rel_cl.clone()
        };
        let err_stream = download_and_verify_release(
            &fast_test_agent(),
            &ep_stream,
            &rel_stream,
            2048,
            |_, _| {},
        )
        .unwrap_err();
        assert!(
            err_stream.contains("超出安全上限"),
            "unexpected err: {err_stream}"
        );

        // 3. Tampered `.tgz` bytes (1 flipped bit) fail SHA-512 verification in memory.
        let mut tampered = payload.clone();
        tampered[123] ^= 0x01;
        let tampered_srv =
            LoopbackMockServer::start(move |_| MockResponse::bytes(200, tampered.clone()));
        let ep_tamper =
            UpdaterEndpoints::for_loopback_test(&tampered_srv.base_url, &mirror.base_url);
        let rel_tamper = ReleaseInfo {
            tarball_url: format!("{}/tampered.tgz", tampered_srv.base_url),
            ..rel_cl.clone()
        };
        let err_tamper = download_and_verify_release(
            &fast_test_agent(),
            &ep_tamper,
            &rel_tamper,
            MAX_TARBALL_BYTES,
            |_, _| {},
        )
        .unwrap_err();
        assert!(
            err_tamper.contains("SHA-512"),
            "unexpected err: {err_tamper}"
        );

        // 4. Non-sha512 integrity rejects BEFORE making any HTTP request.
        let bad_integrity_srv = LoopbackMockServer::start(|_| MockResponse::bytes(200, vec![1, 2]));
        let ep_bad_int =
            UpdaterEndpoints::for_loopback_test(&bad_integrity_srv.base_url, &mirror.base_url);
        let rel_bad_int = ReleaseInfo {
            tarball_url: format!("{}/x.tgz", bad_integrity_srv.base_url),
            integrity: "sha1-deadbeef".to_string(),
            ..rel_cl
        };
        let err_bad_int = download_and_verify_release(
            &fast_test_agent(),
            &ep_bad_int,
            &rel_bad_int,
            MAX_TARBALL_BYTES,
            |_, _| {},
        )
        .unwrap_err();
        assert!(err_bad_int.contains("sha512"));
        assert_eq!(
            bad_integrity_srv.hits(),
            0,
            "invalid integrity metadata must abort before sending any HTTP download"
        );
    }

    fn write_ustar_entry(
        tar_buf: &mut Vec<u8>,
        path: &str,
        typeflag: u8,
        linkname: &str,
        mode: u32,
        data: &[u8],
    ) {
        let mut header = [0u8; 512];
        let name_bytes = path.as_bytes();
        assert!(name_bytes.len() <= 100, "test path too long: {path}");
        header[..name_bytes.len()].copy_from_slice(name_bytes);
        write_octal_field(&mut header[100..108], mode as u64);
        write_octal_field(&mut header[108..116], 0);
        write_octal_field(&mut header[116..124], 0);
        write_octal_field(&mut header[124..136], data.len() as u64);
        write_octal_field(&mut header[136..148], 1_700_000_000);
        header[148..156].fill(b' ');
        header[156] = typeflag;
        let link_bytes = linkname.as_bytes();
        assert!(
            link_bytes.len() <= 100,
            "test linkname too long: {linkname}"
        );
        header[157..157 + link_bytes.len()].copy_from_slice(link_bytes);
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");

        let checksum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        let chk_str = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(chk_str.as_bytes());

        tar_buf.extend_from_slice(&header);
        tar_buf.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            tar_buf.resize(tar_buf.len() + (512 - rem), 0);
        }
    }

    fn write_octal_field(field: &mut [u8], value: u64) {
        let width = field.len() - 1;
        let s = format!("{value:0width$o}");
        field[..width].copy_from_slice(&s.as_bytes()[..width]);
        field[width] = 0;
    }

    fn finish_tgz(mut tar_buf: Vec<u8>) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::GzEncoder;

        tar_buf.extend_from_slice(&[0u8; 1024]);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&tar_buf).expect("write tar to gzip");
        encoder.finish().expect("finish gzip")
    }

    #[test]
    fn valid_windows_macos_and_linux_tgz_payloads_extract_and_clean_up_on_drop() {
        let staging_root = tempfile::TempDir::new().expect("staging root");

        // 1. Windows payload
        let mut win_tar = Vec::new();
        write_ustar_entry(
            &mut win_tar,
            "package/bin/token-trace.exe",
            b'0',
            "",
            0o755,
            b"MZ-new-exe-v0.2.0",
        );
        let win_tgz = finish_tgz(win_tar);
        let (win_int, win_sha) = sha512_integrity_for(&win_tgz);
        let staged_win_dir = {
            let staged = extract_verified_tgz_to_staging(
                &win_tgz,
                &win_int,
                &win_sha,
                staging_root.path(),
                UpdaterPlatform::Windows,
                MAX_EXTRACTED_BYTES,
            )
            .expect("valid Windows tgz extracts");
            assert_eq!(staged.platform, UpdaterPlatform::Windows);
            assert!(staged.macos_app_bundle.is_none());
            assert_eq!(
                fs::read(&staged.executable_path).unwrap(),
                b"MZ-new-exe-v0.2.0"
            );
            staged.staging_dir().to_path_buf()
        };
        assert!(
            !staged_win_dir.exists(),
            "RAII guard must delete staging dir on drop"
        );

        // 2. macOS payload with `._*` AppleDouble sidecars and internal relative symlink
        let mut mac_tar = Vec::new();
        write_ustar_entry(
            &mut mac_tar,
            "package/._Token Trace.app",
            b'0',
            "",
            0o644,
            b"appledouble",
        );
        write_ustar_entry(
            &mut mac_tar,
            "package/Token Trace.app/Contents/._Info.plist",
            b'0',
            "",
            0o644,
            b"appledouble",
        );
        write_ustar_entry(
            &mut mac_tar,
            "package/Token Trace.app/Contents/Info.plist",
            b'0',
            "",
            0o644,
            b"<plist>0.2.0</plist>",
        );
        write_ustar_entry(
            &mut mac_tar,
            "package/Token Trace.app/Contents/MacOS/token-trace",
            b'0',
            "",
            0o755,
            b"macho-v0.2.0",
        );
        write_ustar_entry(
            &mut mac_tar,
            "package/Token Trace.app/Contents/Resources/icon.icns",
            b'0',
            "",
            0o644,
            b"icns-bytes",
        );
        write_ustar_entry(
            &mut mac_tar,
            "package/Token Trace.app/Contents/Resources/alias.icns",
            b'2',
            "icon.icns",
            0o777,
            b"",
        );
        let mac_tgz = finish_tgz(mac_tar);
        let (mac_int, mac_sha) = sha512_integrity_for(&mac_tgz);
        {
            let staged = extract_verified_tgz_to_staging(
                &mac_tgz,
                &mac_int,
                &mac_sha,
                staging_root.path(),
                UpdaterPlatform::MacOs,
                MAX_EXTRACTED_BYTES,
            )
            .expect("valid macOS tgz extracts");
            let bundle = staged.macos_app_bundle.as_ref().expect("bundle path");
            assert!(bundle.join("Contents/Info.plist").is_file());
            assert!(!bundle.join("Contents/._Info.plist").exists());
            assert!(
                !staged
                    .staging_dir()
                    .join("package/._Token Trace.app")
                    .exists()
            );
            assert_eq!(fs::read(&staged.executable_path).unwrap(), b"macho-v0.2.0");
            assert!(bundle.join("Contents/Resources/alias.icns").exists());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&staged.executable_path)
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o755);
                let alias_meta =
                    fs::symlink_metadata(bundle.join("Contents/Resources/alias.icns")).unwrap();
                assert!(alias_meta.file_type().is_symlink());
            }
        }

        // 3. Linux payload (enforces 0755 on Unix)
        let mut lin_tar = Vec::new();
        write_ustar_entry(
            &mut lin_tar,
            "package/bin/token-trace",
            b'0',
            "",
            0o644,
            b"ELF-v0.2.0",
        );
        let lin_tgz = finish_tgz(lin_tar);
        let (lin_int, lin_sha) = sha512_integrity_for(&lin_tgz);
        {
            let staged = extract_verified_tgz_to_staging(
                &lin_tgz,
                &lin_int,
                &lin_sha,
                staging_root.path(),
                UpdaterPlatform::Linux,
                MAX_EXTRACTED_BYTES,
            )
            .expect("valid Linux tgz extracts");
            assert_eq!(fs::read(&staged.executable_path).unwrap(), b"ELF-v0.2.0");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&staged.executable_path)
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o755);
            }
        }

        assert_eq!(
            fs::read_dir(staging_root.path()).unwrap().count(),
            0,
            "all temporary staging directories must be removed after drop"
        );
    }

    #[test]
    fn hostile_tar_slip_special_entries_escaping_symlinks_and_bad_sha_leave_zero_files() {
        let staging_root = tempfile::TempDir::new().expect("staging root");

        // 0. Bad SHA-512 aborts BEFORE creating any staging directory.
        let mut good_tar = Vec::new();
        write_ustar_entry(
            &mut good_tar,
            "package/bin/token-trace.exe",
            b'0',
            "",
            0o755,
            b"ok",
        );
        let good_tgz = finish_tgz(good_tar);
        let (wrong_int, wrong_sha) = sha512_integrity_for(b"different-bytes");
        assert!(
            extract_verified_tgz_to_staging(
                &good_tgz,
                &wrong_int,
                &wrong_sha,
                staging_root.path(),
                UpdaterPlatform::Windows,
                MAX_EXTRACTED_BYTES,
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(staging_root.path()).unwrap().count(), 0);

        // Hostile tar entries that MUST all fail and clean up completely.
        let hostile_cases: Vec<(&str, u8, &str)> = vec![
            ("package/../../escape.exe", b'0', ""),
            ("/etc/passwd", b'0', ""),
            ("C:/Windows/evil.exe", b'0', ""),
            (r"package\..\evil.exe", b'0', ""),
            ("not-package/bin/token-trace.exe", b'0', ""),
            ("package/bin/hardlink", b'1', "package/bin/token-trace.exe"),
            ("package/bin/fifo", b'6', ""),
            ("package/bin/escape_link", b'2', "../../../outside.txt"),
            ("package/bin/abs_link", b'2', "/etc/hosts"),
        ];

        for (entry_path, typeflag, linkname) in hostile_cases {
            let mut tar_buf = Vec::new();
            // Include a valid file first to confirm partial extraction is ALSO cleaned up!
            write_ustar_entry(
                &mut tar_buf,
                "package/bin/token-trace.exe",
                b'0',
                "",
                0o755,
                b"legit",
            );
            write_ustar_entry(
                &mut tar_buf,
                entry_path,
                typeflag,
                linkname,
                0o644,
                if typeflag == b'0' { b"evil" } else { b"" },
            );
            let tgz = finish_tgz(tar_buf);
            let (integrity, sha) = sha512_integrity_for(&tgz);
            let res = extract_verified_tgz_to_staging(
                &tgz,
                &integrity,
                &sha,
                staging_root.path(),
                UpdaterPlatform::Windows,
                MAX_EXTRACTED_BYTES,
            );
            assert!(
                res.is_err(),
                "hostile entry ({entry_path:?}, type={}, link={linkname:?}) must be rejected",
                typeflag as char
            );
            assert_eq!(
                fs::read_dir(staging_root.path()).unwrap().count(),
                0,
                "failed extraction for {entry_path:?} must remove all staged files"
            );
        }

        // Unpacked size cap enforcement.
        let mut big_tar = Vec::new();
        write_ustar_entry(
            &mut big_tar,
            "package/bin/token-trace.exe",
            b'0',
            "",
            0o755,
            &vec![0x5Au8; 4096],
        );
        let big_tgz = finish_tgz(big_tar);
        let (big_int, big_sha) = sha512_integrity_for(&big_tgz);
        let err = extract_verified_tgz_to_staging(
            &big_tgz,
            &big_int,
            &big_sha,
            staging_root.path(),
            UpdaterPlatform::Windows,
            1024,
        )
        .unwrap_err();
        assert!(err.contains("超出安全上限"), "unexpected err: {err}");
        assert_eq!(fs::read_dir(staging_root.path()).unwrap().count(), 0);
    }

    struct RecordingLauncher {
        launched: Mutex<Vec<RelaunchTarget>>,
    }

    impl RecordingLauncher {
        fn new() -> Self {
            Self {
                launched: Mutex::new(Vec::new()),
            }
        }

        fn targets(&self) -> Vec<RelaunchTarget> {
            self.launched.lock().unwrap().clone()
        }
    }

    impl ProcessLauncher for RecordingLauncher {
        fn launch(&self, target: &RelaunchTarget) -> Result<(), String> {
            self.launched.lock().unwrap().push(target.clone());
            Ok(())
        }
    }

    fn build_windows_tgz(exe_bytes: &[u8]) -> (Vec<u8>, String, [u8; 64]) {
        let mut tar_buf = Vec::new();
        write_ustar_entry(
            &mut tar_buf,
            "package/bin/token-trace.exe",
            b'0',
            "",
            0o755,
            exe_bytes,
        );
        let tgz = finish_tgz(tar_buf);
        let (integrity, sha) = sha512_integrity_for(&tgz);
        (tgz, integrity, sha)
    }

    fn build_macos_tgz(exe_bytes: &[u8], plist_bytes: &[u8]) -> (Vec<u8>, String, [u8; 64]) {
        let mut tar_buf = Vec::new();
        write_ustar_entry(
            &mut tar_buf,
            "package/Token Trace.app/Contents/Info.plist",
            b'0',
            "",
            0o644,
            plist_bytes,
        );
        write_ustar_entry(
            &mut tar_buf,
            "package/Token Trace.app/Contents/._Info.plist",
            b'0',
            "",
            0o644,
            b"sidecar",
        );
        write_ustar_entry(
            &mut tar_buf,
            "package/Token Trace.app/Contents/MacOS/token-trace",
            b'0',
            "",
            0o755,
            exe_bytes,
        );
        let tgz = finish_tgz(tar_buf);
        let (integrity, sha) = sha512_integrity_for(&tgz);
        (tgz, integrity, sha)
    }

    fn build_linux_tgz(exe_bytes: &[u8]) -> (Vec<u8>, String, [u8; 64]) {
        let mut tar_buf = Vec::new();
        write_ustar_entry(
            &mut tar_buf,
            "package/bin/token-trace",
            b'0',
            "",
            0o755,
            exe_bytes,
        );
        let tgz = finish_tgz(tar_buf);
        let (integrity, sha) = sha512_integrity_for(&tgz);
        (tgz, integrity, sha)
    }

    #[test]
    fn windows_writable_hot_swap_rotates_old_and_rolls_back_on_move_failure() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let app_dir = temp.path().join("Programs").join("Token Trace");
        let staging_root = temp.path().join("stage");
        fs::create_dir_all(&app_dir).unwrap();

        let current_exe = app_dir.join("token-trace.exe");
        let stale_old = old_executable_path(&current_exe);
        fs::write(&current_exe, b"old-v0.1.1").unwrap();
        fs::write(&stale_old, b"ancient-v0.1.0").unwrap();

        let (tgz, integrity, sha) = build_windows_tgz(b"new-v0.2.0");
        let staged = extract_verified_tgz_to_staging(
            &tgz,
            &integrity,
            &sha,
            &staging_root,
            UpdaterPlatform::Windows,
            MAX_EXTRACTED_BYTES,
        )
        .unwrap();
        let staged_dir = staged.staging_dir().to_path_buf();

        let launcher = Arc::new(RecordingLauncher::new());
        let ctx = UpdateApplyContext {
            current_exe: current_exe.clone(),
            platform: UpdaterPlatform::Windows,
            staging_root: staging_root.clone(),
            install_paths: InstallPaths::for_test_root(temp.path()),
            install_options: InstallOptions {
                quiet: true,
                run_macos_codesign: false,
            },
            launcher: launcher.clone(),
        };

        let outcome = apply_staged_update(staged, &ctx).expect("Windows hot-swap succeeds");
        assert!(!outcome.used_desktop_install_fallback);
        assert_eq!(
            outcome.target,
            RelaunchTarget::Executable(current_exe.clone())
        );
        assert_eq!(fs::read(&current_exe).unwrap(), b"new-v0.2.0");
        assert_eq!(fs::read(&stale_old).unwrap(), b"old-v0.1.1");
        assert!(!staged_dir.exists(), "staging dir cleaned up before launch");
        assert_eq!(
            launcher.targets(),
            vec![RelaunchTarget::Executable(current_exe.clone())]
        );

        // Rollback test: simulated failure moving staged sibling into `current_exe`.
        let staged_tmp = app_dir.join(".failing-new.exe.tmp");
        fs::write(&staged_tmp, b"corrupt-v0.3.0").unwrap();
        let err = swap_windows_exe_with_mover(&current_exe, &staged_tmp, |_, _| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated move failure",
            ))
        })
        .unwrap_err();
        assert!(err.contains("回滚"));
        assert_eq!(
            fs::read(&current_exe).unwrap(),
            b"new-v0.2.0",
            "original executable must be restored on rollback"
        );
        assert!(
            !staged_tmp.exists(),
            "temporary sibling file must be removed"
        );
    }

    #[test]
    fn macos_writable_bundle_hot_swap_and_rollback_work_hermetically() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let apps_dir = temp.path().join("Applications");
        let target_bundle = apps_dir.join("Token Trace.app");
        let target_macos_dir = target_bundle.join("Contents").join("MacOS");
        fs::create_dir_all(&target_macos_dir).unwrap();
        fs::write(
            target_bundle.join("Contents").join("Info.plist"),
            b"<plist>0.1.1</plist>",
        )
        .unwrap();
        let current_exe = target_macos_dir.join("token-trace");
        fs::write(&current_exe, b"macho-0.1.1").unwrap();

        let staging_root = temp.path().join("stage");
        let (tgz, integrity, sha) = build_macos_tgz(b"macho-0.2.0", b"<plist>0.2.0</plist>");
        let staged = extract_verified_tgz_to_staging(
            &tgz,
            &integrity,
            &sha,
            &staging_root,
            UpdaterPlatform::MacOs,
            MAX_EXTRACTED_BYTES,
        )
        .unwrap();

        let launcher = Arc::new(RecordingLauncher::new());
        let ctx = UpdateApplyContext {
            current_exe: current_exe.clone(),
            platform: UpdaterPlatform::MacOs,
            staging_root: staging_root.clone(),
            install_paths: InstallPaths::for_test_root(temp.path()),
            install_options: InstallOptions {
                quiet: true,
                run_macos_codesign: false,
            },
            launcher: launcher.clone(),
        };

        let outcome = apply_staged_update(staged, &ctx).expect("macOS bundle hot-swap succeeds");
        assert!(!outcome.used_desktop_install_fallback);
        assert_eq!(
            outcome.target,
            RelaunchTarget::MacOsBundle(target_bundle.clone())
        );
        assert_eq!(fs::read(&current_exe).unwrap(), b"macho-0.2.0");
        assert_eq!(
            fs::read(target_bundle.join("Contents").join("Info.plist")).unwrap(),
            b"<plist>0.2.0</plist>"
        );
        assert!(!target_bundle.join("Contents").join("._Info.plist").exists());
        assert_eq!(
            launcher.targets(),
            vec![RelaunchTarget::MacOsBundle(target_bundle.clone())]
        );

        // Verify no leftover backup/updating dirs remain in Applications.
        let remaining_entries: Vec<_> = fs::read_dir(&apps_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining_entries, vec!["Token Trace.app".to_string()]);

        // Rollback test for macOS bundle swap.
        let updating = apps_dir.join(".Token Trace.app.updating-fail");
        fs::create_dir_all(&updating).unwrap();
        let err = swap_macos_bundle_with_mover(&target_bundle, &updating, |_, _| {
            Err(io::Error::other("simulated bundle swap failure"))
        })
        .unwrap_err();
        assert!(err.contains("回滚"));
        assert_eq!(fs::read(&current_exe).unwrap(), b"macho-0.2.0");
        assert!(!updating.exists());
    }

    #[test]
    fn linux_writable_hot_swap_atomically_replaces_binary_and_launches() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let bin_dir = temp.path().join("local-bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let current_exe = bin_dir.join("token-trace");
        fs::write(&current_exe, b"elf-0.1.1").unwrap();

        let staging_root = temp.path().join("stage");
        let (tgz, integrity, sha) = build_linux_tgz(b"elf-0.2.0");
        let staged = extract_verified_tgz_to_staging(
            &tgz,
            &integrity,
            &sha,
            &staging_root,
            UpdaterPlatform::Linux,
            MAX_EXTRACTED_BYTES,
        )
        .unwrap();

        let launcher = Arc::new(RecordingLauncher::new());
        let ctx = UpdateApplyContext {
            current_exe: current_exe.clone(),
            platform: UpdaterPlatform::Linux,
            staging_root,
            install_paths: InstallPaths::for_test_root(temp.path()),
            install_options: InstallOptions {
                quiet: true,
                run_macos_codesign: false,
            },
            launcher: launcher.clone(),
        };

        let outcome = apply_staged_update(staged, &ctx).expect("Linux hot-swap succeeds");
        assert!(!outcome.used_desktop_install_fallback);
        assert_eq!(
            outcome.target,
            RelaunchTarget::Executable(current_exe.clone())
        );
        assert_eq!(fs::read(&current_exe).unwrap(), b"elf-0.2.0");
        assert_eq!(
            launcher.targets(),
            vec![RelaunchTarget::Executable(current_exe.clone())]
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&current_exe).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn npx_cache_and_unwritable_locations_fall_back_to_native_desktop_install() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let install_paths = InstallPaths::for_test_root(temp.path());
        let staging_root = temp.path().join("stage");

        // 1. Current host platform `_npx` cache fallback delegates to `install_with_paths`.
        {
            let host_platform = UpdaterPlatform::current();
            let (tgz, integrity, sha, npx_exe) = match host_platform {
                UpdaterPlatform::Windows => {
                    let (t, i, s) = build_windows_tgz(b"win-npx-v0.2.0");
                    let p = temp
                        .path()
                        .join("_npx")
                        .join("hash1")
                        .join("token-trace.exe");
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(&p, b"old-npx").unwrap();
                    (t, i, s, p)
                }
                UpdaterPlatform::MacOs => {
                    let (t, i, s) = build_macos_tgz(b"mac-npx-v0.2.0", b"<plist>0.2.0</plist>");
                    let p = temp
                        .path()
                        .join("_npx")
                        .join("hash1")
                        .join("Token Trace.app")
                        .join("Contents")
                        .join("MacOS")
                        .join("token-trace");
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(&p, b"old-npx").unwrap();
                    (t, i, s, p)
                }
                UpdaterPlatform::Linux => {
                    let (t, i, s) = build_linux_tgz(b"lin-npx-v0.2.0");
                    let p = temp.path().join("_npx").join("hash1").join("token-trace");
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(&p, b"old-npx").unwrap();
                    (t, i, s, p)
                }
            };
            let staged = extract_verified_tgz_to_staging(
                &tgz,
                &integrity,
                &sha,
                &staging_root,
                host_platform,
                MAX_EXTRACTED_BYTES,
            )
            .unwrap();
            let launcher = Arc::new(RecordingLauncher::new());
            let ctx = UpdateApplyContext {
                current_exe: npx_exe,
                platform: host_platform,
                staging_root: staging_root.clone(),
                install_paths: install_paths.clone(),
                install_options: InstallOptions {
                    quiet: true,
                    run_macos_codesign: false,
                },
                launcher: launcher.clone(),
            };
            let outcome = apply_staged_update(staged, &ctx).expect("host _npx fallback succeeds");
            assert!(outcome.used_desktop_install_fallback);
            assert_eq!(launcher.targets(), vec![outcome.target.clone()]);
            #[cfg(windows)]
            {
                assert_eq!(
                    outcome.target,
                    RelaunchTarget::Executable(install_paths.windows_exe_path())
                );
                assert!(install_paths.windows_exe_path().is_file());
                assert!(install_paths.windows_start_menu_shortcut_path().is_file());
                assert!(install_paths.windows_desktop_shortcut_path().is_file());
                assert_eq!(
                    fs::read(install_paths.windows_exe_path()).unwrap(),
                    b"win-npx-v0.2.0"
                );
            }
        }

        // 2. Cross-OS macOS `_npx` fallback (also exercises user `~/Applications` fallback when
        //    system `/Applications` directory is absent/unwritable).
        {
            let (tgz, integrity, sha) = build_macos_tgz(b"mac-v0.2.0", b"<plist>0.2.0</plist>");
            let staged = extract_verified_tgz_to_staging(
                &tgz,
                &integrity,
                &sha,
                &staging_root,
                UpdaterPlatform::MacOs,
                MAX_EXTRACTED_BYTES,
            )
            .unwrap();
            let launcher = Arc::new(RecordingLauncher::new());
            let ctx = UpdateApplyContext {
                current_exe: temp.path().join("_npx").join("abc").join("token-trace"),
                platform: UpdaterPlatform::MacOs,
                staging_root: staging_root.clone(),
                install_paths: install_paths.clone(),
                install_options: InstallOptions {
                    quiet: true,
                    run_macos_codesign: false,
                },
                launcher: launcher.clone(),
            };
            let outcome = apply_staged_update(staged, &ctx).expect("macOS _npx fallback");
            assert!(outcome.used_desktop_install_fallback);
            assert!(outcome.used_user_applications_fallback);
            assert_eq!(
                outcome.target,
                RelaunchTarget::MacOsBundle(install_paths.macos_user_app_path())
            );
            assert_eq!(
                launcher.targets(),
                vec![RelaunchTarget::MacOsBundle(
                    install_paths.macos_user_app_path()
                )]
            );
        }

        // 3. Cross-OS Linux unwritable parent fallback installs XDG binary + `.desktop` + icon.
        {
            let (tgz, integrity, sha) = build_linux_tgz(b"linux-v0.2.0");
            let staged = extract_verified_tgz_to_staging(
                &tgz,
                &integrity,
                &sha,
                &staging_root,
                UpdaterPlatform::Linux,
                MAX_EXTRACTED_BYTES,
            )
            .unwrap();
            let launcher = Arc::new(RecordingLauncher::new());
            let unwritable_exe = temp
                .path()
                .join("nonexistent-readonly-dir")
                .join("token-trace");
            let ctx = UpdateApplyContext {
                current_exe: unwritable_exe,
                platform: UpdaterPlatform::Linux,
                staging_root,
                install_paths: install_paths.clone(),
                install_options: InstallOptions {
                    quiet: true,
                    run_macos_codesign: false,
                },
                launcher: launcher.clone(),
            };
            let outcome = apply_staged_update(staged, &ctx).expect("Linux unwritable fallback");
            assert!(outcome.used_desktop_install_fallback);
            assert_eq!(
                outcome.target,
                RelaunchTarget::Executable(install_paths.linux_exe_path())
            );
            assert!(install_paths.linux_desktop_entry_path().is_file());
            assert!(install_paths.linux_icon_path().is_file());
            assert_eq!(
                launcher.targets(),
                vec![RelaunchTarget::Executable(install_paths.linux_exe_path())]
            );
        }
    }

    #[test]
    fn end_to_end_loopback_download_verify_stage_hot_swap_and_mock_relaunch() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let app_dir = temp.path().join("install");
        fs::create_dir_all(&app_dir).unwrap();
        let current_exe = app_dir.join("token-trace.exe");
        fs::write(&current_exe, b"old-v0.1.1").unwrap();

        let (tgz, integrity, sha) = build_windows_tgz(b"fresh-v0.2.0-binary");
        let tgz_for_srv = tgz.clone();
        let primary = LoopbackMockServer::start(move |path| {
            if path == "/win32-x64-0.2.0.tgz" {
                MockResponse::bytes(200, tgz_for_srv.clone())
            } else {
                MockResponse::json(404, "{}")
            }
        });
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));
        let endpoints = UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);
        let release = ReleaseInfo {
            version: "0.2.0".to_string(),
            package_name: "@token-trace/win32-x64".to_string(),
            tarball_url: format!("{}/win32-x64-0.2.0.tgz", primary.base_url),
            integrity,
            expected_sha512: sha,
            source: RegistrySource::Primary,
        };

        let launcher = Arc::new(RecordingLauncher::new());
        let ctx = UpdateApplyContext {
            current_exe: current_exe.clone(),
            platform: UpdaterPlatform::Windows,
            staging_root: temp.path().join("stage"),
            install_paths: InstallPaths::for_test_root(temp.path()),
            install_options: InstallOptions {
                quiet: true,
                run_macos_codesign: false,
            },
            launcher: launcher.clone(),
        };

        let mut progress_seen = Vec::new();
        let mut verifying_called = false;
        let outcome = download_verify_and_apply_release(
            &fast_test_agent(),
            &endpoints,
            &release,
            &ctx,
            MAX_TARBALL_BYTES,
            |done, total| progress_seen.push((done, total)),
            || verifying_called = true,
        )
        .expect("end-to-end update succeeds");

        assert!(verifying_called);
        assert!(!progress_seen.is_empty());
        assert_eq!(
            outcome.target,
            RelaunchTarget::Executable(current_exe.clone())
        );
        assert_eq!(fs::read(&current_exe).unwrap(), b"fresh-v0.2.0-binary");
        assert_eq!(
            launcher.targets(),
            vec![RelaunchTarget::Executable(current_exe)]
        );
    }

    #[test]
    fn cooldown_and_auto_check_preference_evaluation() {
        let now_ms = 1_765_000_000_000i64;
        let mut settings = AppSettings::default();
        assert!(settings.auto_check_updates);
        assert_eq!(settings.last_update_check_ms, None);

        // Absent last_update_check_ms -> due immediately.
        assert!(should_run_auto_update_check(&settings, now_ms));

        // Within 6-hour cooldown (1 ms short of 6h) -> skipped.
        settings.last_update_check_ms = Some(now_ms - AUTO_UPDATE_COOLDOWN_MS + 1);
        assert!(!should_run_auto_update_check(&settings, now_ms));

        // At exact 6-hour boundary -> due again.
        settings.last_update_check_ms = Some(now_ms - AUTO_UPDATE_COOLDOWN_MS);
        assert!(should_run_auto_update_check(&settings, now_ms));

        // Disabled auto_check_updates -> always skipped regardless of timestamp.
        settings.auto_check_updates = false;
        settings.last_update_check_ms = None;
        assert!(!should_run_auto_update_check(&settings, now_ms));
    }

    #[test]
    fn deferred_post_snapshot_scheduling_manual_bypass_and_headless_inertness() {
        use crate::state::TokenTraceApp;
        use token_trace_core::AnalyticsSnapshot;
        use token_trace_engine::load_settings_from;

        let temp = tempfile::TempDir::new().expect("temp dir");
        let (tgz, integrity, _) = build_windows_tgz(b"v0.2.0-bytes");
        let tgz_hits = Arc::new(AtomicUsize::new(0));
        let tgz_hits_srv = Arc::clone(&tgz_hits);
        let tgz_clone = tgz.clone();
        let int_clone = integrity.clone();

        let base_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let base_for_srv = Arc::clone(&base_holder);
        let primary = LoopbackMockServer::start(move |path| {
            if path == "/@token-trace/win32-x64/latest" {
                let base = base_for_srv.lock().unwrap().clone();
                MockResponse::json(
                    200,
                    format!(
                        r#"{{"version":"0.2.0","dist":{{"tarball":"{base}/pkg.tgz","integrity":"{int_clone}"}}}}"#
                    ),
                )
            } else if path == "/pkg.tgz" {
                tgz_hits_srv.fetch_add(1, Ordering::SeqCst);
                MockResponse::bytes(200, tgz_clone.clone())
            } else {
                MockResponse::json(404, "{}")
            }
        });
        *base_holder.lock().unwrap() = primary.base_url.clone();
        let mirror = LoopbackMockServer::start(|_| MockResponse::json(500, "{}"));
        let endpoints = UpdaterEndpoints::for_loopback_test(&primary.base_url, &mirror.base_url);

        let now_ms = 1_765_000_000_000i64;

        // 1. Headless `TokenTraceApp::with_snapshot` has `live_engine_enabled == false`, so
        //    automatic startup scheduling MUST remain completely inert (zero HTTP hits).
        {
            let settings_path = temp.path().join("headless-settings.json");
            let mut app = TokenTraceApp::with_snapshot(
                Arc::new(AnalyticsSnapshot::default()),
                AppSettings::default(),
                settings_path,
                Some(now_ms),
            );
            app.updater.config_mut().endpoints = endpoints.clone();
            app.updater.config_mut().package_name = Some("@token-trace/win32-x64".to_string());
            app.updater.config_mut().running_version = "0.1.1".to_string();

            assert!(!app.maybe_schedule_startup_auto_update());
            assert_eq!(app.update_state, UpdateUiState::Idle);
            assert_eq!(primary.hits(), 0);
            assert_eq!(tgz_hits.load(Ordering::SeqCst), 0);
        }

        // 2. Live desktop app defers check strictly until AFTER initial snapshot arrives,
        //    persists `last_update_check_ms`, wakes UI, and NEVER downloads `.tgz` automatically.
        {
            let settings_path = temp.path().join("live-settings.json");
            let mut app = TokenTraceApp::with_snapshot(
                Arc::new(AnalyticsSnapshot::default()),
                AppSettings::default(),
                settings_path.clone(),
                Some(now_ms),
            );
            app.live_engine_enabled = true;
            app.has_received_snapshot = false;
            app.auto_update_startup_checked = false;
            app.updater.config_mut().endpoints = endpoints.clone();
            app.updater.config_mut().package_name = Some("@token-trace/win32-x64".to_string());
            app.updater.config_mut().running_version = "0.1.1".to_string();

            let wake_count = Arc::new(AtomicUsize::new(0));
            let wake_clone = Arc::clone(&wake_count);
            app.updater.set_wake_callback(Arc::new(move || {
                wake_clone.fetch_add(1, Ordering::SeqCst);
            }));

            // Before initial snapshot arrives -> MUST NOT schedule!
            assert!(!app.maybe_schedule_startup_auto_update());
            assert!(!app.auto_update_startup_checked);
            assert_eq!(primary.hits(), 0);

            // Initial snapshot arrives -> now scheduling runs once asynchronously!
            app.apply_snapshot(Arc::new(AnalyticsSnapshot::default()));
            assert!(app.maybe_schedule_startup_auto_update());
            assert!(app.auto_update_startup_checked);
            assert_eq!(app.settings.last_update_check_ms, Some(now_ms));
            assert_eq!(
                load_settings_from(&settings_path).last_update_check_ms,
                Some(now_ms)
            );

            // Wait for background metadata check event.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                app.poll_updater_events();
                if matches!(app.update_state, UpdateUiState::Available(_)) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                matches!(app.update_state, UpdateUiState::Available(ref r) if r.version == "0.2.0"),
                "expected Available(0.2.0), got {:?}",
                app.update_state
            );
            assert!(wake_count.load(Ordering::SeqCst) >= 1);
            assert_eq!(
                tgz_hits.load(Ordering::SeqCst),
                0,
                "automatic check MUST NEVER download `.tgz` before user confirmation"
            );

            // Subsequent calls within the same process do not re-trigger startup check.
            assert!(!app.maybe_schedule_startup_auto_update());
        }

        // 3. Within 6h cooldown or when `auto_check_updates == false`, startup check skips,
        //    but manual check bypasses BOTH and persists the updated timestamp!
        {
            let settings_path = temp.path().join("cooldown-settings.json");
            let settings = AppSettings {
                auto_check_updates: false,
                last_update_check_ms: Some(now_ms - 60_000),
                ..Default::default()
            };
            let mut app = TokenTraceApp::with_snapshot(
                Arc::new(AnalyticsSnapshot::default()),
                settings,
                settings_path.clone(),
                Some(now_ms),
            );
            app.live_engine_enabled = true;
            app.has_received_snapshot = true;
            app.auto_update_startup_checked = false;
            app.updater.config_mut().endpoints = endpoints.clone();
            app.updater.config_mut().package_name = Some("@token-trace/win32-x64".to_string());
            app.updater.config_mut().running_version = "0.1.1".to_string();

            let hits_before = primary.hits();
            assert!(!app.maybe_schedule_startup_auto_update());
            assert_eq!(primary.hits(), hits_before);

            // Manual check bypasses cooldown AND disabled toggle.
            assert!(app.trigger_manual_update_check());
            assert_eq!(app.settings.last_update_check_ms, Some(now_ms));
            assert_eq!(
                load_settings_from(&settings_path).last_update_check_ms,
                Some(now_ms)
            );

            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                app.poll_updater_events();
                if matches!(app.update_state, UpdateUiState::Available(_)) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(matches!(app.update_state, UpdateUiState::Available(_)));
            assert_eq!(tgz_hits.load(Ordering::SeqCst), 0);

            // Now simulate explicit user confirmation -> downloads `.tgz`, hot-swaps, sets `restart_requested`!
            let install_dir = temp.path().join("live-app");
            fs::create_dir_all(&install_dir).unwrap();
            let current_exe = install_dir.join("token-trace.exe");
            fs::write(&current_exe, b"old-exe").unwrap();
            let launcher = Arc::new(RecordingLauncher::new());
            app.updater.config_mut().apply_context = Some(UpdateApplyContext {
                current_exe: current_exe.clone(),
                platform: UpdaterPlatform::Windows,
                staging_root: temp.path().join("stage-ctl"),
                install_paths: InstallPaths::for_test_root(temp.path()),
                install_options: InstallOptions {
                    quiet: true,
                    run_macos_codesign: false,
                },
                launcher: launcher.clone(),
            });

            assert!(app.trigger_confirmed_update_download());
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                app.poll_updater_events();
                if app.restart_requested {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(app.restart_requested);
            assert_eq!(tgz_hits.load(Ordering::SeqCst), 1);
            assert_eq!(fs::read(&current_exe).unwrap(), b"v0.2.0-bytes");
            assert_eq!(
                launcher.targets(),
                vec![RelaunchTarget::Executable(current_exe)]
            );
        }
    }
}
