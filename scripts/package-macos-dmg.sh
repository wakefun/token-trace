#!/usr/bin/env bash
set -euo pipefail

export COPYFILE_DISABLE=1

if [[ "$#" -ne 4 && "$#" -ne 5 ]]; then
  echo "Usage: $0 <target-triple> <expected-lipo-arch: x86_64|arm64> <binary-path> <output-dmg-path> [output-app-tar-gz]" >&2
  exit 1
fi

target_triple="$1"
expected_arch="$2"
binary_path="$3"
output_dmg="$4"
output_app_tgz="${5:-}"

case "${expected_arch}" in
  x86_64|arm64) ;;
  *)
    echo "ERROR: expected_arch must be 'x86_64' or 'arm64', got '${expected_arch}'" >&2
    exit 1
    ;;
esac

if [[ ! -f "${binary_path}" ]]; then
  echo "ERROR: compiled binary not found: ${binary_path}" >&2
  exit 1
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/.." && pwd)"
manifest_path="${repo_root}/Cargo.toml"
build_app_script="${script_dir}/build-macos-app.sh"

if [[ ! -f "${manifest_path}" ]]; then
  echo "ERROR: Cargo.toml not found at ${manifest_path}" >&2
  exit 1
fi

if [[ ! -f "${build_app_script}" ]]; then
  echo "ERROR: Shared macOS bundle script not found at ${build_app_script}" >&2
  exit 1
fi

tmp_base="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
tmp_base="${tmp_base%/}"
work_dir="$(mktemp -d "${tmp_base}/token-trace-dmg-${target_triple}.XXXXXX")"
mount_dir=""
mounted=0
cleanup_done=0

detach_dmg() {
  if [[ "${mounted}" -eq 1 && -n "${mount_dir}" ]]; then
    if hdiutil detach "${mount_dir}" >/dev/null 2>&1; then
      mounted=0
    else
      sleep 1
      if hdiutil detach "${mount_dir}" >/dev/null 2>&1; then
        mounted=0
      else
        echo "Normal hdiutil detach failed for ${mount_dir}; retrying with -force..." >&2
        sleep 1
        if hdiutil detach -force "${mount_dir}" >/dev/null 2>&1; then
          mounted=0
        fi
      fi
    fi
  fi
}

cleanup() {
  local status=$?
  if [[ "${cleanup_done}" -eq 1 ]]; then
    return "${status}"
  fi
  cleanup_done=1
  detach_dmg || true
  if [[ -n "${work_dir}" && -d "${work_dir}" ]]; then
    rm -rf "${work_dir}" || true
  fi
  return "${status}"
}

trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "=== Packaging Token Trace.app for ${target_triple} (${expected_arch}) ==="

dmg_stage="${work_dir}/dmg-stage"
app_bundle="${dmg_stage}/Token Trace.app"
mkdir -p "${dmg_stage}"

# Assemble, Retina-icon, xattr-scrub, and ad-hoc sign Token Trace.app once
bash "${build_app_script}" \
  "${target_triple}" \
  "${expected_arch}" \
  "${binary_path}" \
  "${app_bundle}"

# Resolve workspace version independently to verify mounted Info.plist parity
metadata_json="${work_dir}/cargo-metadata.json"
cargo metadata --no-deps --format-version 1 --manifest-path "${manifest_path}" > "${metadata_json}"
workspace_version="$(python3 - "${metadata_json}" <<'PY'
import json
import sys

with open(sys.argv[1], "r", encoding="utf-8") as fh:
    metadata = json.load(fh)

for pkg in metadata.get("packages", []):
    if pkg.get("name") == "token-trace":
        version = pkg.get("version")
        if version and isinstance(version, str):
            print(version)
            raise SystemExit(0)

raise SystemExit("Failed to resolve 'token-trace' version from cargo metadata")
PY
)"

# Optionally export the exact assembled and ad-hoc signed Token Trace.app BEFORE adding the
# DMG Applications drag-and-drop symlink so @token-trace/darwin-<arch> gets the identical bundle.
if [[ -n "${output_app_tgz}" ]]; then
  mkdir -p "$(dirname "${output_app_tgz}")"
  rm -f "${output_app_tgz}"
  COPYFILE_DISABLE=1 tar -C "${dmg_stage}" -czf "${output_app_tgz}" "Token Trace.app"

  python3 - "${output_app_tgz}" <<'PY'
import sys
import tarfile

tgz_path = sys.argv[1]
required_files = {
    "Token Trace.app/Contents/Info.plist",
    "Token Trace.app/Contents/PkgInfo",
    "Token Trace.app/Contents/Resources/AppIcon.icns",
    "Token Trace.app/Contents/MacOS/token-trace",
    "Token Trace.app/Contents/_CodeSignature/CodeResources",
}
found = {}

