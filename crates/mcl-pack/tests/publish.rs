use std::cell::Cell;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::rc::Rc;

use anyhow::Result;
use mcl_core::{object_rel_path, Manifest, Policy};
use mcl_pack::publish::{publish, rollback, versions, Outcome, PublishArgs};
use mcl_pack::store::Fetcher;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

const REMOTE_JAR: &[u8] = b"remote mod jar bytes";

struct FakeFetcher(Rc<Cell<usize>>);
impl Fetcher for FakeFetcher {
    fn fetch(&self, url: &str) -> Result<Box<dyn Read>> {
        self.0.set(self.0.get() + 1);
        match url {
            "https://broken.example/x.jar" => anyhow::bail!("404"),
            _ => Ok(Box::new(REMOTE_JAR)),
        }
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn make_mrpack(path: &Path) {
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": "1.0.0",
        "name": "Base",
        "dependencies": { "minecraft": "1.21.1", "neoforge": "21.1.77" },
        "files": [
            {
                "path": "mods/remote.jar",
                "hashes": {
                    "sha1": hex::encode(Sha1::digest(REMOTE_JAR)),
                    "sha512": hex::encode(Sha512::digest(REMOTE_JAR)),
                },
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
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let opt = zip::write::SimpleFileOptions::default();
    z.start_file("modrinth.index.json", opt).unwrap();
    z.write_all(index.to_string().as_bytes()).unwrap();
    z.start_file("overrides/config/base.toml", opt).unwrap();
    z.write_all(b"from mrpack").unwrap();
    z.start_file("overrides/mods/unwanted.jar", opt).unwrap();
    z.write_all(b"x").unwrap();
    z.start_file("client-overrides/options.txt", opt).unwrap();
    z.write_all(b"fov:70").unwrap();
    z.finish().unwrap();
}

#[test]
fn publish_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("public");

    make_mrpack(&root.join("base.mrpack"));
    // 마크 서버 폴더 흉내: mods/config 외에 world, server.properties 도 있음
    write(&root.join("server/mods/server-mod.jar"), "server mod");
    write(&root.join("server/config/base.toml"), "from server");
    write(&root.join("server/server.properties"), "x");
    write(&root.join("server/world/level.dat"), "x");
    write(&root.join("extras/shaderpacks/cool.zip"), "shader");
    write(&root.join("extras/config/secret.toml"), "admin only");

    write(
        &root.join("pack.toml"),
        r#"
name = "main"
remove = ["mods/unwanted.jar"]

[[layer]]
mrpack = "base.mrpack"

[[layer]]
dir = "server"
include = ["mods/", "config/"]

[[layer]]
dir = "extras"

[policy]
"config/" = "ask"
"config/secret.toml" = "keep-local"
"options.txt" = "once"
"#,
    );

    let calls = Rc::new(Cell::new(0));
    let args = PublishArgs {
        config: root.join("pack.toml"),
        out: out.clone(),
        version: Some("v1".into()),
        force: false,
    };
    let Outcome::Published { manifest: m, .. } =
        publish(&args, Box::new(FakeFetcher(calls.clone()))).unwrap()
    else {
        panic!("expected publish")
    };

    assert_eq!(m.minecraft, "1.21.1");
    assert_eq!(m.loader.version, "21.1.77");
    let paths: Vec<_> = m
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.policy))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("config/base.toml", Policy::Ask),
            ("mods/remote.jar", Policy::Overwrite),
            ("mods/server-mod.jar", Policy::Overwrite),
            ("options.txt", Policy::Once),
            ("shaderpacks/cool.zip", Policy::Overwrite),
        ]
    );
    // 뒤 레이어(서버 폴더)가 mrpack overrides를 덮어씀
    let base_cfg = &m.files[0];
    assert_eq!(base_cfg.sha256, hex::encode(Sha256::digest(b"from server")));
    // 외부 파일: 첫 URL 실패 후 두 번째에서 받고, 오브젝트로도 저장됨
    let remote = &m.files[1];
    assert_eq!(remote.urls.len(), 2);
    assert_eq!(calls.get(), 2);
    for f in &m.files {
        assert!(out.join(object_rel_path(&f.sha256)).is_file(), "{}", f.path);
    }
    let latest: Manifest =
        serde_json::from_slice(&fs::read(out.join("packs/main/latest.json")).unwrap()).unwrap();
    assert_eq!(latest, m);
    assert!(out.join("packs/index.json").is_file());

    // 변경 없음 → 새 버전 안 만듦, 외부 파일도 캐시로 재다운로드 안 함
    let args2 = PublishArgs {
        version: Some("v2".into()),
        ..args
    };
    assert!(matches!(
        publish(&args2, Box::new(FakeFetcher(calls.clone()))).unwrap(),
        Outcome::Unchanged { .. }
    ));
    assert_eq!(calls.get(), 2);

    // 파일 하나 수정 → v2
    write(&root.join("server/mods/server-mod.jar"), "server mod v2");
    let Outcome::Published { diff, .. } =
        publish(&args2, Box::new(FakeFetcher(calls.clone()))).unwrap()
    else {
        panic!()
    };
    assert_eq!(diff.changed, vec!["mods/server-mod.jar"]);

    assert_eq!(
        versions(&out, "main").unwrap(),
        vec![("v1".into(), false), ("v2".into(), true)]
    );
    rollback(&out, "main", "v1").unwrap();
    assert_eq!(
        versions(&out, "main").unwrap(),
        vec![("v1".into(), true), ("v2".into(), false)]
    );
}
