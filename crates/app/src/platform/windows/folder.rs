use super::update::Entry;
use std::path::Path;
use windows::{
    core::{Result, HSTRING},
    Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{Common::ITEMIDLIST, SHOpenFolderAndSelectItems, SHParseDisplayName},
    },
};

pub fn should_remind(entry: &Entry, measuring: bool, path: &Path) -> bool {
    *entry == Entry::Manual && !measuring && super::super::location::in_temp(path, &std::env::temp_dir())
}

#[test]
fn only_manual_launch_warns_in_temp() {
    let exe = tempfile::NamedTempFile::new().unwrap();
    assert!(should_remind(&Entry::Manual, false, exe.path()));
    assert!(!should_remind(&Entry::Manual, true, exe.path()));
    for entry in [Entry::Background, Entry::Updated, Entry::RolledBack(cat_update::Version(1, 0, 0))] {
        assert!(!should_remind(&entry, false, exe.path()));
        assert!(!should_remind(&entry, true, exe.path()));
    }
}

/// Run on a worker so Explorer cannot stall the animation or the settings window.
pub fn reveal() -> bool {
    let Ok(path) = super::exe() else { return false };
    // With no children, the absolute PIDL identifies the file to select in its parent.
    with_item(&path, |item| unsafe { SHOpenFolderAndSelectItems(item, None, 0) }).is_ok()
}

fn with_item(path: &Path, use_item: impl FnOnce(*const ITEMIDLIST) -> Result<()>) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let mut item = std::ptr::null_mut();
        let result =
            SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut item, 0, None).and_then(|_| use_item(item));
        CoTaskMemFree(Some(item.cast()));
        CoUninitialize();
        result
    }
}

#[test]
fn shell_preserves_the_exact_filename() {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows::Win32::UI::Shell::SHGetPathFromIDListW;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("程序 & tools, v1");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("桌爪 & DeskPaw, 1.exe");
    std::fs::write(&file, []).unwrap();
    with_item(&file, |item| {
        let mut buf = [0; 260];
        unsafe { SHGetPathFromIDListW(item, &mut buf) }.ok()?;
        let end = buf.iter().position(|&x| x == 0).unwrap();
        let resolved = PathBuf::from(OsString::from_wide(&buf[..end]));
        assert_eq!(resolved.canonicalize().unwrap(), file.canonicalize().unwrap());
        Ok(())
    })
    .unwrap();
}
