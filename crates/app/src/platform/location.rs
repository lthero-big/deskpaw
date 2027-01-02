use std::path::Path;

/// Resolve junctions, symbolic links and Windows short names before comparing whole ancestors.
pub fn in_temp(exe: &Path, temp: &Path) -> bool {
    let (Ok(file), Ok(root)) = (exe.canonicalize(), temp.canonicalize()) else { return false };
    file.ancestors().skip(1).any(|dir| same_directory(dir, &root))
}

#[cfg(windows)]
fn same_directory(a: &Path, b: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    let wide = |p: &Path| p.as_os_str().encode_wide().collect::<Vec<_>>();
    unsafe { CompareStringOrdinal(&wide(a), &wide(b), true) == CSTR_EQUAL }
}

#[cfg(not(windows))]
fn same_directory(a: &Path, b: &Path) -> bool {
    a == b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_real_descendants_of_temp() {
        let root = tempfile::tempdir().unwrap();
        let temp = root.path().join("Temp");
        for (dir, inside) in [
            ("Temp", true),
            ("Temp/中文 & files, 1", true),
            ("Temp-old", false),
            ("MyTemp", false),
            ("apps/Temp", false),
        ] {
            let folder = root.path().join(dir);
            std::fs::create_dir_all(&folder).unwrap();
            let exe = folder.join("桌爪 & app, 1.exe");
            std::fs::write(&exe, []).unwrap();
            assert_eq!(in_temp(&exe, &temp), inside);
        }
        let link = root.path().join("alias");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&temp, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(&temp, &link).is_err() {
            return;
        } // Requires developer mode or privilege.
        assert!(in_temp(&link.join("桌爪 & app, 1.exe"), &temp));
        assert!(in_temp(&temp.join("桌爪 & app, 1.exe"), &link));
    }

    #[cfg(windows)]
    #[test]
    fn mixed_case_and_short_names() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        use windows::{core::HSTRING, Win32::Storage::FileSystem::GetShortPathNameW};
        let root = tempfile::tempdir().unwrap();
        let temp = root.path().join("Temporary Files");
        std::fs::create_dir(&temp).unwrap();
        let exe = temp.join("DeskPaw.exe");
        std::fs::write(&exe, []).unwrap();
        assert!(in_temp(&exe, &root.path().join("TEMPORARY FILES")));
        let mut buf = [0; 1024];
        let n = unsafe { GetShortPathNameW(&HSTRING::from(temp.as_os_str()), Some(&mut buf)) } as usize;
        assert!(n > 0 && n < buf.len());
        let short = std::path::PathBuf::from(OsString::from_wide(&buf[..n]));
        assert!(in_temp(&exe, &short));
        assert!(in_temp(&short.join("DeskPaw.exe"), &temp));
    }
}
