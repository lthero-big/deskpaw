mod common;
use cat_update::{
    content::{self, Status, Store, BUILTIN},
    Config, Error, Version,
};
use common::{
    client, key,
    server::{Fault, Server},
};
use ed25519_dalek::Signer;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Duration};

fn store(root: &Path, url: &str, builtin: Version) -> Store {
    Store::new(
        Config {
            app: "deskpaw".into(),
            exe: root.join("desk.exe"),
            current: Version(1, 0, 0),
            base_url: url.into(),
            public_key: key().verifying_key().to_bytes(),
            download_timeout: Duration::from_secs(5),
        },
        builtin,
    )
    .unwrap()
}
fn publish(root: &Path, n: u32, app: &str, min: &str, data: &[u8]) {
    let file = format!("deskpaw-content-{n}.0.0.paw");
    let payload = serde_json::json!({
        "app": app, "minimum": min, "version": format!("{n}.0.0"),
        "file": file, "size": data.len(), "sha256": common::hex(&Sha256::digest(data))
    })
    .to_string();
    let sig = common::hex(&key().sign(payload.as_bytes()).to_bytes());
    fs::write(root.join(file), data).unwrap();
    fs::write(root.join("content.manifest"), format!("{sig}\n{payload}")).unwrap();
}
fn entry(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for f in [name.as_bytes(), data] {
        out.extend((f.len() as u32).to_le_bytes());
        out.extend(f);
    }
    out
}
const CAT: &str = include_str!("../../core/characters/01-midnight.json");
const DUCK: &str = include_str!("../../core/characters/22-duck.json");
const HAT: &str = include_str!("../../core/outfits/11-santa-hat.json");

#[test]
fn signed_snapshots_over_local_http() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let server = Server::start(root, 0, Fault::None).unwrap();
    let s = store(root, &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));
    assert!(matches!(s.refresh(&*http), Ok(Status::NoRelease)));
    assert!(!root.join("desk.content").exists());
    let mut data = entry("characters/new.json", CAT.replace("midnight", "new-cat").as_bytes());
    data.extend(entry("outfits/new.json", HAT.replace("santa-hat", "new-hat").as_bytes()));
    data.extend(entry("characters/old.json", CAT.replace("Midnight", "Updated").as_bytes()));
    let app = "deskpaw-content";
    publish(root, 1, "deskpaw", "0.1.0", &data);
    assert!(matches!(s.refresh(&*http), Err(Error::BadManifest(_))));
    publish(root, 1, app, "2.0.0", &data);
    assert!(matches!(s.refresh(&*http), Ok(Status::RequiresSoftware(Version(2, 0, 0)))));
    publish(root, 1, app, "0.1.0", &data);
    fs::copy(root.join("content.manifest"), root.join("update.manifest")).unwrap();
    let software = cat_update::Updater::new(Config {
        app: "deskpaw".into(),
        exe: root.join("desk.exe"),
        current: BUILTIN,
        base_url: server.base_url.clone(),
        public_key: key().verifying_key().to_bytes(),
        download_timeout: Duration::from_secs(5),
    })
    .unwrap();
    assert!(matches!(software.check(&*http), Err(Error::BadManifest(_))));
    for fault in [Fault::Truncate, Fault::Tamper] {
        let bad = Server::start(root, 0, fault).unwrap();
        assert!(matches!(
            store(root, &bad.base_url, BUILTIN).refresh(&*http),
            Err(Error::Interrupted | Error::Corrupt)
        ));
    }
    let Status::Installed(c) = s.refresh(&*http).unwrap() else { panic!() };
    assert_eq!(c.selected("new-cat").id, "new-cat");
    assert!(c.wardrobe.get("new-hat").is_some());
    assert_eq!(c.selected("midnight").name, "Updated");
    let upgraded = store(root, &server.base_url, Version(1, 1, 0)).load().unwrap();
    assert_eq!(upgraded.selected("midnight").name, "Midnight");
    assert!(upgraded.wardrobe.get("new-hat").is_some());
    assert!(matches!(s.refresh(&*http), Ok(Status::Current)));
    let manifest = root.join("content.manifest");
    let mut broken = fs::read(&manifest).unwrap();
    broken[0] = b'z';
    fs::write(manifest, broken).unwrap();
    assert!(matches!(s.refresh(&*http), Err(Error::BadSignature)));
    for bad in [
        entry("characters/../x.json", CAT.as_bytes()),
        entry("characters/x.json", &vec![0; 65537]),
        entry("outfits/x.exe", HAT.as_bytes()),
        entry("/characters/x.json", CAT.as_bytes()),
        [entry("characters/a.json", CAT.as_bytes()), entry("characters/b.json", CAT.as_bytes())].concat(),
    ] {
        publish(root, 2, app, "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err());
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    }
    publish(root, 2, app, "0.1.0", &entry("characters/x.json", CAT.as_bytes()));
    fs::write(root.join("desk.content/b.tmp"), b"partial").unwrap();
    assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    let Status::Installed(next) = s.refresh(&*http).unwrap() else { panic!() };
    assert_ne!(next.selected("new-cat").id, "new-cat");
    assert!(next.wardrobe.get("new-hat").is_none());
    fs::write(root.join("desk.content/b.pack"), b"broken").unwrap();
    assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert!(matches!(store(root, &url, BUILTIN).refresh(&*http), Err(Error::Offline)));
}

#[test]
fn pack_characters_support_explicit_and_default_category() {
    let mut with_cat: serde_json::Value = serde_json::from_str(CAT).unwrap();
    with_cat["id"] = "pack-duck".into();
    with_cat["category"] = "duck".into();
    let mut no_cat: serde_json::Value = serde_json::from_str(CAT).unwrap();
    no_cat["id"] = "pack-default".into();
    no_cat.as_object_mut().unwrap().remove("category");
    let mut data = entry("characters/duck.json", with_cat.to_string().as_bytes());
    data.extend(entry("characters/default.json", no_cat.to_string().as_bytes()));
    let catalog = content::decode(&data, Version(1, 0, 0), BUILTIN).unwrap();
    assert_eq!(catalog.selected("pack-duck").category, cat_core::Category::Duck);
    assert_eq!(catalog.selected("pack-default").category, cat_core::Category::Other);
}

#[test]
fn picture_requires_decodable_bounded_png() {
    let mut c: serde_json::Value = serde_json::from_str(CAT).unwrap();
    c["kind"] = "picture".into();
    for field in ["body", "coat", "ears", "eyes", "tail", "footprint"] {
        c.as_object_mut().unwrap().remove(field);
    }
    c["picture"] = serde_json::json!({"file":"x.png","placement":"centered"});
    let json = entry("characters/x.json", c.to_string().as_bytes());
    for width in [0, 32, 1025] {
        let mut png = std::io::Cursor::new(Vec::new());
        if width > 0 {
            image::RgbaImage::new(width, 32).write_to(&mut png, image::ImageFormat::Png).unwrap();
        } else {
            png.get_mut().extend(b"\x89PNG\r\n\x1a\n");
        }
        let mut data = json.clone();
        data.extend(entry("characters/x.png", png.get_ref()));
        let result = content::decode(&data, Version(1, 0, 0), BUILTIN);
        assert_eq!(result.is_ok(), width == 32, "{:?}", result.err());
    }
}

