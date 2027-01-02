#![allow(dead_code)]

#[cfg(not(any(windows, target_os = "macos")))]
#[path = "../../src/bin/update-demo/plain_http.rs"]
mod plain_http;
#[path = "../../src/bin/update-test-server/server.rs"]
pub mod server;

use cat_update::Http;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};

/// 固定的测试密钥，没有其他用途。
pub fn key() -> SigningKey {
    SigningKey::from_bytes(&[42; 32])
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 被测的真实客户端：Windows 上是 WinHTTP，macOS 上是 NSURLSession。
pub fn client(idle: Duration) -> Box<dyn Http> {
    #[cfg(windows)]
    return Box::new(cat_update::WinHttp::new(idle));
    #[cfg(target_os = "macos")]
    return Box::new(cat_update::MacHttp::new(idle));
    #[cfg(not(any(windows, target_os = "macos")))]
    return Box::new(plain_http::PlainHttp::new(idle));
}

pub fn publish(dir: &Path, app: &str, version: &str, program: &[u8], key: &SigningKey) {
    let file = format!("{app}-{version}.exe");
    std::fs::write(dir.join(&file), program).unwrap();
    let sha256 = hex(&Sha256::digest(program));
    let json =
        serde_json::json!({ "app": app, "version": version, "file": file, "size": program.len(), "sha256": sha256 })
            .to_string();
    let signature = hex(&key.sign(json.as_bytes()).to_bytes());
    std::fs::write(dir.join(cat_update::MANIFEST), format!("{signature}\n{json}")).unwrap();
}
