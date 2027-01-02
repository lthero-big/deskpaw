#!/usr/bin/env python3
"""Subset self-hosted SIL OFL 1.1 fonts for DeskPaw's landing page.

Generates compact WOFF2 files in `site/public/fonts/`:
  - rubik-black.woff2              (Rubik 900, Latin display)
  - rubik-bold.woff2               (Rubik 700, Latin UI / buttons)
  - rubik-medium.woff2             (Rubik 500, Latin body)
  - jetbrains-mono-bold.woff2      (JetBrains Mono 700, catalog indices)
  - deskpaw-display-sc-heavy.woff2 (Renamed subset derived from Source Han Sans SC Heavy 900)
  - noto-sc-bold.woff2             (Noto Sans CJK SC Bold 700, Chinese UI/buttons subset)
  - noto-sc-regular.woff2          (Noto Sans CJK SC Regular 400, Chinese body subset)

Chinese subsets are automatically derived from all characters used in
`site/src/data.ts` and `site/index.html` (plus digits & CJK punctuation).
Per SIL OFL 1.1, the modified subset derived from Source Han Sans SC is renamed
so it does not contain Adobe's Reserved Font Name "Source".
"""

from __future__ import annotations

import argparse
from pathlib import Path
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.subset import Subsetter, Options


ROOT = Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "public" / "fonts"


def collect_display_chars() -> str:
    """Only collect characters actually rendered in DeskPaw Display (900 Heavy headings)."""
    import re
    data_text = (ROOT / "src" / "data.ts").read_text(encoding="utf-8")
    html_text = (ROOT / "index.html").read_text(encoding="utf-8")
    chars: set[str] = set()
    # Extract poster titles, heroLines, section titles, downloadCardTitle, footerTitle
    patterns = [
        r"poster:\s*'([^']+)'",
        r"heroLines:\s*\[([^\]]+)\]",
        r"title:\s*'([^']+)'",
        r"featuresTitle:\s*'([^']+)'",
        r"privacyTitle:\s*'([^']+)'",
        r"sysTitle:\s*'([^']+)'",
        r"downloadCardTitle:\s*'([^']+)'",
        r"faqTitle:\s*'([^']+)'",
        r"footerTitle:\s*'([^']+)'",
    ]
    for pat in patterns:
        for m in re.findall(pat, data_text):
            chars.update(m)
    for m in re.findall(r"<h[123][^>]*>(.*?)</h[123]>", html_text, flags=re.S):
        chars.update(re.sub(r"<[^>]+>", "", m))
    chars.update("—–·…“”‘’「」『』（）【】《》、，。：；？！↓↑←→°+#")
    return "".join(sorted(chars))


def collect_site_chars() -> str:
    repo_root = ROOT.parent
    sources = [
        ROOT / "src" / "data.ts",
        ROOT / "src" / "main.ts",
        ROOT / "index.html",
        ROOT / "demo-manifest.json",
        repo_root / "crates" / "core" / "src" / "character.rs",
        repo_root / "crates" / "core" / "src" / "outfit.rs",
        repo_root / "crates" / "core" / "src" / "idle.rs",
        repo_root / "crates" / "core" / "src" / "quadruped" / "spec.rs",
        repo_root / "crates" / "core" / "src" / "biped" / "spec.rs",
    ]
    sources.extend(sorted((repo_root / "crates" / "core" / "characters").glob("*.json")))
    sources.extend(sorted((repo_root / "crates" / "core" / "outfits").glob("*.json")))
    chars: set[str] = set()
    for path in sources:
        if path.exists():
            chars.update(path.read_text(encoding="utf-8"))
    # Include ASCII printable + digits + common CJK punctuation & arrows used in UI.
    for cp in range(0x20, 0x7F):
        chars.add(chr(cp))
    chars.update("—–·…“”‘’「」『』（）【】《》、，。：；？！↓↑←→°+#")
    return "".join(sorted(chars))


def rename_font_tables(font: TTFont, family: str, style: str, ps_name: str) -> None:
    """Replace internal name & CFF strings so modified subsets obey OFL Reserved Font Name rules."""
    full_name = f"{family} {style}"
    name_table = font["name"]
    replacements = {
        1: family,
        2: style,
        3: f"1.000;DESKPAW;{ps_name}",
        4: full_name,
        6: ps_name,
        16: family,
        17: style,
    }
    for rec in list(name_table.names):
        if rec.nameID in replacements:
            name_table.setName(
                replacements[rec.nameID],
                rec.nameID,
                rec.platformID,
                rec.platEncID,
                rec.langID,
            )
        else:
            try:
                text = rec.toUnicode()
            except UnicodeDecodeError:
                continue
            if "source" in text.lower():
                cleaned = (
                    text.replace("Source Han Sans SC", family)
                    .replace("SourceHanSansSC", ps_name.split("-")[0])
                    .replace("Source", "DeskPaw")
                    .replace("SOURCE", "DESKPAW")
                )
                name_table.setName(cleaned, rec.nameID, rec.platformID, rec.platEncID, rec.langID)
    if "CFF " in font:
        cff = font["CFF "].cff
        cff.fontNames = [ps_name]
        td = cff.topDictIndex[0]
        td.FullName = full_name
        td.FamilyName = family
        if hasattr(td, "Notice") and td.Notice and "source" in td.Notice.lower():
            td.Notice = "Derived under SIL OFL 1.1; renamed to DeskPaw Display SC."
        if hasattr(td, "ROS"):
            # Clear Adobe Source references in Registry/Ordering only if needed; keep Identity-0 valid.
            pass