#[test]
fn rejects_character_exceeding_prim_limit_with_full_wardrobe() {
    // 长尾（18）+ 头顶毛团（+3）+ 嘴部与腮帮（+3）= 43 段基础图元，穿满 90 段内置服装后会超过 128 段上限。
    let mut c: serde_json::Value = serde_json::from_str(CAT).unwrap();
    c["id"] = "heavy-cat".into();
    c["body"]["crown_puff"] = 1.0.into();
    c["muzzle"] = serde_json::json!({
        "base_radius": 10.0,
        "length": 10.0,
        "tip_radius": 8.0,
        "drop": 5.0,
        "blend": 4.0,
        "jowls": 1.0
    });
    let data = entry("characters/heavy.json", c.to_string().as_bytes());
    let err = content::decode(&data, Version(1, 0, 0), BUILTIN).err().expect("超图元上限的角色应在加载时拒绝");
    assert!(matches!(err, Error::BadManifest(msg) if msg.contains("超过上限")));
}

#[test]
fn batch2_shapes_and_requires_are_validated_and_installable() {
    let hood_json = include_str!("../../core/outfits/18-bear-hood.json").replace("\"bear-hood\"", "\"pack-hood\"");
    let dress_json = include_str!("../../core/outfits/44-maid-dress.json").replace("\"maid-dress\"", "\"pack-dress\"");
    let apron_json = include_str!("../../core/outfits/55-maid-apron.json")
        .replace("\"maid-apron\"", "\"pack-apron\"")
        .replace("\"maid-dress\"", "\"pack-dress\"");
    let cloak_json = include_str!("../../core/outfits/53-grand-cloak.json").replace("\"grand-cloak\"", "\"pack-cloak\"");

    // 1. 通过 pack + decode + Store::refresh 安装含第二批新形状（hood/coat/drape）与 requires 的内容包
    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("outfits")).unwrap();
    fs::write(pack_dir.path().join("outfits/pack-hood.json"), &hood_json).unwrap();
    fs::write(pack_dir.path().join("outfits/pack-dress.json"), &dress_json).unwrap();
    fs::write(pack_dir.path().join("outfits/pack-apron.json"), &apron_json).unwrap();
    fs::write(pack_dir.path().join("outfits/pack-cloak.json"), &cloak_json).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);
    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v1.wardrobe.get("pack-hood").unwrap().uses_extras());
    assert!(v1.wardrobe.get("pack-dress").unwrap().uses_extras());
    assert!(v1.wardrobe.get("pack-cloak").unwrap().uses_extras());
    assert_eq!(
        v1.wardrobe.get("pack-apron").unwrap().requires,
        Some(cat_core::Requires { slot: cat_core::Slot::Body, default: Some("pack-dress".into()) })
    );

    // 2. requires.default 指向不存在的服装或错误部位的服装时，打包校验（decode）和安装（refresh）都必须拒绝
    for bad_default in ["no-such-dress", "beanie"] {
        let bad_apron = include_str!("../../core/outfits/55-maid-apron.json")
            .replace("\"maid-apron\"", "\"bad-apron\"")
            .replace("\"maid-dress\"", &format!("\"{bad_default}\""));
        let bad_bytes = entry("outfits/bad-apron.json", bad_apron.as_bytes());
        let err = content::decode(&bad_bytes, Version(2, 0, 0), BUILTIN)
            .err()
            .expect("requires.default 无效时打包校验应拒绝");
        assert!(matches!(err, Error::BadManifest(ref m) if m.contains("requires.default")), "{err:?}");

        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad_bytes);
        assert!(
            matches!(s.refresh(&*http), Err(Error::BadManifest(ref m)) if m.contains("requires.default")),
            "requires.default 无效时安装应拒绝"
        );
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0), "拒绝后应保留原可用快照");
    }

    // 3. 单件含多个同类扩展形状（如 2 个 drape）应被拒绝
    let mut double_drape: serde_json::Value = serde_json::from_str(&cloak_json).unwrap();
    double_drape["id"] = "double-drape".into();
    let first_drape = double_drape["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["type"] == "drape")
        .unwrap()
        .clone();
    double_drape["shapes"].as_array_mut().unwrap().push(first_drape);
    let dd_bytes = entry("outfits/double-drape.json", double_drape.to_string().as_bytes());
    assert!(matches!(content::decode(&dd_bytes, Version(2, 0, 0), BUILTIN), Err(Error::BadManifest(_))));

    // 4. 用户穿了 pack-dress + maid-apron（依赖 body），新内容包移除 pack-dress 后，存档可安全清理与穿戴，不崩溃
    let mut saved = cat_core::Outfit::default();
    saved.wear_slot(cat_core::Slot::Body, Some(cat_core::Worn::new("pack-dress")), &v1.wardrobe);
    saved.wear_slot(cat_core::Slot::Back, Some(cat_core::Worn::new("maid-apron")), &v1.wardrobe);
    assert_eq!(saved.get(cat_core::Slot::Body).map(|w| w.item.as_str()), Some("pack-dress"));
    assert_eq!(saved.get(cat_core::Slot::Back).map(|w| w.item.as_str()), Some("maid-apron"));

    let v2_bytes = entry("outfits/pack-hood.json", hood_json.as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v2.wardrobe.get("pack-dress").is_none());

    let mut puppet = cat_core::Puppet::with_wardrobe(&v2.characters[0], &v2.wardrobe);
    let problems = puppet.wear(&saved, &v2.wardrobe);
    assert!(problems.len() >= 2, "缺失依赖衣服及连带围裙应被跳过：{problems:?}");
    let _ = puppet.draw(&cat_core::State::default());

    let mut sanitized = saved.clone();
    assert!(sanitized.sanitize(&v2.wardrobe), "移除被依赖衣服后 sanitize 应清掉悬空围裙");
    assert!(sanitized.get(cat_core::Slot::Back).is_none());
}

#[test]
fn read_only_folder_skips_pack_download() {
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let data = entry("characters/new.json", CAT.replace("midnight", "new-cat").as_bytes());
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &data);
    lock_folder(home.path(), true);
    if fs::write(home.path().join("probe"), b"").is_ok() {
        eprintln!("当前账户不受目录权限限制（例如 root），跳过");
        lock_folder(home.path(), false);
        return;
    }
    let s = store(home.path(), &server.base_url, BUILTIN);
    let err = s.refresh(&*client(Duration::from_secs(5))).err().expect("只读目录应返回 NotWritable");
    lock_folder(home.path(), false);
    assert!(matches!(err, Error::NotWritable(_)), "{err:?}");
    let requests = server.requests.lock().unwrap();
    assert!(!requests.is_empty(), "应先请求清单");
    assert!(requests.iter().all(|r| !r.contains(".paw")), "不可写时不应下载内容包：{requests:?}");
}