with tarfile.open(tgz_path, "r:gz") as tf:
    for member in tf.getmembers():
        name = member.name.lstrip("./").rstrip("/")
        if not name:
            continue
        segs = name.split("/")
        if any(seg.startswith("._") for seg in segs):
            raise SystemExit(f"ERROR: Found AppleDouble entry in {tgz_path}: {member.name}")
        if segs[0] == "Applications":
            raise SystemExit(f"ERROR: Unexpected Applications entry in {tgz_path}: {member.name}")
        found[name] = member

missing = sorted(required_files - set(found.keys()))
if missing:
    raise SystemExit(f"ERROR: Missing required bundle entries in {tgz_path}: {missing}")

exe_member = found["Token Trace.app/Contents/MacOS/token-trace"]
exe_mode = exe_member.mode & 0o777
if exe_mode != 0o755:
    raise SystemExit(
        f"ERROR: Expected mode 0755 on Contents/MacOS/token-trace in {tgz_path}, got 0{exe_mode:o}"
    )

print(
    f"Verified exported npm bundle archive {tgz_path} "
    f"({len(found)} entries, Contents/MacOS/token-trace mode=0{exe_mode:o}, zero AppleDouble sidecars)"
)
PY
fi

# Stage Applications drag-and-drop symlink after exporting the npm tarball (avoids touching /Applications)
ln -s /Applications "${dmg_stage}/Applications"

staged_sidecars="$(find "${dmg_stage}" -name '._*' -print)"
if [[ -n "${staged_sidecars}" ]]; then
  echo "ERROR: Found AppleDouble sidecar entries in staging directory:" >&2
  printf '%s\n' "${staged_sidecars}" >&2
  exit 1
fi

# Create compressed read-only UDZO DMG headlessly with retry backoff
mkdir -p "$(dirname "${output_dmg}")"
dmg_created=0
for attempt in 1 2 3; do
  rm -f "${output_dmg}"
  echo "Creating compressed UDZO DMG (attempt ${attempt}/3): ${output_dmg}"
  if hdiutil create \
    -volname "Token Trace" \
    -srcfolder "${dmg_stage}" \
    -fs HFS+ \
    -ov \
    -format UDZO \
    -imagekey zlib-level=9 \
    "${output_dmg}"; then
    dmg_created=1
    break
  fi
  if [[ "${attempt}" -lt 3 ]]; then
    echo "hdiutil create attempt ${attempt} failed; retrying in 2s..." >&2
    sleep 2
  fi
done

if [[ "${dmg_created}" -ne 1 ]]; then
  echo "ERROR: hdiutil create failed after 3 attempts for ${output_dmg}" >&2
  exit 1
fi

if [[ ! -s "${output_dmg}" ]]; then
  echo "ERROR: Generated DMG is missing or empty: ${output_dmg}" >&2
  exit 1
fi

# Verify DMG container integrity
hdiutil verify "${output_dmg}"

# Mount DMG read-only to a dedicated temporary mountpoint (trap guarantees detach)
mount_dir="${work_dir}/mount"
mkdir -p "${mount_dir}"
hdiutil attach "${output_dmg}" \
  -mountpoint "${mount_dir}" \
  -readonly \
  -nobrowse \
  -noautoopen
mounted=1

mounted_app="${mount_dir}/Token Trace.app"
mounted_plist="${mounted_app}/Contents/Info.plist"
mounted_pkginfo="${mounted_app}/Contents/PkgInfo"
mounted_icns="${mounted_app}/Contents/Resources/AppIcon.icns"
mounted_bin="${mounted_app}/Contents/MacOS/token-trace"
mounted_apps_link="${mount_dir}/Applications"

if [[ ! -d "${mounted_app}" ]]; then
  echo "ERROR: Mounted DMG missing Token Trace.app directory" >&2
  exit 1
fi

if [[ ! -L "${mounted_apps_link}" ]]; then
  echo "ERROR: Mounted DMG missing Applications symlink" >&2
  exit 1
fi

apps_target="$(readlink "${mounted_apps_link}")"
if [[ "${apps_target}" != "/Applications" ]]; then
  echo "ERROR: Expected Applications symlink -> /Applications, got '${apps_target}'" >&2
  exit 1
fi

