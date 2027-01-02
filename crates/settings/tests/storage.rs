use cat_settings::{Plaything, Settings, Store};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, ErrorKind},
};
use tempfile::tempdir;

#[test]
fn defaults_and_limits() -> io::Result<()> {
    let dir = tempdir()?;
    let mut store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!(s.selected, "midnight");
    assert_eq!(s.toy, Plaything::Yarn);
    assert!(
        s.enabled
            && s.hide_pointer == !cfg!(target_os = "macos")
            && s.show_dot
            && !s.step_aside
            && s.hide_fullscreen
            && s.naps
            && !s.sounds
    );
    assert_eq!((s.size, s.opacity, s.follow_speed, s.drag_speed(), s.sound_volume), (72., 1., 24., 40., 0.5));
    store.update(|s| {
        s.size = 0.;
        s.opacity = -1.;
        s.sound_volume = 0.;
        s.follow_speed = 12.;
    })?;
    let s = store.settings();
    assert_eq!(
        (s.size, s.opacity, s.sound_volume, s.drag_speed()),
        (36., 0.3, 0.05, 20.)
    );
    store.update(|s| {
        s.size = 200.;
        s.opacity = 2.;
        s.sound_volume = 3.;
        s.follow_speed = -1.;
    })?;
    let s = store.settings();
    assert_eq!(
        (s.size, s.opacity, s.sound_volume, s.drag_speed()),
        (150., 1., 1., 40.)
    );
    Ok(())
}

#[test]
fn partial_file_and_exit_flush() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"size":999,"future":{"k":[1,true]}}"#)?;
    {
        let mut store = Store::open(&dir)?;
        assert_eq!(store.settings().size, 150.);
        assert!(store.settings().enabled);
        for size in 50..90 {
            store.update(|s| s.size = size as f64)?;
        }
        assert!(fs::read_to_string(&path)?.contains("999"));
    }
    let value: Value = serde_json::from_slice(&fs::read(path)?)?;
    assert_eq!(value["future"], json!({"k":[1,true]}));
    assert_eq!(Store::open(dir.path())?.settings().size, 89.);
    Ok(())
}

#[test]
fn auto_save_and_retry() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    let mut store = Store::open(&dir)?;
    fs::create_dir(&path)?;
    store.update(|s| s.enabled = false)?;
    assert!(store.flush().is_err());
    fs::remove_dir(&path)?;
    store.flush()?;
    assert!(!serde_json::from_slice::<Settings>(&fs::read(&path)?)?.enabled);
    store.update(|s| s.enabled = true)?;
    for _ in 0..100 {
        if serde_json::from_slice::<Settings>(&fs::read(&path)?)?.enabled {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("automatic save timed out")
}

#[test]
fn recovery_preserves_original_bytes() -> io::Result<()> {
    let dir = tempdir()?;
    for name in ["settings.json", "characters.json"] {
        fs::write(dir.path().join(name), [255, 0, 1])?;
    }
    let store = Store::open(&dir)?;
    assert_eq!(store.settings(), &Settings::default());
    assert!(store.characters().is_empty());
    let mut count = 0;
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().unwrap() == "bak" {
            count += 1;
            assert_eq!(fs::read(path)?, [255, 0, 1]);
        } else {
            serde_json::from_slice::<Value>(&fs::read(path)?)?;
        }
    }
    assert_eq!(count, 2);
    Ok(())
}