#[cfg(unix)]
fn lock_folder(dir: &Path, locked: bool) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(if locked { 0o555 } else { 0o755 })).unwrap();
}

#[cfg(windows)]
fn lock_folder(dir: &Path, locked: bool) {
    let rule: &[&str] = if locked { &["/deny", "*S-1-1-0:(WD,AD)"] } else { &["/remove:d", "*S-1-1-0"] };
    let done = std::process::Command::new("icacls").arg(dir).args(rule).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "单独运行，测量目录初始化，不含 Windows 窗口和 GPU"]
fn startup() {
    let root = tempfile::tempdir().unwrap();
    let s = store(root.path(), content::URL, BUILTIN);
    let measure = |label: &str| {
        let mut times = Vec::new();
        for _ in 0..101 {
            let start = std::time::Instant::now();
            let loaded = if label == "baseline" { None } else { s.load() };
            if loaded.is_none() {
                std::hint::black_box(cat_core::builtins());
                std::hint::black_box(cat_core::Wardrobe::builtin());
            }
            times.push(start.elapsed());
            if times.len() == 101 {
                let stat = fs::read_to_string("/proc/self/status").unwrap();
                times.sort();
                println!("{label} {:?} {}", times[50], stat.lines().find(|line| line.starts_with("VmRSS:")).unwrap());
                std::hint::black_box(&loaded);
            }
        }
    };
    measure("baseline");
    measure("empty");
    let site = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let mut data = entry("characters/c.json", CAT.replace("midnight", "new-cat").as_bytes());
    data.extend(entry("outfits/h.json", HAT.replace("santa-hat", "new-hat").as_bytes()));
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &data);
    store(root.path(), &server.base_url, BUILTIN).refresh(&*client(Duration::from_secs(5))).unwrap();
    measure("installed");
}

#[test]
fn biped_character_in_content_pack_packs_validates_installs_and_draws() {
    let mut pack_duck: serde_json::Value = serde_json::from_str(DUCK).unwrap();
    pack_duck["id"] = "pack-call-duck".into();
    pack_duck["name"] = "奶油柯尔鸭".into();
    pack_duck["coat"]["fur"] = "FFF4D6".into();

    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("characters")).unwrap();
    fs::write(pack_dir.path().join("characters/pack-call-duck.json"), pack_duck.to_string()).unwrap();

    // 1. 打包与解码校验（含 Character::max_prims 的 Look::Biped 精确图元上限校验）
    let packed = content::pack(pack_dir.path()).unwrap();
    let decoded = content::decode(&packed, Version(1, 0, 0), BUILTIN).unwrap();
    let ch = decoded.selected("pack-call-duck");
    assert_eq!(ch.id, "pack-call-duck");
    assert_eq!(ch.category, cat_core::Category::Duck);
    let cat_core::Look::Biped(spec) = &ch.look else { panic!("应解析为 Look::Biped") };
    assert!(ch.max_prims(&decoded.wardrobe) <= cat_core::quadruped::MAX_PRIMS);

    // 2. 通过本地 HTTP 签名发布并安装，重启后可从本地快照加载
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &packed);
    let s = store(home.path(), &server.base_url, BUILTIN);
    let Status::Installed(installed) = s.refresh(&*client(Duration::from_secs(5))).unwrap() else { panic!() };
    assert_eq!(installed.selected("pack-call-duck").id, "pack-call-duck");
    let reloaded = s.load().expect("重启后应能加载已安装的两足内容包");
    let loaded_ch = reloaded.selected("pack-call-duck");
    assert_eq!(loaded_ch.id, "pack-call-duck");

    // 3. 验证 bare_prims 与实际裸身绘制图元数完全一致，且穿满最重套装不超 MAX_PRIMS
    let st = cat_core::State::still(cat_core::Act::Idle, 0.4, -0.8, 1.6);
    let mut bare_puppet = cat_core::Puppet::with_wardrobe(loaded_ch, &reloaded.wardrobe);
    bare_puppet.snap(&st);
    let cat_core::Drawing::Rig(bare_frame) = bare_puppet.draw(&st) else { unreachable!() };
    assert_eq!(bare_frame.prims.len(), spec.bare_prims(), "BipedSpec::bare_prims 应与实际绘制图元数一致");

    let mut heavy = cat_core::Outfit::default();
    for slot in cat_core::Slot::ALL {
        let g = reloaded.wardrobe.in_slot(slot).max_by_key(|g| g.cost());
        heavy.set(slot, g.map(|g| cat_core::Worn::new(&g.id)));
    }
    heavy.sanitize(&reloaded.wardrobe);
    bare_puppet.wear(&heavy, &reloaded.wardrobe);
    bare_puppet.snap(&st);
    let cat_core::Drawing::Rig(heavy_frame) = bare_puppet.draw(&st) else { unreachable!() };
    assert!(
        heavy_frame.prims.len() <= loaded_ch.max_prims(&reloaded.wardrobe),
        "实际满装图元 {} 不应超过 max_prims {}",
        heavy_frame.prims.len(),
        loaded_ch.max_prims(&reloaded.wardrobe)
    );
    assert!(heavy_frame.prims.len() <= cat_core::quadruped::MAX_PRIMS);

    // 4. 内容包图元上限与参数解析校验同样覆盖困困鸭（Biped + drowsy/eyelid/leg_slim/mark）
    let sleepy_src = include_str!("../../core/characters/23-sleepy-duck.json");
    let mut pack_sleepy: serde_json::Value = serde_json::from_str(sleepy_src).unwrap();
    pack_sleepy["id"] = "pack-sleepy-duck".into();
    pack_sleepy["name"] = "测试困困鸭".into();
    let sleepy_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(sleepy_dir.path().join("characters")).unwrap();
    fs::write(sleepy_dir.path().join("characters/pack-sleepy-duck.json"), pack_sleepy.to_string()).unwrap();
    let packed_sleepy = content::pack(sleepy_dir.path()).unwrap();
    let decoded_sleepy = content::decode(&packed_sleepy, Version(1, 0, 0), BUILTIN).unwrap();
    let s_ch = decoded_sleepy.selected("pack-sleepy-duck");
    assert_eq!(s_ch.category, cat_core::Category::Duck);
    let cat_core::Look::Biped(s_spec) = &s_ch.look else { panic!("应解析为 Look::Biped") };
    assert!(s_ch.max_prims(&decoded_sleepy.wardrobe) <= cat_core::quadruped::MAX_PRIMS);
    let mut s_puppet = cat_core::Puppet::with_wardrobe(s_ch, &decoded_sleepy.wardrobe);
    s_puppet.snap(&st);
    let cat_core::Drawing::Rig(s_bare) = s_puppet.draw(&st) else { unreachable!() };
    assert_eq!(s_bare.prims.len(), s_spec.bare_prims(), "困困鸭 bare_prims 应与实际绘制图元数一致");
    s_puppet.wear(&heavy, &decoded_sleepy.wardrobe);
    s_puppet.snap(&st);
    let cat_core::Drawing::Rig(s_heavy) = s_puppet.draw(&st) else { unreachable!() };
    assert!(s_heavy.prims.len() <= s_ch.max_prims(&decoded_sleepy.wardrobe));
    assert!(s_heavy.prims.len() <= cat_core::quadruped::MAX_PRIMS);
}

