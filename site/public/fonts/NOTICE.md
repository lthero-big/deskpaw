# 官网随站字体来源与许可说明

本目录中的所有字体均随站点本地分发（不请求任何第三方字体 CDN），均采用允许商用与网页随站分发的 **SIL Open Font License 1.1**，并由 `site/scripts/subset-fonts.py` 按官网实际用字裁剪生成 WOFF2 子集。

1. **Rubik**（`rubik-black.woff2` / `rubik-bold.woff2` / `rubik-medium.woff2`）
   - 用途：英文超大标题（900）、按钮与标签（700）、正文（500）
   - 来源：Google Fonts 官方仓库 `google/fonts`（`ofl/rubik/Rubik[wght].ttf`，原设计 Hubert & Fischer）
   - 许可证：SIL Open Font License 1.1，详见同目录 `OFL-Rubik.txt`

2. **JetBrains Mono**（`jetbrains-mono-bold.woff2`）
   - 用途：角色序号、实时计数与元数据等宽标注（700）
   - 来源：Google Fonts 官方仓库 `google/fonts`（`ofl/jetbrainsmono/JetBrainsMono[wght].ttf`，原设计 JetBrains）
   - 许可证：SIL Open Font License 1.1，详见同目录 `OFL-JetBrainsMono.txt`

3. **DeskPaw Display SC Heavy / Noto Sans CJK SC**（`deskpaw-display-sc-heavy.woff2` / `noto-sc-bold.woff2` / `noto-sc-regular.woff2`）
   - 用途：中文超大粗重标题（Heavy 900）、中文按钮与子标题（Bold 700）、中文说明与页脚正文（Regular 400）
   - 来源：
     - Heavy：基于 `adobe-fonts/source-han-sans` 官方发布 `OTF/SimplifiedChinese/SourceHanSansSC-Heavy.otf` 裁剪；因上游 SIL OFL 1.1 声明保留名称 `"Source"`，裁剪后的子集文件与字体内部 `name` / `CFF` 表均已改名为 `DeskPaw Display SC`（`DeskPawDisplaySC-Heavy`），不含保留名称。
     - Bold / Regular：Google / Adobe Noto Sans CJK SC（`NotoSansCJK-Bold.ttc` 与 `NotoSansCJK-Regular.ttc`，face index 2，无保留字体名）
   - 许可证：SIL Open Font License 1.1，详见同目录 `OFL-SourceHanSans.txt`（仓库 `crates/effects/assets/fonts/LICENSE-NOTO-CJK-OFL-1.1.txt` 亦附有 Noto CJK 许可副本）
   - 裁剪范围：仅包含 `site/src/data.ts`、`site/src/main.ts`、`site/index.html`、`site/wasm/src/lib.rs`、`site/demo-manifest.json` 与 `crates/core/` 角色/服装/动作定义中实际出现的非 ASCII 字符与中文标点。