#[test]
fn characters_and_images() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("存储 目录");
    let mut store = Store::open(&root)?;
    let source = dir.path().join("小 猫.png");
    assert_eq!(
        store.import_image(&source).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    fs::write(&source, b"picture")?;
    let key = store.import_image(&source)?;
    fs::remove_file(source)?;
    let data = json!({"image":key,"future":[{"unknown":null}]});
    let id = store.add("小 猫", data.clone())?;
    assert_eq!(
        store.add("小 猫", Value::Null).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    let copy = store.duplicate(&id, "副本")?;
    assert_ne!(id, copy);
    assert!(store.rename(&copy, "小 猫").is_err());
    store.rename(&copy, "新 名")?;
    for name in ["../escape", r"..\escape", r"C:\escape", "/escape", ".."] {
        assert!(store.add(name, Value::Null).is_err());
        assert!(store.rename(&copy, name).is_err());
        assert!(store.image(name).is_err());
    }
    store.update(|s| s.selected = id.clone())?;
    store.remove(&id)?;
    assert_eq!(store.settings().selected, "midnight");
    drop(store);
    assert!(!dir.path().join("escape").exists());
    let store = Store::open(&root)?;
    assert_eq!(store.characters().len(), 1);
    let c = &store.characters()[0];
    assert_eq!(
        (&c.id, c.name.as_str(), &c.content),
        (&copy, "新 名", &data)
    );
    assert_eq!(store.image(&key)?, b"picture");
    fs::remove_file(root.join(&key))?;
    assert_eq!(store.image(&key).unwrap_err().kind(), ErrorKind::NotFound);
    Ok(())
}

#[test]
fn toy_setting_defaults_fallbacks_and_persistence() -> io::Result<()> {
    // 1. 旧设置文件缺少 toy 字段 -> 使用默认毛线球，其他设置保留
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"selected":"fox","size":96.0}"#)?;
    {
        let store = Store::open(&dir)?;
        assert_eq!(store.settings().selected, "fox");
        assert_eq!(store.settings().size, 96.0);
        assert_eq!(store.settings().toy, Plaything::Yarn);
    }

    // 2. 无法识别的值（空串、大小写不匹配、非法字符、非字符串类型）-> 回退默认毛线球且不触发整文件备份重置
    for raw in [
        r#"{"size":96.0,"toy":""}"#,
        r#"{"size":96.0,"toy":"YARN"}"#,
        r#"{"size":96.0,"toy":"bad space"}"#,
        r#"{"size":96.0,"toy":"../escape"}"#,
        r#"{"size":96.0,"toy":123}"#,
        r#"{"size":96.0,"toy":null}"#,
        r#"{"size":96.0,"toy":true}"#,
        r#"{"size":96.0,"toy":{"kind":"fish"}}"#,
    ] {
        let dir = tempdir()?;
        fs::write(dir.path().join("settings.json"), raw)?;
        let store = Store::open(&dir)?;
        assert_eq!(store.settings().toy, Plaything::Yarn, "输入 {raw} 应回退到默认毛线球");
        assert_eq!(store.settings().size, 96.0, "输入 {raw} 不应破坏其他设置");
        let has_bak = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("bak"));
        assert!(!has_bak, "输入 {raw} 不应触发整份设置文件备份重置");
    }

    // 3. 全部 6 个内置选项以及内容包自定义玩具 ID 写入并在重启后保留
    for choice in Plaything::ALL.into_iter().chain([Plaything::Custom("pack-bell".into())]) {
        let dir = tempdir()?;
        {
            let mut store = Store::open(&dir)?;
            store.update(|s| s.toy = choice.clone())?;
            store.flush()?;
        }
        let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
        assert_eq!(saved["toy"], json!(choice.as_str()));
        let reopened = Store::open(&dir)?;
        assert_eq!(reopened.settings().toy, choice);
    }

    // 4. 内容包自定义脚印地面类型与保留秒数写入并在重启后保留；非法值回退为 Off
    {
        let dir = tempdir()?;
        {
            let mut store = Store::open(&dir)?;
            store.update(|s| {
                s.track = cat_settings::Track::parse("pack-sand");
                s.set_track_seconds(17);
            })?;
            store.flush()?;
        }
        let reopened = Store::open(&dir)?;
        assert_eq!(reopened.settings().track, cat_settings::Track::Custom("pack-sand".into()));
        assert_eq!(reopened.settings().track_seconds_for("pack-sand", 9), 17);
        assert_eq!(reopened.settings().track_seconds_for("other-sand", 9), 9);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_symlink() -> io::Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    let outside = dir.path().join("outside");
    fs::write(&outside, "{}")?;
    std::os::unix::fs::symlink(outside, root.join("settings.json"))?;
    assert!(Store::open(root).is_err());
    Ok(())
}

