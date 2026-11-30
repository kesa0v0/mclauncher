//! 통합 테스트용 가짜 HTTP 서버와 헬퍼.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{bail, Result};
use mcl_pack::http::Fetcher;
use sha1::Sha1;
use sha2::{Digest, Sha512};

#[derive(Default)]
pub struct FakeHttp {
    routes: HashMap<String, Vec<u8>>,
    /// 요청 기록: (메서드, URL, x-api-key)
    pub log: RefCell<Vec<(String, String, Option<String>)>>,
}

impl FakeHttp {
    pub fn route(&mut self, url: &str, body: impl Into<Vec<u8>>) {
        self.routes.insert(url.to_string(), body.into());
    }
    pub fn json(&mut self, url: &str, v: serde_json::Value) {
        self.route(url, v.to_string());
    }
    pub fn count(&self, url: &str) -> usize {
        self.log
            .borrow()
            .iter()
            .filter(|(_, u, _)| u == url)
            .count()
    }
    fn serve(&self, method: &str, url: &str, headers: &[(&str, &str)]) -> Result<Box<dyn Read>> {
        let key = headers
            .iter()
            .find(|(k, _)| *k == "x-api-key")
            .map(|(_, v)| v.to_string());
        self.log.borrow_mut().push((method.into(), url.into(), key));
        match self.routes.get(url) {
            Some(b) => Ok(Box::new(std::io::Cursor::new(b.clone()))),
            None => bail!("HTTP 404: {url}"),
        }
    }
}

impl Fetcher for FakeHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Box<dyn Read>> {
        self.serve("GET", url, headers)
    }
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        _body: &serde_json::Value,
    ) -> Result<Box<dyn Read>> {
        self.serve("POST", url, headers)
    }
}

pub fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

pub fn sha1_hex(b: &[u8]) -> String {
    hex::encode(Sha1::digest(b))
}
pub fn sha512_hex(b: &[u8]) -> String {
    hex::encode(Sha512::digest(b))
}

/// (zip 안 경로, 내용) 목록으로 zip 바이트를 만든다.
pub fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        z.start_file(*name, opt).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

pub const REMOTE_JAR: &[u8] = b"remote mod jar bytes";

/// 외부 모드 하나(첫 URL은 깨짐)와 서버 전용 모드, overrides가 있는 mrpack.
pub fn sample_mrpack() -> Vec<u8> {
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": "Base",
        "dependencies": { "minecraft": "1.21.1", "neoforge": "21.1.77" },
        "files": [
            {
                "path": "mods/remote.jar",
                "hashes": { "sha1": sha1_hex(REMOTE_JAR), "sha512": sha512_hex(REMOTE_JAR) },
                "env": { "client": "required", "server": "required" },
                "downloads": ["https://broken.example/x.jar", "https://cdn.example/remote.jar"],
                "fileSize": REMOTE_JAR.len(),
            },
            {
                "path": "mods/server-only.jar",
                "hashes": { "sha1": "00", "sha512": "00" },
                "env": { "client": "unsupported", "server": "required" },
                "downloads": ["https://cdn.example/s.jar"],
                "fileSize": 1,
            }
        ]
    });
    zip_bytes(&[
        ("modrinth.index.json", index.to_string().as_bytes()),
        ("overrides/config/base.toml", b"from mrpack"),
        ("overrides/mods/unwanted.jar", b"x"),
        ("client-overrides/options.txt", b"fov:70"),
    ])
}
