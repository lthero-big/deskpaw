//! 通过真实的网络连接测试检查与下载。每种失败之后，现有程序都必须原样不动。

mod common;

use cat_update::{Check, Config, Error, Update, Updater, Version, MANIFEST};
use common::{
    client, key, publish,
    server::{Fault, Server},
};
use ed25519_dalek::SigningKey;
use std::{
    fs,
    net::TcpListener,
    path::PathBuf,
    time::{Duration, Instant},
};

const OLD: &[u8] = b"old program";
const IDLE: Duration = Duration::from_secs(5);

struct Setup {
    home: tempfile::TempDir,
    site: tempfile::TempDir,
    server: Server,
    program: Vec<u8>,
}

impl Setup {
    fn new(version: &str, fault: Fault) -> Self {
        let (home, site) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(home.path().join("demo.exe"), OLD).unwrap();
        let program: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
        publish(site.path(), "demo", version, &program, &key());
        let server = Server::start(site.path(), 0, fault).unwrap();
        Self { home, site, server, program }
    }
    fn exe(&self) -> PathBuf {
        self.home.path().join("demo.exe")
    }
    fn updater_at(&self, base_url: &str, download_timeout: Duration) -> Updater {
        Updater::new(Config {
            app: "demo".into(),
            exe: self.exe(),
            current: Version(1, 0, 0),
            base_url: base_url.into(),
            public_key: key().verifying_key().to_bytes(),
            download_timeout,
        })
        .unwrap()
    }
    fn updater(&self) -> Updater {
        self.updater_at(&self.server.base_url, Duration::from_secs(60))
    }
    fn available(&self) -> Update {
        match self.updater().check(&*client(IDLE)).unwrap() {
            Check::Available(update) => update,
            other => panic!("{other:?}"),
        }
    }
    fn check_error(&self) -> Error {
        let error = self.updater().check(&*client(IDLE)).unwrap_err();
        self.assert_untouched();
        error
    }
    fn download_error(&self) -> Error {
        let update = self.available();
        let error = self.updater().download(&*client(IDLE), &update).unwrap_err();
        self.assert_untouched();
        error
    }
    fn assert_untouched(&self) {
        assert_eq!(fs::read(self.exe()).unwrap(), OLD);
        assert_eq!(self.updater().ready().unwrap(), None);
        assert!(matches!(self.updater().install(), Err(Error::NothingToInstall)));
        assert_eq!(fs::read(self.exe()).unwrap(), OLD);
        assert!(!self.home.path().join("demo.update/new.part").exists());
    }
}

#[test]
fn new_version_is_downloaded_and_installed() {
    let s = Setup::new("1.0.1", Fault::None);
    let update = s.available();
    assert_eq!((update.version(), update.size()), (Version(1, 0, 1), 300_000));
    s.updater().download(&*client(IDLE), &update).unwrap();
    assert_eq!(fs::read(s.exe()).unwrap(), OLD, "下载不能改动程序");
    assert_eq!(s.updater().ready().unwrap(), Some(Version(1, 0, 1)));

    // 已经下载好时不再联网
    let before = s.server.requests.lock().unwrap().len();
    s.updater().download(&*client(IDLE), &update).unwrap();
    assert_eq!(s.server.requests.lock().unwrap().len(), before);

    s.updater().install().unwrap();
    assert_eq!(fs::read(s.exe()).unwrap(), s.program);
}

#[test]
fn requests_carry_nothing_about_the_user() {
    let s = Setup::new("2.0.0", Fault::None);
    let update = s.available();
    s.updater().download(&*client(IDLE), &update).unwrap();
    let requests = s.server.requests.lock().unwrap();
    // 清单和程序各一次，加上各自的跳转
    assert_eq!(requests.len(), 4, "{requests:#?}");
    for request in requests.iter() {
        let mut lines = request.trim_end().lines();
        let first = lines.next().unwrap();
        assert!(first.starts_with("GET /") && !first.contains('?'), "{first}");
        for header in lines {
            let (name, value) = header.split_once(": ").unwrap();
            match name.to_ascii_lowercase().as_str() {
                "host" | "connection" | "accept" | "accept-encoding" => {}
                "accept-language" if cfg!(target_os = "macos") && value.trim().is_empty() => {}
                "user-agent" => assert_eq!(value, "updater"),
                _ => panic!("多余的请求头：{header}"),
            }
        }
    }
}

#[test]
fn same_or_lower_version_is_up_to_date() {
    for version in ["1.0.0", "0.9.9"] {
        let s = Setup::new(version, Fault::None);
        assert!(matches!(s.updater().check(&*client(IDLE)).unwrap(), Check::UpToDate));
        s.assert_untouched();
    }
}

