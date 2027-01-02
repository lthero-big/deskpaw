#!/usr/bin/env bash
set -euo pipefail

# 在 macOS 上将编译好的 deskpaw 二进制打包为 ad-hoc 签名的 DeskPaw.app，
# 并封装成带自制背景与「应用程序」替身的 DeskPaw-macos-arm64.dmg，同时执行完整挂载与签名校验。
# 用法：scripts/package-macos.sh <binary-path> <output-dir> [version]

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "Usage: $0 <binary-path> <output-dir> [version]" >&2
    exit 1
fi

BIN_PATH=$1
OUT_DIR=$2
VERSION=${3:-1.0.2}

if [ ! -x "$BIN_PATH" ]; then
    echo "Binary not found or not executable: $BIN_PATH" >&2
    exit 1
fi

WORK=$(mktemp -d)
RW_DEV=""
VERIFY_DEV=""
detach_device() {
    local dev=$1
    if [ -z "$dev" ]; then
        return 0
    fi
    for _ in 1 2 3 4 5; do
        if hdiutil detach "$dev" -quiet 2>/dev/null; then
            return 0
        fi
        sleep 1
    done
    hdiutil detach -force "$dev" -quiet 2>/dev/null || true
}
cleanup() {
    detach_device "$RW_DEV"
    detach_device "$VERIFY_DEV"
    rm -rf -- "$WORK"
}
trap cleanup EXIT

DMG_STAGE="$WORK/dmg-stage"
APP="$DMG_STAGE/DeskPaw.app"
ICONSET="$WORK/DeskPaw.iconset"
ASSETS_DIR="$WORK/assets"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ICONSET" "$ASSETS_DIR" "$OUT_DIR"
OUT_ABS=$(cd "$OUT_DIR" && pwd)

cp "$BIN_PATH" "$APP/Contents/MacOS/deskpaw"
chmod +x "$APP/Contents/MacOS/deskpaw"

# 注意：不写入 LSUIElement，确保运行期间在程序坞（Dock）显示图标，同时保留顶部菜单栏图标。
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

# 生成自制 2x Retina DMG 安装背景图，以及安装窗口与提示弹窗的渲染预览图。
"$BIN_PATH" --render-dmg-assets "$ASSETS_DIR"
mkdir -p "$DMG_STAGE/.background"
cp "$ASSETS_DIR/dmg-bg.png" "$DMG_STAGE/.background/dmg-bg.png"
cp "$APP/Contents/Resources/DeskPaw.icns" "$DMG_STAGE/.VolumeIcon.icns"
ln -s /Applications "$DMG_STAGE/Applications"

cp "$ASSETS_DIR/dmg-install-window-preview.png" "$OUT_ABS/dmg-install-window-preview.png"
cp "$ASSETS_DIR/move-to-applications-prompt-preview.png" "$OUT_ABS/move-to-applications-prompt-preview.png"

VOL_NAME="DeskPaw"
RW_DMG="$WORK/DeskPaw-rw.dmg"
DMG_OUT="$OUT_ABS/DeskPaw-macos-arm64.dmg"
rm -f "$DMG_OUT"

# 创建可写 HFS+ 映像以写入 Finder 窗口布局（背景图、左右图标坐标与窗口大小）。
hdiutil create \
    -volname "$VOL_NAME" \
    -srcfolder "$DMG_STAGE" \
    -ov \
    -format UDRW \
    -fs HFS+ \
    -size 48m \
    "$RW_DMG"

# 挂载到 /Volumes/ 下的标准卷路径，确保 Finder 能识别该磁盘并写入 .DS_Store 布局。
ATTACH_OUT=$(hdiutil attach -readwrite -noverify -noautoopen "$RW_DMG")
echo "$ATTACH_OUT"
RW_DEV=$(echo "$ATTACH_OUT" | awk '/^\/dev\/disk/ { print $1; exit }')
MOUNT_DIR=$(echo "$ATTACH_OUT" | awk -F'\t' '/\/Volumes\// { print $NF; exit }')
if [ -z "$RW_DEV" ] || [ -z "$MOUNT_DIR" ] || [ ! -d "$MOUNT_DIR" ]; then
    echo "Failed to parse attached DMG device/mountpoint" >&2
    exit 1