#[test]
fn generic_body_parts_content_pack_validates_installs_and_enforces_prim_limits() {
    let valid_chars = [
        (
            "pack-paddle.json",
            r#"{
              "schema_version": 1, "kind": "quadruped", "id": "pack-paddle", "name": "包内桨尾",
              "word": "GNAW!", "accent": "C47A3C", "anchor": { "reach": 33, "scale": 1 },
              "body": { "chub": 1.24, "head": 1.04, "body_length": 0.96, "leg_length": 0.68, "head_width": 1.12 },
              "coat": { "pattern": "belly", "fur": "7F4C2B", "fur2": "E8CEAE", "socks": "583520" },
              "eyes": { "color": "24160F", "pupil": "140B07", "pupil_size": 0.88, "size": 0.92 },
              "ears": { "shape": "round", "size": 0.66, "inner": "58351E" },
              "muzzle": { "base_radius": 10.4, "length": 13.5, "tip_radius": 8.0, "drop": 6.0, "blend": 5.2, "color": "E8CEAE", "jowls": 0.42 },
              "nose": { "reach": 1.12, "drop": 0.20, "width": 0.14, "height": 0.10, "color": "2B1A12" },
              "tail": { "shape": "paddle", "length": 1.02, "width": 1.08, "thickness": 0.95, "color": "57463D" },
              "outline": { "color": "FAFAF7", "width": 1 },
              "extras": [
                { "on": "head", "from": [19.4, -3.2, -6.3], "to": [19.4, 3.2, -6.3], "radii": [1.05, 1.05], "color": "3B2012" },
                { "on": "head", "from": [20.0, 1.48, -6.5], "to": [19.8, 1.48, -11.4], "radii": [1.45, 1.40], "mirror": true, "color": "FFFFFF", "trim": true }
              ]
            }"#,
        ),
        (
            "pack-fin.json",
            r#"{
              "schema_version": 1, "kind": "quadruped", "id": "pack-fin", "name": "包内尾鳍",
              "word": "CHOMP!", "accent": "6786A0", "anchor": { "reach": 33, "scale": 1 },
              "body": { "chub": 1.28, "head": 1.06, "body_length": 1.04, "leg_length": 0.54 },
              "coat": { "pattern": "belly", "fur": "6786A0", "fur2": "F0F4F8" },
              "eyes": { "color": "1E2833", "pupil": "10161D", "pupil_size": 0.88, "size": 0.82 },
              "ears": { "shape": "none", "size": 1 },
              "muzzle": { "base_radius": 10.6, "length": 16.5, "tip_radius": 7.6, "drop": 4.6, "blend": 5.8 },
              "tail": { "shape": "fin", "length": 0.84, "fin_size": 0.94 },
              "outline": { "color": "FAFAF7", "width": 1 },
              "extras": [
                { "on": "body", "from": [2.8, 0.0, -5.2], "to": [-8.8, 0.0, 14.5], "radii": [5.6, 2.0], "blend": 5.5, "color": "6786A0" }
              ]
            }"#,
        ),
        (
            "pack-leaf.json",
            r#"{
              "schema_version": 1, "kind": "quadruped", "id": "pack-leaf", "name": "包内菜叶",
              "word": "WOOF!", "accent": "6EC44A", "anchor": { "reach": 33, "scale": 1 },
              "body": { "chub": 1.14, "head": 1.04, "body_length": 0.96, "leg_length": 0.78, "head_width": 1.06 },
              "coat": { "pattern": "panda", "fur": "FBF6EB", "fur2": "F7FBF0" },
              "eyes": { "color": "2A1B12", "pupil": "180F09", "pupil_size": 0.88, "size": 0.98 },
              "ears": { "shape": "floppy", "size": 0.86 },
              "tail": { "shape": "thick", "length": 0.88, "base_radius": 10.4, "tip_radius": 3.4 },
              "outline": { "color": "FAFAF7", "width": 1 },
              "extras": [
                { "on": "body", "from": [7.5, 12.6, -22.0], "to": [11.5, 18.6, 3.2], "radii": [8.2, 13.4], "blend": 0.4, "mirror": true, "color": "6EC84B", "style": "leaf", "t": [0.05, 1.0] }
              ]
            }"#,
        ),
    ];

    // 1. 合法的新通用部件角色可打包、校验、签名安装与绘制
    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("characters")).unwrap();
    for (file, raw) in valid_chars {
        fs::write(pack_dir.path().join("characters").join(file), raw).unwrap();
    }
    let packed = content::pack(pack_dir.path()).unwrap();
    let decoded = content::decode(&packed, Version(1, 0, 0), BUILTIN).unwrap();
    for id in ["pack-paddle", "pack-fin", "pack-leaf"] {
        let ch = decoded.selected(id);
        assert_eq!(ch.id, id);
        assert!(ch.uses_extras());
        assert!(ch.max_prims(&decoded.wardrobe) <= cat_core::quadruped::MAX_PRIMS);
    }

    // 2. extras 数量超出 MAX_EXTRA_PRIMS (20) 的内容包应被拒绝
    let mut over_extras: serde_json::Value = serde_json::from_str(CAT).unwrap();
    over_extras["id"] = "over-extras".into();
    over_extras["tail"] = serde_json::json!({ "shape": "puff", "size": 0.8, "white": false });
    over_extras["ears"]["shape"] = "none".into();
    over_extras["extras"] = serde_json::Value::Array(
        (0..11)
            .map(|_| serde_json::json!({ "on": "body", "from": [0, 0, 0], "to": [1, 0, 1], "radii": [1, 1], "mirror": true }))
            .collect(),
    );
    let err = content::decode(&entry("characters/over.json", over_extras.to_string().as_bytes()), Version(1, 0, 0), BUILTIN)
        .err()
        .expect("extras 超过 20 段的内容包应拒绝");
    assert!(matches!(err, Error::BadManifest(ref m) if m.contains("extras") && m.contains("最多 20 个")), "{err:?}");

    // 3. extras 虽未超 20 段，但叠加长尾导致穿满全套服装超过 128 段上限时，内容包同样应拒绝
    let mut over_total: serde_json::Value = serde_json::from_str(CAT).unwrap();
    over_total["id"] = "over-total".into();
    over_total["extras"] = serde_json::Value::Array(
        (0..2)
            .map(|_| serde_json::json!({ "on": "body", "from": [0, 0, 0], "to": [1, 0, 1], "radii": [1, 1], "mirror": true }))
            .collect(),
    );
    let err =
        content::decode(&entry("characters/total.json", over_total.to_string().as_bytes()), Version(1, 0, 0), BUILTIN)
            .err()
            .expect("叠加 extras 后穿满超 128 段上限应拒绝");
    assert!(matches!(err, Error::BadManifest(ref m) if m.contains("超过上限")), "{err:?}");
}