mounted_root_sidecars="$(find "${mount_dir}" -maxdepth 1 -name '._*' -print)"
mounted_app_sidecars="$(find "${mounted_app}" -name '._*' -print)"
if [[ -n "${mounted_root_sidecars}" || -n "${mounted_app_sidecars}" ]]; then
  echo "ERROR: Found AppleDouble sidecar entries in mounted DMG:" >&2
  [[ -n "${mounted_root_sidecars}" ]] && printf '%s\n' "${mounted_root_sidecars}" >&2
  [[ -n "${mounted_app_sidecars}" ]] && printf '%s\n' "${mounted_app_sidecars}" >&2
  exit 1
fi

plutil -lint "${mounted_plist}"

python3 - "${mounted_plist}" "${mounted_pkginfo}" "${mounted_icns}" "${workspace_version}" <<'PY'
import os
import plistlib
import sys

plist_path, pkginfo_path, icns_path, expected_version = sys.argv[1:5]

with open(plist_path, "rb") as fh:
    plist = plistlib.load(fh)

expected_keys = {
    "CFBundleIdentifier": "dev.tokentrace.app",
    "CFBundleName": "Token Trace",
    "CFBundleDisplayName": "Token Trace",
    "CFBundleExecutable": "token-trace",
    "CFBundleIconFile": "AppIcon",
    "CFBundlePackageType": "APPL",
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundleShortVersionString": expected_version,
    "CFBundleVersion": expected_version,
    "LSMinimumSystemVersion": "11.0",
    "NSHighResolutionCapable": True,
    "NSPrincipalClass": "NSApplication",
    "NSSupportsAutomaticGraphicsSwitching": True,
    "LSApplicationCategoryType": "public.app-category.developer-tools",
}

for key, expected_val in expected_keys.items():
    actual_val = plist.get(key)
    if actual_val != expected_val or type(actual_val) is not type(expected_val):
        raise SystemExit(
            f"Info.plist mismatch for {key}: expected {expected_val!r} ({type(expected_val).__name__}), "
            f"got {actual_val!r} ({type(actual_val).__name__})"
        )

with open(pkginfo_path, "rb") as fh:
    pkginfo = fh.read()
if pkginfo != b"APPL????":
    raise SystemExit(f"Unexpected PkgInfo contents: {pkginfo!r}")

icns_size = os.path.getsize(icns_path)
with open(icns_path, "rb") as fh:
    icns_magic = fh.read(4)
if icns_magic != b"icns" or icns_size <= 1024:
    raise SystemExit(f"Invalid mounted AppIcon.icns: magic={icns_magic!r}, size={icns_size}")

print(f"Verified mounted Info.plist (version={expected_version}), PkgInfo, and AppIcon.icns ({icns_size} bytes)")
PY

if [[ ! -x "${mounted_bin}" ]]; then
  echo "ERROR: Mounted bundle executable is missing or not executable: ${mounted_bin}" >&2
  exit 1
fi

mounted_archs="$(lipo -archs "${mounted_bin}")"
echo "Mounted Mach-O lipo -archs (${target_triple}): '${mounted_archs}' (expected: '${expected_arch}')"
if [[ "${mounted_archs}" != "${expected_arch}" ]]; then
  echo "ERROR: Expected Mach-O arch '${expected_arch}' in mounted bundle, got '${mounted_archs}'" >&2
  exit 1
fi

codesign --verify --deep --strict "${mounted_app}"
echo "Verified mounted bundle signature: ${mounted_app}"

host_arch="$(uname -m)"
if [[ "${host_arch}" == "aarch64" ]]; then
  host_arch="arm64"
fi

if [[ "${expected_arch}" == "${host_arch}" ]]; then
  smoke_out="${work_dir}/verify-local.json"
  echo "Running runner-native CLI smoke check from mounted DMG (${expected_arch} on host ${host_arch})..."
  "${mounted_bin}" --verify-local --json > "${smoke_out}"
  python3 - "${smoke_out}" <<'PY'
import json
import sys

with open(sys.argv[1], "r", encoding="utf-8") as fh:
    payload = json.load(fh)
if not isinstance(payload, dict):
    raise SystemExit("Expected JSON object from bundled --verify-local --json")
if "total_requests" not in payload:
    raise SystemExit("Missing 'total_requests' key in bundled --verify-local --json output")
print(f"Mounted native CLI smoke check passed (total_requests={payload['total_requests']})")
PY
else
  echo "Skipping native CLI execution for cross-arch bundle (${expected_arch} != host ${host_arch})"
fi

detach_dmg
if [[ "${mounted}" -ne 0 ]]; then
  echo "ERROR: Failed to detach mounted DMG at ${mount_dir}" >&2
  exit 1
fi

echo "=== Successfully packaged and verified ${output_dmg} ==="