#[test]
fn offline() {
    let s = Setup::new("2.0.0", Fault::None);
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let updater = s.updater_at(&format!("http://127.0.0.1:{port}"), IDLE);
    let error = updater.check(&*client(IDLE)).unwrap_err();
    assert!(matches!(error, Error::Offline), "{error:?}");
    let error = updater.download(&*client(IDLE), &s.available()).unwrap_err();
    assert!(matches!(error, Error::Offline), "{error:?}");
    s.assert_untouched();
}

#[test]
fn stalled_download_times_out() {
    let s = Setup::new("2.0.0", Fault::Stall);
    let update = s.available();
    let started = Instant::now();
    let error = s.updater().download(&*client(Duration::from_secs(1)), &update).unwrap_err();
    assert!(matches!(error, Error::Timeout), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
    s.assert_untouched();
}

#[test]
fn endless_download_times_out() {
    let s = Setup::new("2.0.0", Fault::Drip);
    let update = s.available();
    let updater = s.updater_at(&s.server.base_url, Duration::from_secs(1));
    let error = updater.download(&*client(IDLE), &update).unwrap_err();
    assert!(matches!(error, Error::Timeout), "{error:?}");
    s.assert_untouched();
}

#[test]
fn interrupted_download() {
    let error = Setup::new("2.0.0", Fault::Truncate).download_error();
    assert!(matches!(error, Error::Interrupted), "{error:?}");
}

#[test]
fn tampered_program() {
    let error = Setup::new("2.0.0", Fault::Tamper).download_error();
    assert!(matches!(error, Error::Corrupt), "{error:?}");
}

#[test]
fn program_longer_than_signed() {
    let s = Setup::new("2.0.0", Fault::None);
    let mut longer = s.program.clone();
    longer.push(0);
    fs::write(s.site.path().join("demo-2.0.0.exe"), longer).unwrap();
    let error = s.download_error();
    assert!(matches!(error, Error::Corrupt), "{error:?}");
}

#[test]
fn wrong_signature() {
    // 用别的密钥签名
    let s = Setup::new("2.0.0", Fault::None);
    publish(s.site.path(), "demo", "2.0.0", &s.program, &SigningKey::from_bytes(&[1; 32]));
    assert!(matches!(s.check_error(), Error::BadSignature));

    // 签名之后改了版本号
    publish(s.site.path(), "demo", "2.0.0", &s.program, &key());
    let path = s.site.path().join(MANIFEST);
    fs::write(&path, fs::read_to_string(&path).unwrap().replace("\"2.0.0\"", "\"9.0.0\"")).unwrap();
    assert!(matches!(s.check_error(), Error::BadSignature));

    // 不是清单，例如网络登录页
    fs::write(&path, "<html>\nlogin</html>").unwrap();
    assert!(matches!(s.check_error(), Error::BadSignature));
}

#[test]
fn manifest_problems() {
    let s = Setup::new("2.0.0", Fault::None);
    publish(s.site.path(), "other-app", "2.0.0", &s.program, &key());
    assert!(matches!(s.check_error(), Error::BadManifest(_)));
    fs::write(s.site.path().join(MANIFEST), vec![b'0'; 100_000]).unwrap();
    assert!(matches!(s.check_error(), Error::BadManifest(_)));
    fs::remove_file(s.site.path().join(MANIFEST)).unwrap();
    assert!(matches!(s.check_error(), Error::Http(404)));
}

#[test]
fn read_only_folder_is_reported() {
    let s = Setup::new("2.0.0", Fault::None);
    let update = s.available();
    let dir = s.home.path();
    lock_folder(dir, true);
    if fs::write(dir.join("probe"), b"").is_ok() {
        eprintln!("当前账户不受目录权限限制（例如 root），跳过");
        lock_folder(dir, false);
        return;
    }
    let error = s.updater().download(&*client(IDLE), &update).unwrap_err();
    let hint = s.updater().check_writable().unwrap_err();
    lock_folder(dir, false);
    assert!(matches!(error, Error::NotWritable(_)), "{error:?}");
    assert!(matches!(hint, Error::NotWritable(_)), "{hint:?}");
    s.assert_untouched();
}

#[cfg(unix)]
fn lock_folder(dir: &std::path::Path, locked: bool) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(if locked { 0o555 } else { 0o755 })).unwrap();
}

#[cfg(windows)]
fn lock_folder(dir: &std::path::Path, locked: bool) {
    // S-1-1-0 是“所有人”；禁止新建文件和子目录
    let rule: &[&str] = if locked { &["/deny", "*S-1-1-0:(WD,AD)"] } else { &["/remove:d", "*S-1-1-0"] };
    let done = std::process::Command::new("icacls").arg(dir).args(rule).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}