#[test]
fn repository_content_pack_five_characters_pack_decode_and_fit_all_outfits() {
    use cat_core::{Category, Look, Outfit, Puppet, Slot, State, Worn};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let packed = content::pack(&root).expect("仓库 content/ 目录应可直接打包");
    let decoded = content::decode(&packed, Version(1, 0, 0), BUILTIN).expect("内容包应通过全部解码与图元预算校验");

    // 内置角色数（不含这 5 个扩展角色）加上内容包 5 个共 base + 5 个
    let builtins = cat_core::builtins();
    let base = builtins.len();
    assert!(base >= 20, "内置角色数异常：{base}");
    assert_eq!(decoded.characters.len(), base + 5);
    for id in ["beaver", "shark", "crocodile", "panda", "cabbage-dog"] {
        assert!(!builtins.iter().any(|c| c.id == id), "内置角色不应包含内容包角色 {id}");
    }

    let expected: [(&str, &str, Category, &str, Option<&str>, usize); 5] = [
        ("beaver", "海狸", Category::Other, "web", None, 29),
        ("shark", "鲨鱼", Category::Other, "dot", None, 31),
        ("crocodile", "鳄鱼", Category::Other, "web", None, 30),
        ("panda", "熊猫", Category::Other, "bear", None, 19),
        ("cabbage-dog", "白菜狗", Category::Dog, "dog", Some("dog-small"), 28),
    ];

    let st = State::still(cat_core::Act::Idle, 0.6, -0.85, 1.6);
    for (id, name, cat, fp, want_voice, want_bare) in expected {
        let ch = decoded.selected(id);
        assert_eq!(ch.id, id);
        assert_eq!(ch.name, name);
        assert_eq!(ch.category, cat, "{id} 分类不符");
        assert_eq!(ch.voice.as_deref(), want_voice, "{id} voice 字段不符");
        assert_eq!(ch.purr, None, "{id} 不应配置猫呼噜");
        if let Some(voice_id) = want_voice {
            assert!(decoded.sounds.get(voice_id).is_some(), "{id} 引用的内置声组 {voice_id} 应存在");
        }
        let Look::Quadruped(spec) = &ch.look else { panic!("{id} 应为四足角色") };
        assert_eq!(spec.footprint, fp, "{id} 脚印不符");
        assert!(decoded.footprints.shape(fp).is_some(), "{id} 引用的脚印形状 {fp} 应存在");
        assert_eq!(ch.bare_prims(), want_bare, "{id} 裸身图元数变动");
        assert!(ch.max_prims(&decoded.wardrobe) <= cat_core::quadruped::MAX_PRIMS, "{id} 满装超上限");

        // 逐件穿戴全部内置服装无报错
        let mut puppet = Puppet::with_wardrobe(ch, &decoded.wardrobe);
        for g in decoded.wardrobe.items() {
            let mut o = Outfit::default();
            o.wear_slot(g.slot, Some(Worn::new(&g.id)), &decoded.wardrobe);
            let probs = puppet.wear(&o, &decoded.wardrobe);
            assert!(probs.is_empty(), "{id} 穿 {} 报错：{probs:?}", g.id);
            puppet.snap(&st);
            let cat_core::Drawing::Rig(r) = puppet.draw(&st) else { unreachable!() };
            assert!(r.prims.len() <= cat_core::quadruped::MAX_PRIMS);
        }
        // 最重组合同样不超上限
        let mut heavy = Outfit::default();
        for slot in Slot::ALL {
            let g = decoded.wardrobe.in_slot(slot).max_by_key(|g| g.cost());
            heavy.set(slot, g.map(|g| Worn::new(&g.id)));
        }
        heavy.sanitize(&decoded.wardrobe);
        assert!(puppet.wear(&heavy, &decoded.wardrobe).is_empty());
        puppet.snap(&st);
        let cat_core::Drawing::Rig(r) = puppet.draw(&st) else { unreachable!() };
        assert!(r.prims.len() <= cat_core::quadruped::MAX_PRIMS);
    }
}

#[test]
fn signed_preview_skips_unknown_and_owned_items_and_cancel_keeps_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let server = Server::start(root, 0, Fault::None).unwrap();
    let s = store(root, &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));
    let mut data = entry("characters/new.json", CAT.replace("midnight", "new-cat").as_bytes());
    publish(root, 1, "deskpaw-content", "0.1.0", &data);
    assert!(matches!(s.refresh(&*http), Ok(Status::Installed(_))));
    data.extend(entry("outfits/new.json", HAT.replace("santa-hat", "new-hat").as_bytes()));
    publish(root, 4, "deskpaw-content", "0.1.0", &data);
    let path = root.join("content.manifest");
    let manifest = fs::read_to_string(&path).unwrap();
    let mut payload: serde_json::Value = serde_json::from_str(manifest.split_once('\n').unwrap().1).unwrap();
    payload["inventory"] = serde_json::json!([
 {"kind":"animal","id":"midnight"},{"kind":"animal","id":"new-cat"},
 {"kind":"future","id":"unknown","icon":"ignored"},
 {"kind":"outfit","id":"new-hat","icon":"f".repeat(3264)},
 {"kind":"move","id":"sway"},{"kind":"move","id":"look-around"},
 {"kind":"set","id":"wizard"},{"kind":"sound","id":"cat"},{"kind":"toy","id":"yarn"},
 {"kind":"track","id":"shape:cat"},{"kind":"track","id":"surface:snow"}]);
    let sign = |p: &serde_json::Value| {
        let json = p.to_string();
        let sig = common::hex(&key().sign(json.as_bytes()).to_bytes());
        fs::write(&path, format!("{sig}\n{json}")).unwrap();
    };
    sign(&payload);
    let Status::Available(o) = s.refresh_with(&*http, |_| false, |_, _| panic!()).unwrap() else { panic!() };
    assert_eq!(o.summary, "新增 1 件衣服、1 个小动作");
    assert_eq!(o.images[0].len(), 56*56*4);
    let mut expanded = payload.clone();
    expanded["inventory"].as_array_mut().unwrap().extend([
        serde_json::json!({"kind":"animal","id":"other-cat"}),
        serde_json::json!({"kind":"set","id":"new-set"}),
        serde_json::json!({"kind":"sound","id":"new-group"}),
        serde_json::json!({"kind":"toy","id":"new-toy"}),
        serde_json::json!({"kind":"track","id":"shape:star"}),
        serde_json::json!({"kind":"track","id":"surface:star"}),
    ]);
    sign(&expanded);
    let Status::Available(all) = s.refresh_with(&*http, |_| false, |_, _| panic!()).unwrap() else { panic!() };
    assert_eq!(all.total, 8);
    assert_eq!(all.first_kind, "animal");
    sign(&payload);
    assert!(!s.notified(o.version));
    s.mark_notified(o.version).unwrap();
    assert!(store(root, &server.base_url, BUILTIN).notified(o.version));
    assert!(matches!(s.refresh_with(&*http, |_| true, |n, _| n == 0), Err(Error::Interrupted)));
    assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    struct Offline;
    impl cat_update::Http for Offline {
        fn get(&self, _: &str, _: &mut dyn FnMut(&[u8]) -> cat_update::Result<()>) -> cat_update::Result<()> {
            Err(Error::Offline)
        }
    }
    assert!(matches!(s.refresh(&Offline), Err(Error::Offline)));
    assert_eq!(s.load().unwrap().version,Version(1,0,0));
    let mut bytes = fs::read(&path).unwrap();
    let idx = bytes.windows(20).position(|w| w == [b'f'; 20]).unwrap();
    bytes[idx] = b'0';
    fs::write(&path, bytes).unwrap();
    assert!(matches!(s.refresh(&*http), Err(Error::BadSignature)));
    payload["inventory"][3]["icon"] = serde_json::json!("0".repeat(3265));
    sign(&payload);
    assert!(matches!(s.refresh(&*http), Err(Error::Corrupt)));
    assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
}

