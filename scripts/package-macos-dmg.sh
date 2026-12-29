#!/usr/bin/env bash
set -euo pipefail

export COPYFILE_DISABLE=1

if [[ "$#" -ne 4 ]]; then
  echo "Usage: $0 <target-triple> <expected-lipo-arch: x86_64|arm64> <binary-path> <output-dmg-path>" >&2
  exit 1
fi

target_triple="$1"
expected_arch="$2"
binary_path="$3"
output_dmg="$4"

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
icon_png="${repo_root}/assets/icon.png"

if [[ ! -f "${manifest_path}" ]]; then
  echo "ERROR: Cargo.toml not found at ${manifest_path}" >&2
  exit 1
fi

if [[ ! -f "${icon_png}" ]]; then
  echo "ERROR: icon source not found at ${icon_png}" >&2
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

# Validate source icon is a 1024x1024 PNG using Python 3.9+ stdlib only
python3 - "${icon_png}" <<'PY'
import struct
import sys

with open(sys.argv[1], "rb") as fh:
    header = fh.read(24)

if len(header) < 24 or header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR":
    raise SystemExit(f"Invalid PNG header in {sys.argv[1]}")

width, height = struct.unpack(">II", header[16:24])
if (width, height) != (1024, 1024):
    raise SystemExit(f"Expected 1024x1024 PNG icon, got {width}x{height} in {sys.argv[1]}")
print(f"Verified icon source {sys.argv[1]} ({width}x{height})")
PY

dmg_stage="${work_dir}/dmg-stage"
app_bundle="${dmg_stage}/Token Trace.app"
contents_dir="${app_bundle}/Contents"
macos_dir="${contents_dir}/MacOS"
resources_dir="${contents_dir}/Resources"
mkdir -p "${macos_dir}" "${resources_dir}"

# Resolve workspace version via cargo metadata + Python 3.9-compatible stdlib (json + plistlib)
metadata_json="${work_dir}/cargo-metadata.json"
cargo metadata --no-deps --format-version 1 --manifest-path "${manifest_path}" > "${metadata_json}"

info_plist="${contents_dir}/Info.plist"
workspace_version="$(python3 - "${metadata_json}" "${info_plist}" <<'PY'
import json
import plistlib
import sys

metadata_path, plist_path = sys.argv[1], sys.argv[2]
with open(metadata_path, "r", encoding="utf-8") as fh:
    metadata = json.load(fh)

version = None
for pkg in metadata.get("packages", []):
    if pkg.get("name") == "token-trace":
        version = pkg.get("version")
        break

if not version or not isinstance(version, str):
    raise SystemExit("Failed to resolve 'token-trace' version from cargo metadata")

plist_data = {
    "CFBundleIdentifier": "dev.tokentrace.app",
    "CFBundleName": "Token Trace",
    "CFBundleDisplayName": "Token Trace",
    "CFBundleExecutable": "token-trace",
    "CFBundleIconFile": "AppIcon",
    "CFBundlePackageType": "APPL",
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundleShortVersionString": version,
    "CFBundleVersion": version,
    "LSMinimumSystemVersion": "11.0",
    "NSHighResolutionCapable": True,
    "NSPrincipalClass": "NSApplication",
    "NSSupportsAutomaticGraphicsSwitching": True,
    "LSApplicationCategoryType": "public.app-category.developer-tools",
}

with open(plist_path, "wb") as fh:
    plistlib.dump(plist_data, fh, fmt=plistlib.FMT_XML, sort_keys=False)

print(version)
PY
)"
echo "Resolved workspace version: ${workspace_version}"

plutil -lint "${info_plist}"

# Write standard 8-byte PkgInfo
printf 'APPL????' > "${contents_dir}/PkgInfo"

# Install target binary with mode 0755
cp "${binary_path}" "${macos_dir}/token-trace"
chmod 0755 "${macos_dir}/token-trace"

# Compile 10-slice Retina AppIcon.icns from assets/icon.png using native sips + iconutil
iconset_dir="${work_dir}/AppIcon.iconset"
mkdir -p "${iconset_dir}"
for spec in \
  "icon_16x16.png:16" \
  "icon_16x16@2x.png:32" \
  "icon_32x32.png:32" \
  "icon_32x32@2x.png:64" \
  "icon_128x128.png:128" \
  "icon_128x128@2x.png:256" \
  "icon_256x256.png:256" \
  "icon_256x256@2x.png:512" \
  "icon_512x512.png:512" \
  "icon_512x512@2x.png:1024"; do
  slice_name="${spec%%:*}"
  slice_px="${spec##*:}"
  sips -z "${slice_px}" "${slice_px}" "${icon_png}" --out "${iconset_dir}/${slice_name}" >/dev/null
done

icns_path="${resources_dir}/AppIcon.icns"
iconutil -c icns "${iconset_dir}" -o "${icns_path}"

python3 - "${icns_path}" <<'PY'
import os
import sys

path = sys.argv[1]
size = os.path.getsize(path)
with open(path, "rb") as fh:
    magic = fh.read(4)
if magic != b"icns" or size <= 1024:
    raise SystemExit(f"Invalid AppIcon.icns ({path}): magic={magic!r}, size={size}")
print(f"Compiled {path} ({size} bytes, magic=icns)")
PY

# Scrub extended attributes on the bundle and apply ad-hoc signature (zero external secrets)
xattr -cr "${app_bundle}"
codesign --force --deep --sign - "${app_bundle}"
codesign --verify --deep --strict "${app_bundle}"
echo "Ad-hoc signed and verified ${app_bundle}"

# Stage Applications drag-and-drop symlink after xattr/codesign on the bundle (avoids touching /Applications)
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