#[test]
fn desktop_mode_survives_restart() -> io::Result<()> {
    let old: Settings = serde_json::from_str(r#"{"size":80}"#)?;
    assert!(old.follow_cursor && old.pet_position.is_none());
    let dir = tempdir()?;
    let mut store = Store::open(&dir)?;
    store.update(|s| {
        s.follow_cursor = false;
        s.pet_position = Some([-320.5, 250.0]);
    })?;
    store.flush()?;
    drop(store);
    let reopened = Store::open(&dir)?;
    assert!(!reopened.settings().follow_cursor);
    assert_eq!(reopened.settings().pet_position, Some([-320.5, 250.0]));
    Ok(())
}

#[test]
fn legacy_and_custom_hotkeys_survive_restart() {
    use cat_settings::{DEFAULT_KEYS, Hotkey, Store};
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("settings.json"), br#"{"followCursor":false}"#).unwrap();
    let mut store = Store::open(root.path()).unwrap();
    assert!(!store.settings().follow_cursor);
    assert_eq!(store.settings().hotkeys, DEFAULT_KEYS);
    let mut keys = DEFAULT_KEYS;
    keys[0] = None;
    keys[4] = Some(Hotkey { mods: 8, vk: b'Y' });
    store.update(|s| s.hotkeys = keys).unwrap();
    store.flush().unwrap();
    drop(store);
    assert_eq!(Store::open(root.path()).unwrap().settings().hotkeys, keys);
}

#[test]
fn keyboard_interact_defaults_off_and_persists() -> io::Result<()> {
    // 旧设置文件缺少该字段时必须默认关闭
    let old: Settings = serde_json::from_str(r#"{"selected":"bunny","size":84}"#)?;
    assert!(!old.keyboard_interact);
    assert_eq!(old.selected, "bunny");

    let dir = tempdir()?;
    fs::write(dir.path().join("settings.json"), r#"{"selected":"fox"}"#)?;
    {
        let mut store = Store::open(&dir)?;
        assert!(!store.settings().keyboard_interact);
        store.update(|s| s.keyboard_interact = true)?;
        store.flush()?;
    }
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert_eq!(saved["keyboardInteract"], json!(true));
    let reopened = Store::open(&dir)?;
    assert!(reopened.settings().keyboard_interact);
    Ok(())
}

#[test]
fn click_sound_defaults_off_and_persists() -> io::Result<()> {
    let dir = tempdir()?;
    // 旧设置文件没有这一项，其余声音设置照旧
    fs::write(dir.path().join("settings.json"), r#"{"sounds":true,"soundVolume":0.8}"#)?;
    let mut store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!((s.click_sound, s.sounds, s.sound_volume), (false, true, 0.8));
    store.update(|s| s.click_sound = true)?;
    store.flush()?;
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert_eq!(saved["clickSound"], json!(true));
    assert!(Store::open(&dir)?.settings().click_sound);
    Ok(())
}

#[test]
fn motion_defaults_limits_and_reload() -> io::Result<()> {
    let dir = tempdir()?;
    let old: Settings = serde_json::from_str("{}")?;
    assert_eq!(
        (old.sleep_wait, old.fall_wait, old.chase_limit, old.bat_cursor, old.idle_moves),
        (2.5, 1.5, 1600., true, true)
    );
    assert!(old.open_settings_on_start);
    fs::write(dir.path().join("settings.json"), r#"{"sleepWait":9,"fallWait":-1,"chaseLimit":-3.5,"selected":"fox"}"#)?;
    {
        let mut store = Store::open(&dir)?;
        let s = store.settings();
        assert_eq!((s.sleep_wait, s.fall_wait, s.chase_limit, s.idle_moves), (5., 0., 1200., true));
        assert_eq!(s.selected, "fox", "一项超出范围不能丢掉其他设置");
        store.update(|s| {
            s.sleep_wait = 1.24;
            s.fall_wait = 3.5;
            s.chase_limit = 9000.;
            s.bat_cursor = false;
            s.idle_moves = false;
        })?;
        store.flush()?;
    }
    let store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!(
        (s.sleep_wait, s.fall_wait, s.chase_limit, s.bat_cursor, s.idle_moves),
        (1., 3.5, 2400., false, false)
    );
    Ok(())
}

#[test]
fn auto_save_retries_after_failure_without_flush() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    let mut store = Store::open(&dir)?;
    fs::create_dir(&path)?;
    store.update(|s| s.enabled = false)?;
    // 等首次 400ms 防抖自动保存触发并因同名目录阻塞而失败，期间不再修改也不调用 flush。
    std::thread::sleep(std::time::Duration::from_millis(550));
    assert!(path.is_dir());
    fs::remove_dir(&path)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut saved = false;
    while std::time::Instant::now() < deadline {
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(settings) = serde_json::from_slice::<Settings>(&bytes) {
                if !settings.enabled {
                    saved = true;
                    break;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(saved, "自动保存失败后障碍消失，但未自动重试落盘");

    // 长期不可写时退出（Drop）不能因重试循环而卡住。
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    store.update(|s| s.enabled = true)?;
    std::thread::sleep(std::time::Duration::from_millis(550));
    let start = std::time::Instant::now();
    drop(store);
    assert!(start.elapsed() < std::time::Duration::from_secs(1), "退出时被失败重试阻塞");
    Ok(())
}

#[test]
fn outline_defaults_limits_compatibility_and_persistence() -> io::Result<()> {
    // 1. 旧设置文件缺少描边字段 -> 使用默认值（width=1.0，color=None）
    let dir = tempdir()?;
    fs::write(dir.path().join("settings.json"), r#"{"selected":"fox","size":88.0}"#)?;
    {
        let store = Store::open(&dir)?;
        let s = store.settings();
        assert_eq!(s.selected, "fox");
        assert_eq!(s.size, 88.0);
        assert_eq!(s.outline_width, 1.0);
        assert_eq!(s.outline_color, None);
        assert_eq!(s.outline_rgb(), None);
    }

    // 2. 非法 outlineColor 值 -> 回退 None，不破坏其他设置、不生成 .bak
    for raw in [
        r#"{"size":88.0,"outlineColor":"xyz"}"#,
        r#"{"size":88.0,"outlineColor":""}"#,
        r##"{"size":88.0,"outlineColor":"#12345"}"##,
        r#"{"size":88.0,"outlineColor":123}"#,
        r#"{"size":88.0,"outlineColor":true}"#,
        r#"{"size":88.0,"outlineColor":null}"#,
    ] {
        let dir = tempdir()?;
        fs::write(dir.path().join("settings.json"), raw)?;
        let store = Store::open(&dir)?;
        assert_eq!(store.settings().outline_color, None, "输入 {raw}");
        assert_eq!(store.settings().size, 88.0, "输入 {raw}");
        let has_bak = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("bak"));
        assert!(!has_bak, "输入 {raw} 不应触发整份设置文件备份重置");
    }

    // 3. 范围钳制、十六进制大小写/井号规范化、重启保留
    let dir = tempdir()?;
    fs::write(
        dir.path().join("settings.json"),
        r##"{"outlineWidth":5.5,"outlineColor":"#7ab8e8"}"##,
    )?;
    {
        let mut store = Store::open(&dir)?;
        assert_eq!(store.settings().outline_width, 2.0);
        assert_eq!(store.settings().outline_color.as_deref(), Some("7AB8E8"));
        assert_eq!(store.settings().outline_hex(), Some(0x7ab8e8));
        store.update(|s| {
            s.outline_width = -1.0;
            s.outline_color = Some("2b2833".into());
        })?;
        assert_eq!(store.settings().outline_width, 0.0);
        assert_eq!(store.settings().outline_color.as_deref(), Some("2B2833"));
        store.update(|s| {
            s.outline_width = 1.45;
            s.outline_color = Some("#f3a6b8".into());
        })?;
        store.flush()?;
    }
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert_eq!(saved["outlineWidth"], json!(1.45));
    assert_eq!(saved["outlineColor"], json!("F3A6B8"));
    let reopened = Store::open(&dir)?;
    assert_eq!(reopened.settings().outline_width, 1.45);
    assert_eq!(reopened.settings().outline_color.as_deref(), Some("F3A6B8"));
    Ok(())
}

#[test]
fn removed_frog_selected_falls_back_to_default_preserving_other_settings() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        r#"{
            "selected": "frog",
            "size": 108.0,
            "opacity": 0.85,
            "followCursor": false,
            "petPosition": [-240.0, 180.0],
            "toy": "fish",
            "sounds": false,
            "soundVolume": 0.7,
            "outlineWidth": 1.4,
            "outlineColor": "7AB8E8",
            "outfits": {
                "midnight": {"schema_version": 1, "head": {"item": "beanie", "colors": ["2F8F83"]}}
            },
            "presets": [{"name": "保留搭配", "schema_version": 1}]
        }"#,
    )?;
    {
        let mut store = Store::open(&dir)?;
        let s = store.settings();
        assert_eq!(s.selected, "midnight", "旧设置选了青蛙时应自动切换到默认角色");
        assert_eq!(s.size, 108.0);
        assert_eq!(s.opacity, 0.85);
        assert!(!s.follow_cursor);
        assert_eq!(s.pet_position, Some([-240.0, 180.0]));
        assert_eq!(s.toy, Plaything::Fish);
        assert!(!s.sounds);
        assert_eq!(s.sound_volume, 0.7);
        assert_eq!(s.outline_width, 1.4);
        assert_eq!(s.outline_color.as_deref(), Some("7AB8E8"));
        assert!(s.outfits.contains_key("midnight"));
        assert_eq!(s.presets.len(), 1);
        let has_bak = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|ext| ext.to_str()) == Some("bak"));
        assert!(!has_bak, "迁移青蛙设置不应触发坏文件备份重置");
        // 修改其他设置并落盘后，selected 也稳定保存为默认角色
        store.update(|s| s.size = 112.0)?;
        store.flush()?;
    }
    let reopened = Store::open(&dir)?;
    assert_eq!(reopened.settings().selected, "midnight");
    assert_eq!(reopened.settings().size, 112.0);
    assert!(!reopened.settings().follow_cursor);
    assert_eq!(reopened.settings().toy, Plaything::Fish);
    assert_eq!(reopened.settings().outline_color.as_deref(), Some("7AB8E8"));
    Ok(())
}

#[test]
fn character_category_and_disabled_idle_moves_compatibility() -> io::Result<()> {
    // 1. 旧设置文件缺少这两个字段时，自动取默认值且保留原有闲置设置
    let dir = tempdir()?;
    fs::write(
        dir.path().join("settings.json"),
        r#"{"selected":"fox","idleMoves":false,"batCursor":false,"toy":"fish"}"#,
    )?;
    {
        let store = Store::open(&dir)?;
        let s = store.settings();
        assert_eq!(s.character_category, "all");
        assert!(s.disabled_idle_moves.is_empty());
        assert!(s.idle_move_enabled("sway"));
        assert!(!s.idle_moves && !s.bat_cursor && s.toy == Plaything::Fish);
    }

    // 2. 非法值容错：回退默认值且不触发 .bak 备份重置
    for raw in [
        r#"{"size":88.0,"characterCategory":"unknown","disabledIdleMoves":"bad"}"#,
        r#"{"size":88.0,"characterCategory":123,"disabledIdleMoves":[123,null,"","  SWAY  ","sway"]}"#,
    ] {
        let dir = tempdir()?;
        fs::write(dir.path().join("settings.json"), raw)?;
        let store = Store::open(&dir)?;
        assert_eq!(store.settings().character_category, "all");
        assert_eq!(store.settings().size, 88.0);
        let has_bak = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("bak"));
        assert!(!has_bak, "输入 {raw} 不应触发坏文件备份重置");
    }

    // 3. 写入、排序去重、重启保留
    let dir = tempdir()?;
    {
        let mut store = Store::open(&dir)?;
        store.update(|s| {
            s.character_category = "dog".into();
            s.set_idle_move_enabled("spin", false);
            s.set_idle_move_enabled("hop", false);
            s.set_idle_move_enabled("spin", false);
        })?;
        store.flush()?;
    }
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert_eq!(saved["characterCategory"], json!("dog"));
    assert_eq!(saved["disabledIdleMoves"], json!(["hop", "spin"]));
    let reopened = Store::open(&dir)?;
    assert_eq!(reopened.settings().character_category, "dog");
    assert!(!reopened.settings().idle_move_enabled("hop"));
    assert!(!reopened.settings().idle_move_enabled("spin"));
    assert!(reopened.settings().idle_move_enabled("loaf"));
    Ok(())
}

#[test]
fn coat_colors_persistence_compatibility_and_content_pack_safety() -> io::Result<()> {
    // 1. 旧存档没有 coats 字段：正常加载为空，未改毛色时不写入多余字段
    let dir = tempdir()?;
    fs::write(dir.path().join("settings.json"), r#"{"selected":"marmalade","size":80.0}"#)?;
    {
        let mut store = Store::open(&dir)?;
        assert!(store.settings().coats.is_empty());
        assert!(!store.settings().has_coat_override("marmalade"));
        assert!(store.settings().coat_colors("marmalade").is_empty());
        store.update(|s| s.size = 84.0)?;
        store.flush()?;
    }
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert!(saved.get("coats").is_none(), "未改过毛色时不应落盘空 coats");

    // 2. 畸形或损坏的 coats 值安全清洗，不破坏其他设置、不触发 .bak 备份重置
    for raw in [
        r#"{"size":88.0,"coats":123}"#,
        r#"{"size":88.0,"coats":"bad"}"#,
        r##"{"size":88.0,"coats":{"marmalade":"bad","fox":{"fur":"xyz","fur2":"#3e8ede","": "112233","inner":99},"":{"fur":"112233"}}}"##,
    ] {
        let dir = tempdir()?;
        fs::write(dir.path().join("settings.json"), raw)?;
        let store = Store::open(&dir)?;
        assert_eq!(store.settings().size, 88.0, "输入 {raw}");
        let has_bak = fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("bak"));
        assert!(!has_bak, "输入 {raw} 不应触发坏文件备份重置");
    }

    // 3. 每个角色独立保存、只保存改过的项、恢复单个或全部后自动清理空键，并兼容内容包新增/移除的角色与部位键
    let dir = tempdir()?;
    {
        let mut store = Store::open(&dir)?;
        store.update(|s| {
            s.set_coat_color("marmalade", "fur", Some(0x3e8ede));
            s.set_coat_color("marmalade", "fur2", Some(0x112233));
            s.set_coat_color("call-duck", "fur", Some(0xffee88));
            s.set_coat_color("call-duck", "beak", Some(0xff9922));
            s.set_coat_color("removed-pack-pet", "wing", Some(0xabcdef));
        })?;
        assert_eq!(store.settings().coat_hex("marmalade", "fur"), Some(0x3e8ede));
        assert_eq!(store.settings().coat_hex("call-duck", "beak"), Some(0xff9922));
        // 去掉单个部位只影响该部位；全部去掉后自动删掉角色键
        store.update(|s| s.set_coat_color("marmalade", "fur2", None))?;
        assert_eq!(store.settings().coats["marmalade"].len(), 1);
        store.update(|s| s.reset_coat("call-duck"))?;
        assert!(!store.settings().has_coat_override("call-duck"));
        assert!(store.settings().has_coat_override("marmalade"));
        assert!(store.settings().has_coat_override("removed-pack-pet"));
        store.flush()?;
    }
    let saved: Value = serde_json::from_slice(&fs::read(dir.path().join("settings.json"))?)?;
    assert_eq!(saved["coats"]["marmalade"], json!({"fur": "3E8EDE"}));
    assert_eq!(saved["coats"]["removed-pack-pet"], json!({"wing": "ABCDEF"}));
    assert!(saved["coats"].get("call-duck").is_none());
    let reopened = Store::open(&dir)?;
    assert_eq!(reopened.settings().coat_hex("marmalade", "fur"), Some(0x3e8ede));
    assert_eq!(reopened.settings().coat_hex("removed-pack-pet", "wing"), Some(0xabcdef));
    Ok(())
}

#[test]
fn selected_santa_becomes_midnight_with_removable_hat() -> io::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"selected":"santa","outlineWidth":1.4,"outlineColor":"ABCDEF"}"#)?;
    let mut store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!(s.selected, "midnight");
    assert_eq!(
        s.outfits["midnight"],
        json!({
            "schema_version": 1, "head": {"item":"santa-hat","colors":["D8392F"]}
        })
    );
    assert_eq!(s.outline_width, 1.4);
    assert_eq!(s.outline_color.as_deref(), Some("ABCDEF"));
    let saved: Settings = serde_json::from_slice(&fs::read(path)?)?;
    assert_eq!(&saved, s);

    store.update(|s| {
        s.outfits.remove("midnight");
    })?;
    store.flush()?;
    drop(store);
    let reopened = Store::open(&dir)?;
    assert_eq!(reopened.settings().selected, "midnight");
    assert!(reopened.settings().outfits.is_empty());
    Ok(())
}