#[test]
fn moves_pack_adds_revises_rejects_invalid_and_recovers_on_removal() {
    let base_sway: serde_json::Value = serde_json::from_str(include_str!("../../core/moves/01-sway.json")).unwrap();

    // 新动作：pack-look；修订内置动作：sway（延长时长并改名）
    let mut pack_look = base_sway.clone();
    pack_look["id"] = "pack-look".into();
    pack_look["name"] = "左右张望".into();
    pack_look["name_en"] = "Look Around".into();
    pack_look["duration"] = 2.2.into();
    pack_look["preview_at"] = 0.8.into();

    let mut revised_sway = base_sway.clone();
    revised_sway["name"] = "轻柔左右扭动".into();
    revised_sway["duration"] = 2.6.into();

    // 1. 打包、解码并经本地 HTTP 安装含 moves/ 的内容包
    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("moves")).unwrap();
    fs::write(pack_dir.path().join("moves/pack-look.json"), pack_look.to_string()).unwrap();
    fs::write(pack_dir.path().join("moves/sway.json"), revised_sway.to_string()).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);

    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    assert_eq!(v1.moves.get("pack-look").unwrap().name(), "左右张望");
    assert_eq!(v1.moves.get("sway").unwrap().name(), "轻柔左右扭动");
    assert_eq!(v1.moves.items().len(), cat_core::MoveLibrary::builtin().items().len() + 1);

    // 若内置版本高于内容包版本，内置修订不被旧包覆盖，但旧包独有的新动作仍可用
    let newer_builtin = store(home.path(), &server.base_url, Version(1, 1, 0)).load().unwrap();
    assert_eq!(newer_builtin.moves.get("sway").unwrap().name(), "左右扭动");
    assert!(newer_builtin.moves.get("pack-look").is_some());

    // 2. 拒绝非法动作包：未知高版本、未知字段、重复 id、越界时长、非 json 扩展名
    let mut future_ver = pack_look.clone();
    future_ver["schema_version"] = 2.into();
    let mut unknown_field = pack_look.clone();
    unknown_field["magic_script"] = "run()".into();
    let mut bad_dur = pack_look.clone();
    bad_dur["duration"] = 99.0.into();

    for bad in [
        entry("moves/future.json", future_ver.to_string().as_bytes()),
        entry("moves/unknown.json", unknown_field.to_string().as_bytes()),
        entry("moves/bad-dur.json", bad_dur.to_string().as_bytes()),
        entry("moves/bad.lua", b"return 1"),
        [
            entry("moves/a.json", pack_look.to_string().as_bytes()),
            entry("moves/b.json", pack_look.to_string().as_bytes()),
        ]
        .concat(),
    ] {
        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err(), "非法动作包应被拒绝");
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0), "拒绝后应保留上一个可用快照");
    }

    // 3. 新版内容包移除 pack-look，内置 6 个动作仍完整可用
    let v2_bytes = entry("characters/c.json", CAT.replace("midnight", "pack-only-cat").as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v2.moves.get("pack-look").is_none());
    assert_eq!(v2.moves.items().len(), cat_core::MoveLibrary::builtin().items().len());
}

fn make_test_wav(sample_rate: u32, channels: u16, samples: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + samples * usize::from(channels) * 2);
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    let data_len = (samples * usize::from(channels) * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..(samples * usize::from(channels)) {
        let v = (((i as f32) * 0.05).sin() * 2000.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[test]
fn sets_pack_add_revise_hide_missing_remove_corrupt_and_old_software() {
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));

    let pack_hat = HAT.replace("\"santa-hat\"", "\"pack-hat\"");
    let new_set = serde_json::json!({
        "schema_version": 1,
        "id": "pack-set",
        "name": "星光装",
        "outfit": {
            "head": { "item": "pack-hat" },
            "back": { "item": "cape", "colors": ["3E8EDE"] }
        }
    });
    let revised_wizard = serde_json::json!({
        "schema_version": 1,
        "id": "wizard",
        "name": "星月巫师",
        "outfit": {
            "head": { "item": "wizard-hat" },
            "back": { "item": "wizard-cloak" }
        }
    });
    let incomplete_set = serde_json::json!({
        "schema_version": 1,
        "id": "missing-piece-set",
        "name": "缺件套装",
        "outfit": {
            "head": { "item": "nonexistent-hat" },
            "back": { "item": "cape" }
        }
    });

    // 1. 新增 + 修订 + 缺衣隐藏 + 软件版本过旧检查
    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("outfits")).unwrap();
    fs::create_dir_all(pack_dir.path().join("sets")).unwrap();
    fs::write(pack_dir.path().join("outfits/pack-hat.json"), &pack_hat).unwrap();
    fs::write(pack_dir.path().join("sets/pack-set.json"), new_set.to_string()).unwrap();
    fs::write(pack_dir.path().join("sets/wizard.json"), revised_wizard.to_string()).unwrap();
    fs::write(pack_dir.path().join("sets/incomplete.json"), incomplete_set.to_string()).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    // 软件版本太旧（manifest minimum > current）
    publish(site.path(), 1, "deskpaw-content", "2.0.0", &v1_bytes);
    assert!(matches!(s.refresh(&*http), Ok(Status::RequiresSoftware(Version(2, 0, 0)))));

    // 正常安装
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);
    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    let avail: Vec<&str> = v1.sets.available(&v1.wardrobe).iter().map(|set| set.id.as_str()).collect();
    assert!(avail.contains(&"pack-set"), "新增套装应显示");
    assert!(!avail.contains(&"missing-piece-set"), "缺少衣服的套装不应显示");
    assert_eq!(v1.sets.get("wizard").unwrap().name, "星月巫师");

    // 内置版本更高时，修订不覆盖内置，但新增套装仍可用
    let newer_builtin = store(home.path(), &server.base_url, Version(1, 1, 0)).load().unwrap();
    assert_eq!(newer_builtin.sets.get("wizard").unwrap().name, "巫师");
    assert!(newer_builtin.sets.get("pack-set").is_some());

    // 2. 数据损坏与高 schema_version 被拒绝，不影响旧快照
    let mut future_set = new_set.clone();
    future_set["schema_version"] = 2.into();
    let empty_set = serde_json::json!({ "schema_version": 1, "id": "empty", "name": "空", "outfit": {} });
    for bad in [
        entry("sets/future.json", future_set.to_string().as_bytes()),
        entry("sets/empty.json", empty_set.to_string().as_bytes()),
        entry("sets/corrupt.json", b"{not json"),
        [entry("sets/a.json", new_set.to_string().as_bytes()), entry("sets/b.json", new_set.to_string().as_bytes())].concat(),
    ] {
        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err());
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    }

    // 3. 去掉套装（或去掉套装依赖的衣服）后不显示且不崩溃
    let v2_bytes = entry("sets/pack-set.json", new_set.to_string().as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(
        !v2.sets.available(&v2.wardrobe).iter().any(|set| set.id == "pack-set"),
        "缺少 pack-hat 后 pack-set 不再显示"
    );

    let v3_bytes = entry("characters/c.json", CAT.replace("midnight", "set-cleanup-cat").as_bytes());
    publish(site.path(), 3, "deskpaw-content", "0.1.0", &v3_bytes);
    let Status::Installed(v3) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v3.sets.get("pack-set").is_none());
    assert_eq!(v3.sets.get("wizard").unwrap().name, "巫师");
}

