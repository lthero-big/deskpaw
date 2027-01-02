//! 构建期生成官网体验区缩略图图集（仅包含 `site/demo-manifest.json` 精选的动物与服装），
//! 复用同一个 `cat-render` 引擎离屏渲染，让访客浏览器完全不需要在运行时逐张渲染、回读或转 PNG；
//! 同时可选生成 `1200×630` 静态分享卡片图 `og-card.png`。
//!
//! 用法：`cargo run --release --locked -p cat-render --bin web_thumbs -- <out_dir> [cell_px] [--manifest <path>] [--og-card <path>]`

use cat_core::{Act, Character, Outfit, Puppet, Slot, State, Wardrobe, Worn, CANVAS, ORIGIN};
use cat_render::{Offscreen, View};
use image::{imageops, Rgba, RgbaImage};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

struct ThumbItem {
    key: String,
    character: Character,
    outfit: Outfit,
    heading: f32,
    zoom: f32,
    center_y_bias: f32,
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// 极简提取 JSON 字符串数组（零外部依赖，保持 Cargo.lock 不变）。
fn extract_string_array(raw: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let Some(start) = raw.find(&needle) else {
        return Vec::new();
    };
    let rest = &raw[start + needle.len()..];
    let Some(open) = rest.find('[') else {
        return Vec::new();
    };
    let rest = &rest[open + 1..];
    let Some(close) = rest.find(']') else {
        return Vec::new();
    };
    let slice = &rest[..close];
    let mut out = Vec::new();
    let mut in_str = false;
    let mut cur = String::new();
    let mut esc = false;
    for ch in slice.chars() {
        if in_str {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                out.push(std::mem::take(&mut cur));
                in_str = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        }
    }
    out
}

struct DemoFilter {
    characters: Vec<String>,
    outfits: Vec<String>,
    sets: Vec<String>,
}

fn load_filter(path: &Path) -> DemoFilter {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read demo manifest {}: {e}", path.display()));
    DemoFilter {
        characters: extract_string_array(&raw, "characters"),
        outfits: extract_string_array(&raw, "outfits"),
        sets: extract_string_array(&raw, "sets"),
    }
}

fn collect_items(filter: Option<&DemoFilter>) -> Vec<ThumbItem> {
    let characters = cat_core::builtins();
    let wardrobe = Wardrobe::builtin();
    let sets = cat_core::builtin_sets();

    let mannequin_garment = characters
        .iter()
        .find(|c| c.id == "siamese")
        .or_else(|| characters.iter().find(|c| c.id == "marmalade"))
        .unwrap_or(&characters[0])
        .clone();
    let mannequin_set = characters
        .iter()
        .find(|c| c.id == "marmalade")
        .unwrap_or(&characters[0])
        .clone();

    let mut items = Vec::new();

    // 1. 精选动物（保持 manifest 顺序，不包含未入选角色）
    if let Some(f) = filter {
        for cid in &f.characters {
            let c = characters
                .iter()
                .find(|c| &c.id == cid)
                .unwrap_or_else(|| panic!("unknown curated character id in demo-manifest: {cid}"));
            items.push(ThumbItem {
                key: format!("character:{}:", c.id),
                character: c.clone(),
                outfit: c.outfit.clone(),
                heading: -1.12,
                zoom: 0.92,
                center_y_bias: 0.0,
            });
        }
    } else {
        for c in &characters {
            items.push(ThumbItem {
                key: format!("character:{}:", c.id),
                character: c.clone(),
                outfit: c.outfit.clone(),
                heading: -1.12,
                zoom: 0.92,
                center_y_bias: 0.0,
            });
        }
    }

    // 2. 精选服装（按部位构图，与第 6 版体验区取景一致）
    let outfit_filter: Option<HashSet<&str>> =
        filter.map(|f| f.outfits.iter().map(String::as_str).collect());
    for g in wardrobe.items() {
        if let Some(ref allow) = outfit_filter {
            if !allow.contains(g.id.as_str()) {
                continue;
            }
        }
        let mut outfit = Outfit::default();
        outfit.wear_slot(g.slot, Some(Worn::new(&g.id)), wardrobe);
        let (heading, zoom, bias) = match g.slot {
            Slot::Head => (-1.18, 1.32, -26.0),
            Slot::Eyes => (-1.28, 1.48, -28.0),
            Slot::Ears => (-1.12, 1.38, -26.0),
            Slot::Neck => (-1.16, 1.25, -14.0),
            Slot::Body => (-0.98, 1.08, -4.0),
            Slot::Back => (-0.72, 1.02, -4.0),
            Slot::Feet => (-0.95, 1.26, 22.0),
        };
        items.push(ThumbItem {
            key: format!("garment:{}:{}", g.id, g.slot.key()),
            character: mannequin_garment.clone(),
            outfit,
            heading,
            zoom,
            center_y_bias: bias,
        });
    }

    // 3. 精选套装（为空时不打包任何套装缩略图）
    let set_filter: Option<HashSet<&str>> =
        filter.map(|f| f.sets.iter().map(String::as_str).collect());
    for s in sets {
        if let Some(ref allow) = set_filter {
            if !allow.contains(s.id.as_str()) {
                continue;
            }
        }
        items.push(ThumbItem {
            key: format!("set:{}:", s.id),
            character: mannequin_set.clone(),
            outfit: s.outfit.clone(),
            heading: -1.06,
            zoom: 0.96,
            center_y_bias: -2.0,
        });
    }

    items
}

fn render_og_card(offscreen: &Offscreen, og_path: &Path) {
    if let Some(parent) = og_path.parent() {
        fs::create_dir_all(parent).expect("failed to create og-card parent dir");
    }
    let characters = cat_core::builtins();
    let wardrobe = Wardrobe::builtin();
    let mut card = RgbaImage::from_pixel(1200, 630, Rgba([0x3A, 0xA8, 0xFF, 0xFF]));
    let trio: &[(&str, &[&str], f32, i64, i64)] = &[
        ("marmalade", &[], -1.12, 165, 115),
        ("corgi", &["beret", "heart-glasses", "striped-shirt", "rain-boots"], -1.15, 425, 105),
        ("duck", &["wizard-hat", "eyepatch", "wizard-cloak", "rain-boots"], -2.00, 685, 115),
    ];
    let crop_w = 184.0f32;
    let crop_h = 176.0f32;
    for &(cid, items, heading, px, py) in trio {
        let ch = characters.iter().find(|c| c.id == cid).expect("og character exists");
        let skin = offscreen.load(ch).expect("failed to load og skin");
        let mut outfit = if items.is_empty() { ch.outfit.clone() } else { Outfit::default() };
        for id in items {
            let g = wardrobe.get(id).unwrap_or_else(|| panic!("unknown og garment {id}"));
            outfit.wear_slot(g.slot, Some(Worn::new(&g.id)), wardrobe);
        }
        let mut st = State::default();
        st.heading = heading;
        st.play(Act::Idle, false);
        let mut puppet = Puppet::new(ch);
        puppet.wear(&outfit, wardrobe);
        puppet.snap(&st);
        let view = View {
            scale: 2.0,
            origin: [ORIGIN.0 - crop_w * 0.50, ORIGIN.1 - crop_h * 0.24],
            height: (crop_h * 2.0).round() as u32,
        };
        let tile = offscreen
            .render_view(
                &puppet.draw(&st),
                &skin,
                (crop_w * 2.0).round() as u32,
                (crop_h * 2.0).round() as u32,
                view,
            )
            .expect("failed to render og-card character");
        imageops::overlay(&mut card, &tile, px, py);
    }
    card.save(og_path).expect("failed to save og-card.png");
    eprintln!("Generated 1200x630 share card -> {}", og_path.display());
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("Usage: web_thumbs <out_dir> [cell_px] [--manifest <path>] [--og-card <path>]");
        std::process::exit(2);
    }
    let out_dir = PathBuf::from(&args[0]);
    let mut cell: u32 = 96;
    let mut manifest_path: Option<PathBuf> = None;
    let mut og_card_path: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--manifest" => {
                i += 1;
                manifest_path = args.get(i).map(PathBuf::from);
            }
            "--og-card" => {
                i += 1;
                og_card_path = args.get(i).map(PathBuf::from);
            }
            s => {
                if let Ok(parsed) = s.parse::<u32>() {
                    cell = parsed.clamp(48, 192);
                }
            }
        }
        i += 1;
    }

    fs::create_dir_all(&out_dir).expect("failed to create thumbnail output dir");

    let offscreen = Offscreen::new()
        .or_else(|_| Offscreen::software())
        .expect("failed to initialize cat-render Offscreen");
    let wardrobe = Wardrobe::builtin();
    let filter = manifest_path.as_deref().map(load_filter);
    let items = collect_items(filter.as_ref());

    let count = items.len() as u32;
    let cols = (count as f32).sqrt().ceil().max(1.0) as u32;
    let rows = count.div_ceil(cols).max(1);
    let atlas_w = cols * cell;
    let atlas_h = rows * cell;
    let mut atlas = RgbaImage::new(atlas_w, atlas_h);

    let mut entries = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;

        let mut state = State::default();
        state.heading = item.heading;
        state.play(Act::Idle, false);
        let mut puppet = Puppet::new(&item.character);
        puppet.wear(&item.outfit, wardrobe);
        puppet.snap(&state);
        let skin = offscreen.load(&item.character).expect("failed to load skin");

        let base_scale = (cell as f32 / CANVAS.0) * 1.32 * item.zoom * item.character.anchor.scale;
        let cx_px = cell as f32 * 0.5;
        let feet_px_y_up = cell as f32 * 0.23 + item.center_y_bias * (cell as f32 / 112.0);
        let view = View {
            scale: base_scale,
            origin: [
                ORIGIN.0 - cx_px / base_scale,
                ORIGIN.1 - feet_px_y_up / base_scale,
            ],
            height: cell,
        };
        let tile = offscreen
            .render_view(&puppet.draw(&state), &skin, cell, cell, view)
            .unwrap_or_else(|e| panic!("failed to render thumbnail {}: {e}", item.key));
        imageops::replace(
            &mut atlas,
            &tile,
            i64::from(col * cell),
            i64::from(row * cell),
        );
        entries.push((item.key.clone(), col, row));
    }

    let png_path = out_dir.join("atlas.png");
    atlas.save(&png_path).expect("failed to save atlas.png");

    let mut manifest = String::new();
    manifest.push_str(&format!(
        "{{\"cell\":{cell},\"cols\":{cols},\"rows\":{rows},\"width\":{atlas_w},\"height\":{atlas_h},\"file\":\"atlas.png\",\"entries\":{{"
    ));
    for (idx, (key, col, row)) in entries.iter().enumerate() {
        if idx > 0 {
            manifest.push(',');
        }
        manifest.push_str(&format!("\"{}\":[{col},{row}]", json_escape(key)));
    }
    manifest.push_str("}}\n");
    fs::write(out_dir.join("manifest.json"), manifest).expect("failed to write manifest.json");

    if let Some(og_path) = og_card_path.as_deref() {
        render_og_card(&offscreen, og_path);
    }

    eprintln!(
        "Generated {} thumbnails ({cols}x{rows} @ {cell}px) -> {}",
        entries.len(),
        out_dir.display()
    );
}
