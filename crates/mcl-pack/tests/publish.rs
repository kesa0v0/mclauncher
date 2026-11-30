mod common;

use std::fs;

use common::*;
use mcl_core::{object_rel_path, Manifest, Policy};
use mcl_pack::publish::{publish, rollback, versions, Outcome, PublishArgs};
use sha2::{Digest, Sha256};

#[test]
fn publish_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("public");

    fs::write(root.join("base.mrpack"), sample_mrpack()).unwrap();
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

    let mut http = FakeHttp::default();
    http.route("https://cdn.example/remote.jar", REMOTE_JAR);
    let args = PublishArgs {
        config: root.join("pack.toml"),
        out: out.clone(),
        version: Some("v1".into()),
        force: false,
        curseforge_key: None,
        notes: None,
        log: Default::default(),
    };
    let Outcome::Published { manifest: m, .. } = publish(&args, &http).unwrap() else {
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
    assert_eq!(
        m.files[0].sha256,
        hex::encode(Sha256::digest(b"from server"))
    );
    // 외부 파일: 첫 URL 실패 후 두 번째에서 받고, 오브젝트로도 저장됨
    assert_eq!(m.files[1].urls.len(), 2);
    assert_eq!(http.count("https://cdn.example/remote.jar"), 1);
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
        publish(&args2, &http).unwrap(),
        Outcome::Unchanged { .. }
    ));
    assert_eq!(http.count("https://cdn.example/remote.jar"), 1);

    // 파일 하나 수정 → v2
    write(&root.join("server/mods/server-mod.jar"), "server mod v2");
    let Outcome::Published { diff, .. } = publish(&args2, &http).unwrap() else {
        panic!()
    };
    assert_eq!(diff.changed, vec!["mods/server-mod.jar"]);

    // 변경 로그: 최신순, 메모는 나중에 고칠 수 있음
    let log = mcl_pack::publish::changelog(&out, "main").unwrap();
    let vs: Vec<_> = log.entries.iter().map(|e| e.version.as_str()).collect();
    assert_eq!(vs, ["v2", "v1"]);
    assert_eq!(log.entries[0].changed, ["mods/server-mod.jar"]);
    assert!(log.entries[0].notes.is_none());
    mcl_pack::publish::set_notes(&out, "main", "v2", Some(" 서버 모드 수정\r\n2줄 ".into()))
        .unwrap();
    let log = mcl_pack::publish::changelog(&out, "main").unwrap();
    assert_eq!(log.entries[0].notes.as_deref(), Some("서버 모드 수정\n2줄"));
    assert!(mcl_pack::publish::set_notes(&out, "main", "nope", None).is_err());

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