def subset_to_woff2(
    src: Path,
    dst: Path,
    text: str,
    *,
    wght: int | None = None,
    font_number: int = -1,
    only_non_ascii: bool = False,
    rename: tuple[str, str, str] | None = None,
) -> None:
    if font_number >= 0:
        font = TTFont(src, fontNumber=font_number)
    else:
        font = TTFont(src)
    if wght is not None and "fvar" in font:
        font = instantiateVariableFont(font, {"wght": wght}, inplace=True)
    if only_non_ascii:
        text = "".join(ch for ch in text if ord(ch) > 0x7F)
    options = Options()
    options.flavor = "woff2"
    options.layout_features = ["kern", "liga", "tnum"]
    options.desubroutinize = False
    options.hinting = False
    subsetter = Subsetter(options=options)
    subsetter.populate(text=text)
    subsetter.subset(font)
    if rename is not None:
        rename_font_tables(font, *rename)
    dst.parent.mkdir(parents=True, exist_ok=True)
    font.save(dst)
    size_kb = dst.stat().st_size / 1024
    print(f"  wrote {dst.relative_to(ROOT)} ({size_kb:.1f} KB, {len(font.getGlyphOrder())} glyphs)")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--src-dir", type=Path, default=Path("/tmp/font-src"))
    parser.add_argument("--noto-bold-ttc", type=Path, default=Path("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"))
    parser.add_argument("--noto-reg-ttc", type=Path, default=Path("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"))
    args = parser.parse_args()

    all_text = collect_site_chars()
    display_text = collect_display_chars()
    cjk_only = "".join(ch for ch in all_text if ord(ch) > 0x7F)
    display_cjk = "".join(ch for ch in display_text if ord(ch) > 0x7F)
    latin_text = "".join(chr(cp) for cp in range(0x20, 0x7F)) + "—–·…“”‘’↓↑←→"
    mono_text = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz/·-.:%+()[]↓↑ "

    print(f"Subsetting fonts ({len(display_cjk)} display CJK / {len(cjk_only)} body CJK chars)...")
    subset_to_woff2(args.src_dir / "Rubik-VF.ttf", OUT_DIR / "rubik-black.woff2", latin_text, wght=900)
    subset_to_woff2(args.src_dir / "Rubik-VF.ttf", OUT_DIR / "rubik-bold.woff2", latin_text, wght=700)
    subset_to_woff2(args.src_dir / "Rubik-VF.ttf", OUT_DIR / "rubik-medium.woff2", latin_text, wght=500)
    subset_to_woff2(args.src_dir / "JetBrainsMono-VF.ttf", OUT_DIR / "jetbrains-mono-bold.woff2", mono_text, wght=700)

    # Chinese display (weight 900 Heavy, renamed per OFL Reserved Font Name 'Source') + UI bold (700) + body regular (400).
    # Face index 2 in NotoSansCJK-*.ttc is Noto Sans CJK SC (Simplified Chinese).
    subset_to_woff2(
        args.src_dir / "SourceHanSansSC-Heavy.otf",
        OUT_DIR / "deskpaw-display-sc-heavy.woff2",
        display_text,
        only_non_ascii=True,
        rename=("DeskPaw Display SC", "Heavy", "DeskPawDisplaySC-Heavy"),
    )
    old_shs = OUT_DIR / "shs-sc-heavy.woff2"
    if old_shs.exists():
        old_shs.unlink()
    subset_to_woff2(args.noto_bold_ttc, OUT_DIR / "noto-sc-bold.woff2", all_text, font_number=2, only_non_ascii=True)
    subset_to_woff2(args.noto_reg_ttc, OUT_DIR / "noto-sc-regular.woff2", all_text, font_number=2, only_non_ascii=True)

    # Copy OFL license texts alongside the bundled fonts.
    for name in ["OFL-Rubik.txt", "OFL-JetBrainsMono.txt", "OFL-SourceHanSans.txt"]:
        src_lic = args.src_dir / name
        if src_lic.exists():
            (OUT_DIR / name).write_bytes(src_lic.read_bytes())


if __name__ == "__main__":
    main()