#[test]
fn inactive_santa_transfers_saved_style_without_changing_current_pet() -> io::Result<()> {
    let dir = tempdir()?;
    let cap = json!({"schema_version":1,"head":{"item":"cap"}});
    let fox = json!({"schema_version":1});
    fs::write(
        dir.path().join("settings.json"),
        json!({
            "selected":"fox", "outfits":{"santa":cap,"fox":fox},
            "coats":{"santa":{"fur":"112233"},"fox":{"fur":"445566"}}
        })
        .to_string(),
    )?;
    let store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!(s.selected, "fox");
    assert_eq!(s.outfits["fox"], fox);
    assert_eq!(s.coat_hex("fox", "fur"), Some(0x445566));
    assert_eq!(s.outfits["midnight"], cap);
    assert_eq!(s.coat_hex("midnight", "fur"), Some(0x112233));
    assert!(!s.outfits.contains_key("santa"));
    assert!(!s.coats.contains_key("santa"));
    Ok(())
}

#[test]
fn existing_midnight_style_wins_even_when_explicitly_undressed() -> io::Result<()> {
    let dir = tempdir()?;
    let bare = json!({"schema_version":1});
    fs::write(
        dir.path().join("settings.json"),
        json!({
            "selected":"santa","outfits":{"midnight":bare,"santa":{"schema_version":1,"head":{"item":"cap"}}},
            "coats":{"midnight":{"fur":"ABCDEF"},"santa":{"fur":"112233"}}
        })
        .to_string(),
    )?;
    let store = Store::open(&dir)?;
    let s = store.settings();
    assert_eq!(s.selected, "midnight");
    assert_eq!(s.outfits["midnight"], bare);
    assert_eq!(s.coat_hex("midnight", "fur"), Some(0xabcdef));
    assert!(!s.outfits.contains_key("santa"));
    assert!(!s.coats.contains_key("santa"));
    Ok(())
}

#[test]
fn old_typing_preference_is_inert() -> io::Result<()> {
    for old in [
        json!({"hideTyping":true}),
        json!({"hide_typing":true,"sounds":false}),
        json!({"hideTyping":true,"sounds":true}),
    ] {
        let dir = tempdir()?;
        fs::write(dir.path().join("settings.json"), old.to_string())?;
        let mut store = Store::open(&dir)?;
        assert!(!store.settings().step_aside && store.settings().hide_fullscreen);
        assert_eq!(store.settings().sounds, old["sounds"] == true);
        store.update(|s| {
            s.step_aside = true;
            s.hide_fullscreen = false;
        })?;
        store.flush()?;
        drop(store);
        let reopened = Store::open(&dir)?;
        assert!(reopened.settings().step_aside && !reopened.settings().hide_fullscreen);
    }
    Ok(())
}