fi
DISK_NAME=$(basename "$MOUNT_DIR")

if command -v SetFile >/dev/null 2>&1; then
    SetFile -a C "$MOUNT_DIR" || true
    SetFile -a V "$MOUNT_DIR/.VolumeIcon.icns" || true
    SetFile -a V "$MOUNT_DIR/.background" || true
fi

# 通过 Finder AppleScript 写入窗口外观与图标位置（左 DeskPaw.app，右 Applications）；设置 30 秒超时避免无界面环境卡死。
if perl -e 'alarm 30; exec @ARGV' osascript - "$DISK_NAME" <<'APPLESCRIPT'
on run argv
    set volName to item 1 of argv
    tell application "Finder"
        tell disk volName
            open
            set current view of container window to icon view
            set toolbar visible of container window to false
            set statusbar visible of container window to false
            set the bounds of container window to {200, 120, 800, 528}
            set viewOptions to the icon view options of container window
            set arrangement of viewOptions to not arranged
            set icon size of viewOptions to 96
            set text size of viewOptions to 13
            set background picture of viewOptions to file ".background:dmg-bg.png"
            set position of item "DeskPaw.app" of container window to {165, 178}
            set position of item "Applications" of container window to {435, 178}
            close
            open
            update without registering applications
            delay 1
            close
        end tell
    end tell
end run
APPLESCRIPT
then
    echo "Finder DMG layout applied."
else
    echo "Warning: Finder AppleScript unavailable in this environment; continuing without interactive Finder .DS_Store." >&2
fi

if [ -f "$MOUNT_DIR/.DS_Store" ]; then
    echo "Verified .DS_Store written ($(wc -c < "$MOUNT_DIR/.DS_Store") bytes)."
fi

sync
detach_device "$RW_DEV"
RW_DEV=""

# 压缩为只读 UDZO 安装镜像。
hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -o "$DMG_OUT"

# 完整校验最终 .dmg：镜像完整性、挂载可见性、程序与「应用程序」链接、背景图、签名以及 Dock 图标配置。
hdiutil verify "$DMG_OUT"
VERIFY_OUT=$(hdiutil attach -nobrowse -readonly "$DMG_OUT")
echo "$VERIFY_OUT"
VERIFY_DEV=$(echo "$VERIFY_OUT" | awk '/^\/dev\/disk/ { print $1; exit }')
VERIFY_MNT=$(echo "$VERIFY_OUT" | awk -F'\t' '/\/Volumes\// { print $NF; exit }')
if [ -z "$VERIFY_DEV" ] || [ -z "$VERIFY_MNT" ] || [ ! -d "$VERIFY_MNT" ]; then
    echo "Failed to attach final DMG for verification" >&2
    exit 1
fi

test -d "$VERIFY_MNT/DeskPaw.app"
test -x "$VERIFY_MNT/DeskPaw.app/Contents/MacOS/deskpaw"
test -L "$VERIFY_MNT/Applications"
if [ "$(readlink "$VERIFY_MNT/Applications")" != "/Applications" ]; then
    echo "Applications symlink target mismatch: $(readlink "$VERIFY_MNT/Applications")" >&2
    exit 1
fi
test -s "$VERIFY_MNT/.background/dmg-bg.png"
if /usr/libexec/PlistBuddy -c "Print :LSUIElement" "$VERIFY_MNT/DeskPaw.app/Contents/Info.plist" >/dev/null 2>&1; then
    echo "Unexpected LSUIElement in Info.plist (Dock icon must be enabled)" >&2
    exit 1
fi
codesign --verify --deep --strict --verbose=2 "$VERIFY_MNT/DeskPaw.app"
file "$VERIFY_MNT/DeskPaw.app/Contents/MacOS/deskpaw"

detach_device "$VERIFY_DEV"
VERIFY_DEV=""

echo "Packaged & verified: $DMG_OUT"
ls -lh "$DMG_OUT" "$OUT_ABS/dmg-install-window-preview.png" "$OUT_ABS/move-to-applications-prompt-preview.png"
