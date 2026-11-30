//! Modrinth / CurseForge 레이어 (가짜 API 응답 사용)

mod common;

use std::fs;
use std::path::Path;

use common::*;
use mcl_core::{LoaderKind, Manifest};
use mcl_pack::publish::{publish, Outcome, PublishArgs};

fn args(root: &Path, key: Option<&str>) -> PublishArgs {
    PublishArgs {
        config: root.join("pack.toml"),
        out: root.join("public"),
        version: None,
        force: false,
        curseforge_key: key.map(String::from),
        log: Default::default(),
    }
}

fn published(o: Outcome) -> Manifest {
    match o {
        Outcome::Published { manifest, .. } => manifest,
        o => panic!("expected publish, got {o:?}"),
    }
}

#[test]
fn modrinth_project_layer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        &root.join("pack.toml"),
        "name = \"m\"\n[[layer]]\nmodrinth = \"base-pack\"\nversion = \"1.0.0\"\n",
    );

    let pack = sample_mrpack();
    let mut http = FakeHttp::default();
    let file = |url: &str, bytes: &[u8]| {
        serde_json::json!({
            "url": url, "filename": "Base.mrpack", "primary": true, "size": bytes.len(),
            "hashes": { "sha1": sha1_hex(bytes), "sha512": sha512_hex(bytes) }
        })
    };
    http.json(
        "https://api.modrinth.com/v2/project/base-pack/version",
        serde_json::json!([
            { "id": "NEW", "version_number": "1.1.0", "date_published": "2026-02-01T00:00:00Z",
              "files": [file("https://cdn.example/new.mrpack", b"nope")] },
            { "id": "OLD", "version_number": "1.0.0", "date_published": "2026-01-01T00:00:00Z",
              "files": [file("https://cdn.example/base.mrpack", &pack)] },
        ]),
    );
    http.route("https://cdn.example/base.mrpack", pack);
    http.route("https://cdn.example/remote.jar", REMOTE_JAR);

    let m = published(publish(&args(root, None), &http).unwrap());
    assert_eq!(m.loader.kind, LoaderKind::Neoforge);
    let paths: Vec<_> = m.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "config/base.toml",
            "mods/remote.jar",
            "mods/unwanted.jar",
            "options.txt"
        ]
    );
    assert_eq!(http.count("https://cdn.example/new.mrpack"), 0);
}

const CF: &str = "https://api.curseforge.com/v1";

fn cf_file(id: u64, name: &str, url: Option<&str>, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "id": id, "modId": 0, "displayName": name, "fileName": name,
        "downloadUrl": url, "fileLength": bytes.len(),
        "hashes": [ { "value": sha1_hex(bytes), "algo": 1 }, { "value": "md5", "algo": 2 } ]
    })
}

fn curseforge_fixture(http: &mut FakeHttp) {
    let manifest = serde_json::json!({
        "minecraft": { "version": "1.21.1", "modLoaders": [ { "id": "neoforge-21.1.77", "primary": true } ] },
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "name": "CF Pack",
        "files": [
            { "projectID": 10, "fileID": 100, "required": true },
            { "projectID": 11, "fileID": 110, "required": true },
            { "projectID": 12, "fileID": 120, "required": true },
            { "projectID": 13, "fileID": 130, "required": false },
        ],
        "overrides": "overrides"
    });
    let zip = zip_bytes(&[
        ("manifest.json", manifest.to_string().as_bytes()),
        ("overrides/config/cf.toml", b"cf config"),
    ]);

    http.json(
        &format!("{CF}/mods/search?gameId=432&classId=4471&slug=cf-pack"),
        serde_json::json!({ "data": [ { "id": 1, "slug": "cf-pack", "classId": 4471, "mainFileId": 5 } ] }),
    );
    http.json(
        &format!("{CF}/mods/1/files/5"),
        serde_json::json!({ "data": cf_file(5, "CF Pack 1.0", Some("https://edge.example/pack.zip"), &zip) }),
    );
    http.route("https://edge.example/pack.zip", zip);
    http.json(
        &format!("{CF}/mods/files"),
        serde_json::json!({ "data": [
            cf_file(100, "jei.jar", Some("https://edge.example/jei.jar"), b"jei"),
            cf_file(110, "blocked.jar", None, b"blocked"),
            cf_file(120, "shader.zip", Some("https://edge.example/shader.zip"), b"shader"),
        ] }),
    );
    http.json(
        &format!("{CF}/mods"),
        serde_json::json!({ "data": [
            { "id": 10, "slug": "jei", "classId": 6, "mainFileId": 100 },
            { "id": 11, "slug": "blocked", "classId": 6, "mainFileId": 110,
              "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/blocked" } },
            { "id": 12, "slug": "shader", "classId": 6552, "mainFileId": 120 },
        ] }),
    );
    http.route("https://edge.example/jei.jar", &b"jei"[..]);
    http.route("https://edge.example/shader.zip", &b"shader"[..]);
}

#[test]
fn curseforge_layer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        &root.join("pack.toml"),
        "name = \"cf\"\n[[layer]]\ncurseforge = \"cf-pack\"\n\n[[layer]]\ndir = \"extras\"\n",
    );
    fs::create_dir_all(root.join("extras")).unwrap();
    let mut http = FakeHttp::default();
    curseforge_fixture(&mut http);

    // 키가 없으면 실패
    let err = publish(&args(root, None), &http).unwrap_err();
    assert!(format!("{err:#}").contains("CurseForge API 키"), "{err:#}");

    // 배포 제한 파일이 있으면 어디서 받아야 하는지 알려주며 실패
    let err = format!(
        "{:#}",
        publish(&args(root, Some("KEY")), &http).unwrap_err()
    );
    assert!(err.contains("mods/blocked.jar"), "{err}");
    assert!(
        err.contains("https://www.curseforge.com/minecraft/mc-mods/blocked/files/110"),
        "{err}"
    );

    // 직접 받아서 extras에 넣으면 성공
    write(&root.join("extras/mods/blocked.jar"), "blocked");
    let m = published(publish(&args(root, Some("KEY")), &http).unwrap());
    assert_eq!(m.minecraft, "1.21.1");
    assert_eq!(m.loader.version, "21.1.77");
    let paths: Vec<_> = m
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.urls.len()))
        .collect();
    assert_eq!(
        paths,
        [
            ("config/cf.toml", 0),
            ("mods/blocked.jar", 0),
            ("mods/jei.jar", 1),
            ("shaderpacks/shader.zip", 1),
        ]
    );
    // API 호출에는 키가 붙고, CDN 다운로드에는 붙지 않는다
    for (_, url, key) in http.log.borrow().iter() {
        assert_eq!(url.starts_with(CF), key.as_deref() == Some("KEY"), "{url}");
    }
}
