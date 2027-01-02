//! 打包脚本的输出能被程序接受。脚本在 Linux 上运行，使用当场生成的临时密钥。
#![cfg(target_os = "linux")]

mod common;

use cat_update::{parse_public_key, Check, Config, Updater, Version};
use common::{
    client,
    server::{Fault, Server},
};
use std::{fs, path::Path, process::Command, time::Duration};

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let done = Command::new(program).args(args).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if done.status.success() {
        Ok(text(&done.stdout))
    } else {
        Err(text(&done.stderr))
    }
}

#[test]
fn packaged_update_is_accepted() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/package-update.sh");
    let temp = tempfile::tempdir().unwrap();
    let path = |name: &str| temp.path().join(name).to_str().unwrap().to_owned();
    let (key, exe, site) = (path("key.pem"), path("demo.exe"), path("site"));
    run("openssl", &["genpkey", "-algorithm", "ed25519", "-out", &key]).unwrap();
    run("chmod", &["600", &key]).unwrap();
    fs::write(path("built"), b"new program").unwrap();
    fs::write(&exe, b"old program").unwrap();

    let public = run(script, &["--key", &key, "--public-key"]).unwrap();
    let package = |key: &str, version: &str| {
        run(script, &["--key", key, "--app", "demo", "--version", version, "--exe", &path("built"), "--out", &site])
    };
    package(&key, "1.2.0").unwrap();
    assert!(package(&key, "1.2").is_err());

    let server = Server::start(Path::new(&site), 0, Fault::None).unwrap();
    let updater = Updater::new(Config {
        app: "demo".into(),
        exe: exe.clone().into(),
        current: Version(1, 1, 9),
        base_url: server.base_url,
        public_key: parse_public_key(&public).unwrap(),
        download_timeout: Duration::from_secs(10),
    })
    .unwrap();
    let http = client(Duration::from_secs(5));
    let Check::Available(update) = updater.check(&*http).unwrap() else { panic!() };
    updater.download(&*http, &update).unwrap();
    updater.install().unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"new program");

    // 别人能读的私钥、放在仓库里的私钥都会被拒绝
    run("chmod", &["644", &key]).unwrap();
    assert!(package(&key, "1.2.0").unwrap_err().contains("chmod 600"));
    run("chmod", &["600", &key]).unwrap();
    run("git", &["init", "-q", &path("repo")]).unwrap();
    let inside = path("repo/key.pem");
    run("cp", &["-p", &key, &inside]).unwrap();
    assert!(package(&inside, "1.2.0").unwrap_err().contains("git"));

    // macOS .app 整包更新打包与验签解包替换
    let new_bundle = temp.path().join("mac-built/DeskPaw.app");
    fs::create_dir_all(new_bundle.join("Contents/MacOS")).unwrap();
    fs::write(new_bundle.join("Contents/Info.plist"), b"plist-v2").unwrap();
    fs::write(new_bundle.join("Contents/MacOS/deskpaw"), b"macos-v2").unwrap();
    let mac_site = temp.path().join("mac-site");
    run(
        script,
        &[
            "--key",
            &key,
            "--app",
            "deskpaw-macos-arm64",
            "--version",
            "1.2.0",
            "--bundle",
            new_bundle.to_str().unwrap(),
            "--out",
            mac_site.to_str().unwrap(),
        ],
    )
    .unwrap();

    let installed_app = temp.path().join("apps/DeskPaw.app");
    let installed_exe = installed_app.join("Contents/MacOS/deskpaw");
    fs::create_dir_all(installed_exe.parent().unwrap()).unwrap();
    fs::write(installed_app.join("Contents/Info.plist"), b"plist-v1").unwrap();
    fs::write(&installed_exe, b"macos-v1").unwrap();

    let mac_server = Server::start(&mac_site, 0, Fault::None).unwrap();
    let mac_updater = Updater::new(Config {
        app: "deskpaw-macos-arm64".into(),
        exe: installed_exe.clone(),
        current: Version(1, 0, 0),
        base_url: mac_server.base_url,
        public_key: parse_public_key(&public).unwrap(),
        download_timeout: Duration::from_secs(10),
    })
    .unwrap()
    .with_manifest(cat_update::MACOS_ARM64_MANIFEST);
    let Check::Available(mac_update) = mac_updater.check(&*http).unwrap() else { panic!() };
    mac_updater.download(&*http, &mac_update).unwrap();
    mac_updater.install().unwrap();
    assert_eq!(fs::read(&installed_exe).unwrap(), b"macos-v2");
    assert_eq!(fs::read(installed_app.join("Contents/Info.plist")).unwrap(), b"plist-v2");
}