#[test]
fn sounds_pack_add_revise_remove_corrupt_limits_sources_and_old_software() {
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));

    let wav1 = make_test_wav(cat_audio::SAMPLE_RATE, 1, 4800);
    let wav2 = make_test_wav(cat_audio::SAMPLE_RATE, 1, 6000);
    let chirp_json = serde_json::json!({
        "schema_version": 1,
        "id": "pack-chirp",
        "gap_ms": 2500,
        "click": false,
        "clips": ["chirp-1.wav", "chirp-2.wav"],
        "sources": [{
            "clips": ["chirp-1.wav", "chirp-2.wav"],
            "license": "self-made",
            "author": "DeskPaw",
            "origin": "unit test generator",
            "verified_on": "2027-01-01"
        }]
    });
    let revised_cat_json = serde_json::json!({
        "schema_version": 1,
        "id": "cat",
        "gap_ms": 3000,
        "click": false,
        "clips": ["cat-rev-1.wav"],
        "sources": [{
            "clips": ["cat-rev-1.wav"],
            "license": "cc0",
            "author": "DeskPaw",
            "origin": "https://example.org/cc0-cat",
            "verified_on": "2027-01-01"
        }]
    });

    // 1. 新增 + 修订声音 + 角色引用新声音
    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("sounds")).unwrap();
    fs::create_dir_all(pack_dir.path().join("characters")).unwrap();
    fs::write(pack_dir.path().join("sounds/pack-chirp.json"), chirp_json.to_string()).unwrap();
    fs::write(pack_dir.path().join("sounds/chirp-1.wav"), &wav1).unwrap();
    fs::write(pack_dir.path().join("sounds/chirp-2.wav"), &wav2).unwrap();
    fs::write(pack_dir.path().join("sounds/cat.json"), revised_cat_json.to_string()).unwrap();
    fs::write(pack_dir.path().join("sounds/cat-rev-1.wav"), &wav1).unwrap();
    let mut voice_cat: serde_json::Value = serde_json::from_str(CAT).unwrap();
    voice_cat["id"] = "chirp-cat".into();
    voice_cat["voice"] = "pack-chirp".into();
    voice_cat.as_object_mut().unwrap().remove("purr");
    fs::write(pack_dir.path().join("characters/chirp-cat.json"), voice_cat.to_string()).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    // 软件版本过旧
    publish(site.path(), 1, "deskpaw-content", "2.0.0", &v1_bytes);
    assert!(matches!(s.refresh(&*http), Ok(Status::RequiresSoftware(Version(2, 0, 0)))));

    // 正常安装
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);
    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    assert_eq!(v1.sounds.get("pack-chirp").unwrap().clips.len(), 2);
    assert_eq!(v1.sounds.get("cat").unwrap().gap_ms, 3000);
    assert_eq!(v1.selected("chirp-cat").voice.as_deref(), Some("pack-chirp"));
    assert_eq!(v1.selected("chirp-cat").purr, None);

    // 2. 损坏/越界/无来源/孤立 WAV/高版本均被拒绝
    let mut future_sound = chirp_json.clone();
    future_sound["schema_version"] = 2.into();
    let mut no_source = chirp_json.clone();
    no_source.as_object_mut().unwrap().remove("sources");
    let mut bad_license = chirp_json.clone();
    bad_license["sources"][0]["license"] = "cc-by".into();
    let bad_rate_wav = make_test_wav(44_100, 1, 8820);
    let too_long_wav = make_test_wav(cat_audio::SAMPLE_RATE, 1, cat_audio::SAMPLE_RATE as usize * 5);

    for bad in [
        [
            entry("sounds/future.json", future_sound.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &wav1),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        [
            entry("sounds/nosrc.json", no_source.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &wav1),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        [
            entry("sounds/badlic.json", bad_license.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &wav1),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        [
            entry("sounds/rate.json", chirp_json.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &bad_rate_wav),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        [
            entry("sounds/long.json", chirp_json.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &too_long_wav),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        [
            entry("sounds/corrupt.json", chirp_json.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", b"not-a-wav"),
            entry("sounds/chirp-2.wav", &wav2),
        ]
        .concat(),
        // 未引用的孤立 WAV
        [
            entry("sounds/ok.json", chirp_json.to_string().as_bytes()),
            entry("sounds/chirp-1.wav", &wav1),
            entry("sounds/chirp-2.wav", &wav2),
            entry("sounds/orphan.wav", &wav1),
        ]
        .concat(),
    ] {
        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err(), "非法声音包应被拒绝");
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    }

    // 总音频大小超 4 MiB 限制（重复引用同样计入预算）
    let big_wav = make_test_wav(cat_audio::SAMPLE_RATE, 1, cat_audio::SAMPLE_RATE as usize * 4); // ~192 KiB
    let mut big_pack = entry("sounds/big.wav", &big_wav);
    for i in 0..4 {
        let clips: Vec<String> = (0..8).map(|_| "big.wav".into()).collect();
        let g = serde_json::json!({
            "schema_version": 1,
            "id": format!("big-{i}"),
            "clips": clips,
            "sources": [{
                "clips": ["big.wav"],
                "license": "self-made",
                "author": "DeskPaw",
                "origin": "budget test",
                "verified_on": "2027-01-01"
            }]
        });
        big_pack.extend(entry(&format!("sounds/big-{i}.json"), g.to_string().as_bytes()));
    }
    assert!(content::decode(&big_pack, Version(2, 0, 0), BUILTIN).is_err(), "超过 4 MiB 音频预算应被拒绝");

    // 3. 去掉新声音后恢复内置声音库
    let v2_bytes = entry("characters/c.json", CAT.replace("midnight", "sound-cleanup-cat").as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v2.sounds.get("pack-chirp").is_none());
    assert_eq!(v2.sounds.get("cat").unwrap().gap_ms, 4000);
}

#[test]
fn toys_pack_add_revise_remove_corrupt_and_old_software() {
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));

    let bell: serde_json::Value = serde_json::json!({
        "schema_version": 1,
        "id": "pack-bell",
        "name": "小铃铛",
        "behavior": "bat",
        "speed": 1.15,
        "scale": 1.05,
        "shadow_width": 18.0,
        "icon": { "x": 96.0, "y": 72.0, "scale": 5.0 },
        "parts": [
            { "type": "oval", "center": [0.0, 0.0], "radii": [8.0, 8.0], "halo": true, "fill": "F2C53D", "outline": true },
            { "type": "line", "from": [-6.5, -1.5], "to": [6.5, -1.5], "stroke": { "color": "7A4B2E", "width": 1.6, "alpha": 1.0 } }
        ]
    });
    let mut revised_yarn: serde_json::Value = serde_json::from_str(include_str!("../../core/toys/01-yarn.json")).unwrap();
    revised_yarn["name"] = "彩毛线球".into();
    revised_yarn["speed"] = 1.2.into();

    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("toys")).unwrap();
    fs::write(pack_dir.path().join("toys/pack-bell.json"), bell.to_string()).unwrap();
    fs::write(pack_dir.path().join("toys/yarn.json"), revised_yarn.to_string()).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    // 软件版本过旧
    publish(site.path(), 1, "deskpaw-content", "2.0.0", &v1_bytes);
    assert!(matches!(s.refresh(&*http), Ok(Status::RequiresSoftware(Version(2, 0, 0)))));

    // 正常安装：新增 + 修订
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);
    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    assert_eq!(v1.toys.get("pack-bell").unwrap().name(), "小铃铛");
    assert_eq!(v1.toys.get("yarn").unwrap().name(), "彩毛线球");
    assert_eq!(v1.toys.items().len(), cat_core::ToyLibrary::builtin().items().len() + 1);

    // 数据损坏 / 未知玩法 / 高 schema_version / 重复 id
    let mut future_toy = bell.clone();
    future_toy["schema_version"] = 2.into();
    let mut bad_behavior = bell.clone();
    bad_behavior["behavior"] = "laser".into();
    let mut bad_clip = bell.clone();
    bad_clip["parts"][0]["clip_to"] = "no-such-part".into();
    for bad in [
        entry("toys/future.json", future_toy.to_string().as_bytes()),
        entry("toys/bad.json", bad_behavior.to_string().as_bytes()),
        entry("toys/clip.json", bad_clip.to_string().as_bytes()),
        entry("toys/corrupt.json", b"{"),
        [entry("toys/a.json", bell.to_string().as_bytes()), entry("toys/b.json", bell.to_string().as_bytes())].concat(),
    ] {
        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err());
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    }

    // 去掉后恢复内置
    let v2_bytes = entry("characters/c.json", CAT.replace("midnight", "toy-cleanup-cat").as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v2.toys.get("pack-bell").is_none());
    assert_eq!(v2.toys.get("yarn").unwrap().name(), "毛线球");
}

