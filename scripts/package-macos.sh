#!/usr/bin/env bash
set -euo pipefail

# 在 macOS 上将编译好的 deskpaw 二进制打包为 ad-hoc 签名的 DeskPaw.app 和试用 zip。
# 用法：scripts/package-macos.sh <binary-path> <output-dir> [version]

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "Usage: $0 <binary-path> <output-dir> [version]" >&2
    exit 1
fi

BIN_PATH=$1
OUT_DIR=$2
VERSION=${3:-1.0.1}
REPO_ROOT=$(cd "$(dirname "$0")/.." && pwd)

if [ ! -x "$BIN_PATH" ]; then
    echo "Binary not found or not executable: $BIN_PATH" >&2
    exit 1
fi

WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT

STAGE="$WORK/stage"
APP="$STAGE/DeskPaw.app"
ICONSET="$WORK/DeskPaw.iconset"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ICONSET" "$OUT_DIR"

cp "$BIN_PATH" "$APP/Contents/MacOS/deskpaw"
chmod +x "$APP/Contents/MacOS/deskpaw"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>DeskPaw</string>
    <key>CFBundleExecutable</key>
    <string>deskpaw</string>
    <key>CFBundleIconFile</key>
    <string>DeskPaw</string>
    <key>CFBundleIdentifier</key>
    <string>cat.lthero.deskpaw</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>DeskPaw（桌爪）</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF

# 使用与 crates/app/build.rs 相同的爪印与品牌色几何生成 macOS .iconset PNG，再经 iconutil 合成 .icns。
python3 - "$ICONSET" <<'PYTHON'
import pathlib, struct, sys, zlib

out_dir = pathlib.Path(sys.argv[1])
PAW = [
    (8.0, 17.0, 3.0),
    (15.0, 11.0, 3.0),
    (22.0, 11.0, 3.0),
    (28.0, 17.0, 3.0),
    (14.0, 24.0, 5.0),
    (22.0, 24.0, 5.0),
    (18.0, 21.0, 5.0),
]
BRAND = (0xD9, 0x51, 0x2C)

def write_png(path: pathlib.Path, size: int, rgba: bytes) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)
    stride = size * 4
    raw = bytearray()
    for y in range(size):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 6))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)

def render_icon(size: int) -> bytes:
    # 留出约 9% 外边距以符合 macOS 图标视觉规范，主体保持与 Windows 图标一致的圆角品牌底+白色爪印。
    sub = 2 if size >= 256 else 4
    total = float(sub * sub)
    pad = size * 0.09
    inner = size - 2.0 * pad
    inv = 36.0 / inner
    buf = bytearray(size * size * 4)
    idx = 0
    for py in range(size):
        for px in range(size):
            r_acc = g_acc = b_acc = a_acc = 0.0
            for sy in range(sub):
                y = (py + (sy + 0.5) / sub - pad) * inv
                for sx in range(sub):
                    x = (px + (sx + 0.5) / sub - pad) * inv
                    cx = min(max(x, 11.0), 25.0)
                    cy = min(max(y, 11.0), 25.0)
                    dx = x - cx
                    dy = y - cy
                    if dx * dx + dy * dy <= 121.0:
                        in_paw = any((x - a) ** 2 + (y - b) ** 2 <= r * r for a, b, r in PAW)
                        if in_paw:
                            r_acc += 255.0
                            g_acc += 255.0
                            b_acc += 255.0
                        else:
                            r_acc += BRAND[0]
                            g_acc += BRAND[1]
                            b_acc += BRAND[2]
                        a_acc += 1.0
            if a_acc > 0.0:
                buf[idx] = int(round(r_acc / a_acc))
                buf[idx + 1] = int(round(g_acc / a_acc))
                buf[idx + 2] = int(round(b_acc / a_acc))
                buf[idx + 3] = int(round((a_acc / total) * 255.0))
            idx += 4
    return bytes(buf)

specs = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]
cache = {}
for filename, sz in specs:
    if sz not in cache:
        cache[sz] = render_icon(sz)
    write_png(out_dir / filename, sz, cache[sz])
PYTHON

iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/DeskPaw.icns"
plutil -lint "$APP/Contents/Info.plist"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

cp "$REPO_ROOT/trial/Mac 试用说明.txt" "$STAGE/Mac 试用说明.txt"

ZIP_OUT="$(cd "$OUT_DIR" && pwd)/DeskPaw-macos-arm64.zip"
rm -f "$ZIP_OUT"
(cd "$STAGE" && zip -r -y "$ZIP_OUT" DeskPaw.app "Mac 试用说明.txt")

echo "Packaged: $ZIP_OUT"
file "$APP/Contents/MacOS/deskpaw"
ls -lh "$ZIP_OUT"
