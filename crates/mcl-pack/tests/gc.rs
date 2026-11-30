mod common;

use std::fs;
use std::path::Path;

use common::*;
use mcl_core::object_rel_path;
use mcl_pack::gc::{gc, GcOptions};
use mcl_pack::publish::{publish, rollback, versions, Outcome, PublishArgs};
use sha2::{Digest, Sha256};

fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn do_publish(root: &Path, version: &str) {
    let args = PublishArgs {
        config: root.join("pack.toml"),
        out: root.join("public"),
        version: Some(version.into()),
        force: false,
        curseforge_key: None,
        notes: None,
        log: Default::default(),
    };
    assert!(matches!(
        publish(&args, &FakeHttp::default()).unwrap(),
        Outcome::Published { .. }
    ));
    // published_at 은 초 단위라 순서가 확실하도록 버전마다 시각을 다르게 맞춘다
    let p = root.join(format!("public/packs/main/versions/{version}.json"));
    let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    m["published_at"] = format!("2026-01-0{}T00:00:00Z", &version[1..]).into();
    fs::write(&p, m.to_string()).unwrap();
}

#[test]
fn gc_removes_unreferenced_objects_and_old_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("public");
    write(
        &root.join("pack.toml"),
        "name = \"main\"\nminecraft = \"1.21.1\"\nloader = { type = \"neoforge\", version = \"1\" }\n[[layer]]\ndir = \"src\"\n",
    );
    let obj = |s: &str| out.join(object_rel_path(&sha(s)));

    write(&root.join("src/mods/a.jar"), "a1");
    write(&root.join("src/mods/keep.jar"), "keep");
    do_publish(root, "v1");
    write(&root.join("src/mods/a.jar"), "a2");
    do_publish(root, "v2");
    write(&root.join("src/mods/a.jar"), "a3");
    do_publish(root, "v3");

    // 버전을 지우지 않으면 모든 오브젝트가 참조됨
    let r = gc(&out, &GcOptions::default()).unwrap();
    assert_eq!((r.removed_objects, r.kept_objects), (0, 4));

    // dry-run 은 아무것도 지우지 않는다
    let r = gc(
        &out,
        &GcOptions {
            keep_versions: Some(1),
            dry_run: true,
        },
    )
    .unwrap();
    assert_eq!(r.removed_versions, vec!["main/v2", "main/v1"]);
    assert_eq!(r.removed_objects, 2);
    assert!(obj("a1").is_file());

    // v2 로 롤백한 상태에서 최근 1개만 남기면: 최신(v3) + 현재(v2) 유지, v1 삭제
    rollback(&out, "main", "v2").unwrap();
    let r = gc(
        &out,
        &GcOptions {
            keep_versions: Some(1),
            dry_run: false,
        },
    )
    .unwrap();
    assert_eq!(r.removed_versions, vec!["main/v1"]);
    assert_eq!(r.removed_objects, 1);
    assert!(!obj("a1").exists());
    assert!(obj("a2").is_file() && obj("a3").is_file() && obj("keep").is_file());
    assert_eq!(
        versions(&out, "main").unwrap(),
        vec![("v2".into(), true), ("v3".into(), false)]
    );
    assert!(rollback(&out, "main", "v1").is_err());
}

#[test]
fn lock_blocks_concurrent_work() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("public");
    let _held = mcl_pack::lock::Lock::acquire(&out).unwrap();
    let err = format!("{:#}", gc(&out, &GcOptions::default()).unwrap_err());
    assert!(err.contains("다른 작업"), "{err}");
    drop(_held);
    assert!(gc(&out, &GcOptions::default()).is_ok());
}