#[test]
fn footprints_pack_add_revise_remove_corrupt_and_old_software() {
    let site = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(site.path(), 0, Fault::None).unwrap();
    let s = store(home.path(), &server.base_url, BUILTIN);
    let http = client(Duration::from_secs(5));

    let shape = serde_json::json!({
        "schema_version": 1,
        "kind": "shape",
        "id": "pack-star",
        "front": {
            "size": 1.0,
            "marks": [
                { "type": "oval", "center": [0.0, 1.5], "radii": [3.5, 2.8] },
                { "type": "oval", "center": [-3.0, -3.5], "radii": [1.4, 1.6] }
            ]
        }
    });
    let surface = serde_json::json!({
        "schema_version": 1,
        "kind": "surface",
        "id": "pack-sand",
        "name": "沙地",
        "default_seconds": 9,
        "dry_steps": 1,
        "layers": [
            { "scale": 1.12, "dy": 0.0, "color": "B8925A", "alpha": 210 },
            { "scale": 0.94, "dy": -0.2, "color": "DEC08A", "alpha": 235 }
        ]
    });
    let mut revised_snow: serde_json::Value =
        serde_json::from_str(include_str!("../../core/footprints/surface-01-snow.json")).unwrap();
    revised_snow["name"] = "厚雪".into();

    let pack_dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(pack_dir.path().join("footprints")).unwrap();
    fs::write(pack_dir.path().join("footprints/shape-pack-star.json"), shape.to_string()).unwrap();
    fs::write(pack_dir.path().join("footprints/surface-pack-sand.json"), surface.to_string()).unwrap();
    fs::write(pack_dir.path().join("footprints/surface-snow.json"), revised_snow.to_string()).unwrap();
    let v1_bytes = content::pack(pack_dir.path()).unwrap();

    // 软件版本过旧
    publish(site.path(), 1, "deskpaw-content", "2.0.0", &v1_bytes);
    assert!(matches!(s.refresh(&*http), Ok(Status::RequiresSoftware(Version(2, 0, 0)))));

    // 正常安装：新增形状 + 新增地面 + 修订内置地面
    publish(site.path(), 1, "deskpaw-content", "0.1.0", &v1_bytes);
    let Status::Installed(v1) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v1.footprints.shape("pack-star").is_some());
    assert_eq!(v1.footprints.surface("pack-sand").unwrap().name, "沙地");
    assert_eq!(v1.footprints.surface("snow").unwrap().name, "厚雪");

    // 损坏/非法值/保留名/高版本均被拒绝
    let mut future_fp = surface.clone();
    future_fp["schema_version"] = 2.into();
    let mut reserved_off = surface.clone();
    reserved_off["id"] = "off".into();
    let mut too_many_dry = surface.clone();
    too_many_dry["dry_steps"] = 20.into();
    for bad in [
        entry("footprints/future.json", future_fp.to_string().as_bytes()),
        entry("footprints/off.json", reserved_off.to_string().as_bytes()),
        entry("footprints/dry.json", too_many_dry.to_string().as_bytes()),
        entry("footprints/corrupt.json", b"nope"),
        [
            entry("footprints/a.json", surface.to_string().as_bytes()),
            entry("footprints/b.json", surface.to_string().as_bytes()),
        ]
        .concat(),
    ] {
        publish(site.path(), 2, "deskpaw-content", "0.1.0", &bad);
        assert!(s.refresh(&*http).is_err());
        assert_eq!(s.load().unwrap().version, Version(1, 0, 0));
    }

    // 去掉后恢复内置，且缺失形状可安全回退
    let v2_bytes = entry("characters/c.json", CAT.replace("midnight", "fp-cleanup-cat").as_bytes());
    publish(site.path(), 2, "deskpaw-content", "0.1.0", &v2_bytes);
    let Status::Installed(v2) = s.refresh(&*http).unwrap() else { panic!() };
    assert!(v2.footprints.shape("pack-star").is_none());
    assert!(v2.footprints.surface("pack-sand").is_none());
    assert_eq!(v2.footprints.surface("snow").unwrap().name, "雪地");
    assert_eq!(v2.footprints.paw_for("pack-star", false).0, "cat");
}
