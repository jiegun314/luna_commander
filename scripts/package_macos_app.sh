#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

export PATH="${HOME}/.cargo/bin:${PATH}"

APP_NAME="${APP_NAME:-Luna Commander}"
EXECUTABLE_NAME="${EXECUTABLE_NAME:-Luna-Commander}"
BUNDLE_IDENTIFIER="${BUNDLE_IDENTIFIER:-com.lunacommander.tc-egui}"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
TARGET=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            if [[ $# -lt 2 ]]; then
                echo "Error: --target requires a target triple." >&2
                exit 1
            fi
            TARGET="$2"
            shift 2
            ;;
        -h|--help)
            cat <<'EOF'
Usage: scripts/package_macos_app.sh [--target <triple>]

Environment overrides:
  APP_NAME           Bundle display name (default: "Luna Commander")
  EXECUTABLE_NAME    Cargo binary name (default: "tc-egui")
  BUNDLE_IDENTIFIER  CFBundleIdentifier (default: "com.lunacommander.tc-egui")
  CODESIGN_IDENTITY  Signing identity (default: "-" for ad-hoc)
EOF
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            exit 1
            ;;
    esac
done

echo "==> Building release binary (${EXECUTABLE_NAME})..."
if [[ -n "${TARGET}" ]]; then
    cargo build --release --target "${TARGET}"
    BIN_PATH="${REPO_ROOT}/target/${TARGET}/release/${EXECUTABLE_NAME}"
else
    cargo build --release
    BIN_PATH="${REPO_ROOT}/target/release/${EXECUTABLE_NAME}"
fi

if [[ ! -f "${BIN_PATH}" ]]; then
    echo "Error: compiled binary not found at '${BIN_PATH}'" >&2
    exit 1
fi

APP_DIR="${REPO_ROOT}/dist/macos/${APP_NAME}.app"
CONTENTS_DIR="${APP_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"
PLIST_SRC="${REPO_ROOT}/packaging/macos/Info.plist"
PLIST_DST="${CONTENTS_DIR}/Info.plist"
ICON_SRC="${REPO_ROOT}/packaging/macos/AppIcon.icns"
RAW_ICON_CANDIDATES=(
    "${REPO_ROOT}/assets/icons/Luna_Commander_Icon.jpeg"
    "${REPO_ROOT}/assets/Luna_Commander_Icon.jpeg"
)
RAW_ICON_SRC=""
for candidate in "${RAW_ICON_CANDIDATES[@]}"; do
    if [[ -f "${candidate}" ]]; then
        RAW_ICON_SRC="${candidate}"
        break
    fi
done

echo "==> Assembling app bundle at '${APP_DIR}'..."
rm -rf "${APP_DIR}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_PATH}" "${MACOS_DIR}/${EXECUTABLE_NAME}"
chmod +x "${MACOS_DIR}/${EXECUTABLE_NAME}"
cp "${PLIST_SRC}" "${PLIST_DST}"

if [[ -x "/usr/libexec/PlistBuddy" ]]; then
    /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier ${BUNDLE_IDENTIFIER}" "${PLIST_DST}"
    /usr/libexec/PlistBuddy -c "Set :CFBundleExecutable ${EXECUTABLE_NAME}" "${PLIST_DST}"
    /usr/libexec/PlistBuddy -c "Set :CFBundleName ${APP_NAME}" "${PLIST_DST}"
    /usr/libexec/PlistBuddy -c "Set :CFBundleDisplayName ${APP_NAME}" "${PLIST_DST}"
fi

if [[ -n "${RAW_ICON_SRC}" ]]; then
    if ! command -v sips >/dev/null 2>&1 || ! command -v iconutil >/dev/null 2>&1; then
        echo "Error: 'sips' and 'iconutil' are required to build AppIcon.icns from '${RAW_ICON_SRC}'." >&2
        exit 1
    fi

    ICON_TMP_DIR="$(mktemp -d)"
    trap 'rm -rf "${ICON_TMP_DIR}"' EXIT
    BASE_PNG="${ICON_TMP_DIR}/base.png"
    ICONSET_DIR="${ICON_TMP_DIR}/AppIcon.iconset"
    BUILT_ICNS="${ICON_TMP_DIR}/AppIcon.icns"
    mkdir -p "${ICONSET_DIR}"

    echo "==> Generating AppIcon.icns from '${RAW_ICON_SRC}'..."
    if command -v swift >/dev/null 2>&1; then
        swift - "${RAW_ICON_SRC}" "${BASE_PNG}" <<'SWIFT'
import AppKit
import Foundation

let args = CommandLine.arguments
let srcPath = args[1]
let dstPath = args[2]

guard let srcImage = NSImage(contentsOfFile: srcPath) else {
    fputs("Failed to load icon image: \(srcPath)\n", stderr)
    exit(1)
}

let canvasSize = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: canvasSize,
    pixelsHigh: canvasSize,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!
rep.size = NSSize(width: canvasSize, height: canvasSize)

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSColor.clear.setFill()
NSRect(x: 0, y: 0, width: canvasSize, height: canvasSize).fill()

// macOS Big Sur+ HIG: 824x824 body centered on 1024x1024 canvas, ~185px corner radius.
let bodyRect = NSRect(x: 100, y: 100, width: 824, height: 824)
let clipPath = NSBezierPath(roundedRect: bodyRect, xRadius: 185, yRadius: 185)
clipPath.addClip()
srcImage.draw(in: bodyRect, from: .zero, operation: .sourceOver, fraction: 1.0)
NSGraphicsContext.restoreGraphicsState()

guard let pngData = rep.representation(using: .png, properties: [:]) else {
    fputs("Failed to encode PNG\n", stderr)
    exit(1)
}
try pngData.write(to: URL(fileURLWithPath: dstPath))
SWIFT
    else
        sips -s format png "${RAW_ICON_SRC}" --out "${BASE_PNG}" >/dev/null
    fi
    for size in 16 32 128 256 512; do
        sips -z "${size}" "${size}" "${BASE_PNG}" --out "${ICONSET_DIR}/icon_${size}x${size}.png" >/dev/null
        size2x=$((size * 2))
        sips -z "${size2x}" "${size2x}" "${BASE_PNG}" --out "${ICONSET_DIR}/icon_${size}x${size}@2x.png" >/dev/null
    done

    iconutil -c icns "${ICONSET_DIR}" -o "${BUILT_ICNS}"
    if [[ ! -s "${BUILT_ICNS}" ]]; then
        echo "Error: iconutil failed to produce a valid AppIcon.icns." >&2
        exit 1
    fi
    cp "${BUILT_ICNS}" "${RESOURCES_DIR}/AppIcon.icns"
    echo "==> Built and copied AppIcon.icns into Resources."
elif [[ -f "${ICON_SRC}" ]]; then
    cp "${ICON_SRC}" "${RESOURCES_DIR}/AppIcon.icns"
    echo "==> Copied prebuilt AppIcon.icns into Resources."
else
    echo "Warning: no icon found at assets/icons/Luna_Commander_Icon.jpeg or assets/Luna_Commander_Icon.jpeg; skipping icon." >&2
fi

echo "==> Signing bundle with identity '${CODESIGN_IDENTITY}'..."
codesign --force --deep --sign "${CODESIGN_IDENTITY}" "${APP_DIR}"

echo "==> Verifying code signature..."
codesign --verify --verbose=2 "${APP_DIR}"

echo "==> Done: ${APP_DIR}"
