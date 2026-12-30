#!/usr/bin/env bash
set -euo pipefail

export COPYFILE_DISABLE=1

if [[ "$#" -ne 4 ]]; then
  echo "Usage: $0 <target-triple> <expected-lipo-arch: x86_64|arm64> <binary-path> <output-app-path>" >&2
  exit 1
fi

target_triple="$1"
expected_arch="$2"
binary_path="$3"
output_app="$4"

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
work_dir="$(mktemp -d "${tmp_base}/token-trace-app-${target_triple}.XXXXXX")"

cleanup() {
  local status=$?
  if [[ -n "${work_dir}" && -d "${work_dir}" ]]; then
    rm -rf "${work_dir}" || true
  fi
  return "${status}"
}

trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "=== Building Token Trace.app bundle for ${target_triple} (${expected_arch}) ==="

# Verify compiled binary Mach-O architecture before assembling bundle
input_archs="$(lipo -archs "${binary_path}")"
echo "Input Mach-O lipo -archs (${target_triple}): '${input_archs}' (expected: '${expected_arch}')"
if [[ "${input_archs}" != "${expected_arch}" ]]; then
  echo "ERROR: Expected Mach-O arch '${expected_arch}' for ${binary_path}, got '${input_archs}'" >&2
  exit 1
fi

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

rm -rf "${output_app}"
contents_dir="${output_app}/Contents"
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
xattr -cr "${output_app}"
codesign --force --deep --sign - "${output_app}"
codesign --verify --deep --strict "${output_app}"
echo "Ad-hoc signed and verified ${output_app}"

bundle_sidecars="$(find "${output_app}" -name '._*' -print)"
if [[ -n "${bundle_sidecars}" ]]; then
  echo "ERROR: Found AppleDouble sidecar entries in built bundle:" >&2
  printf '%s\n' "${bundle_sidecars}" >&2
  exit 1
fi

echo "=== Successfully assembled ${output_app} (version ${workspace_version}) ==="
