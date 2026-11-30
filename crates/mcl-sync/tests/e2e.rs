//! mcl-pack 으로 publish 한 결과를 가짜 HTTP로 서빙하고 mcl-sync 로 동기화하는 시나리오.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Result};
use mcl_core::RelPath;
use mcl_pack::publish::{publish, Outcome, PublishArgs};
use mcl_sync::http::Http;
use mcl_sync::prism::Prism;
use mcl_sync::sync::{self, Resolution};
use mcl_sync::Remote;

const BASE: &str = "https://mc.test/mcl";

/// BASE 아래 요청을 public 폴더에서 서빙한다.
struct FsHttp {
    root: PathBuf,
    log: Mutex<Vec<String>>,
}

impl Http for FsHttp {
    fn get(&self, url: &str) -> Result<Box<dyn Read>> {
        self.log.lock().unwrap().push(url.to_string());
        let Some(rel) = url.strip_prefix(&format!("{BASE}/")) else {
            bail!("HTTP 404")
        };
        match fs::read(self.root.join(rel)) {
            Ok(b) => Ok(Box::new(std::io::Cursor::new(b))),
            Err(_) => bail!("HTTP 404"),
        }
    }
}

struct NoNet;
impl mcl_pack::http::Fetcher for NoNet {
    fn get(&self, url: &str, _: &[(&str, &str)]) -> Result<Box<dyn Read>> {
        bail!("no network: {url}")
    }
    fn post_json(
        &self,
        url: &str,
        _: &[(&str, &str)],
        _: &serde_json::Value,
    ) -> Result<Box<dyn Read>> {
        bail!("no network: {url}")
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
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
        publish(&args, &NoNet).unwrap(),
        Outcome::Published { .. }
    ));
}

fn pack_toml(root: &Path, loader_version: &str) {
    write(
        &root.join("pack.toml"),
        &format!(
            r#"
name = "main"
minecraft = "1.21.1"
loader = {{ type = "neoforge", version = "{loader_version}" }}

[[layer]]
dir = "src"

[policy]
"config/" = "ask"
"options.txt" = "once"
"#
        ),
    );
}

#[test]
fn full_cycle() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let src = root.join("src");

    // ── v1 배포 ──
    pack_toml(root, "21.1.77");
    write(&src.join("mods/a.jar"), "a1");
    write(&src.join("mods/b.jar"), "b1");
    write(&src.join("config/c.toml"), "x = 1\ny = 1\n");
    write(&src.join("options.txt"), "fov:70");
    do_publish(root, "v1");

    let http = FsHttp {
        root: root.join("public"),
        log: Mutex::new(vec![]),
    };
    let remote = Remote::new(BASE, &http);
    assert_eq!(remote.index().unwrap().packs[0].name, "main");

    let prism = Prism::portable(root.join("prism"));
    let inst = prism.instance("main");
    let game = inst.game_dir();

    // ── 첫 동기화 ──
    let m = remote.manifest("main").unwrap();
    prism.write_instance(&inst, &m, "메인 서버").unwrap();
    let p = sync::prepare(&inst, m).unwrap();
    assert_eq!(p.summary().download, 4);
    let calls = Mutex::new(0);
    sync::download(&inst, &remote, &p, 4, &|pr| {
        *calls.lock().unwrap() += 1;
        assert!(pr.done <= pr.total);
    })
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), 4);
    let r = sync::apply(&inst, p, &HashMap::new()).unwrap();
    assert_eq!(r.written, 4);
    assert!(r.backup_dir.is_none());
    assert_eq!(read(&game.join("mods/a.jar")), "a1");
    assert_eq!(read(&game.join("options.txt")), "fov:70");
    assert!(!inst.staging_dir().exists(), "staging 정리됨");
    let mmc: serde_json::Value =
        serde_json::from_str(&read(&inst.dir.join("mmc-pack.json"))).unwrap();
    assert_eq!(mmc["components"][1]["uid"], "net.neoforged");
    assert_eq!(mmc["components"][1]["version"], "21.1.77");
    assert!(read(&inst.dir.join("instance.cfg")).contains("name=\"메인 서버\""));

    // 다시 하면 할 일 없음
    let p = sync::prepare(&inst, remote.manifest("main").unwrap()).unwrap();
    assert!(p.is_up_to_date());

    // ── 유저가 이것저것 수정 ──
    write(&game.join("config/c.toml"), "x = 1\ny = 99\n"); // 설정 수정
    write(&game.join("options.txt"), "fov:110"); // 옵션 수정
    write(&game.join("mods/user.jar"), "mine"); // 직접 넣은 모드

    // ── v2 배포: a 삭제, b 변경, d 추가, config 변경, 로더 업데이트 ──
    pack_toml(root, "21.1.80");
    fs::remove_file(src.join("mods/a.jar")).unwrap();
    write(&src.join("mods/b.jar"), "b2");
    write(&src.join("mods/d.jar"), "d1");
    write(&src.join("config/c.toml"), "x = 2\ny = 1\n");
    do_publish(root, "v2");

    let m = remote.manifest("main").unwrap();
    assert_eq!(m.version, "v2");
    prism.write_instance(&inst, &m, "메인 서버").unwrap();
    let mmc = read(&inst.dir.join("mmc-pack.json"));
    assert!(mmc.contains("21.1.80"));

    let p = sync::prepare(&inst, m).unwrap();
    let s = p.summary();
    assert_eq!((s.download, s.delete, s.conflicts), (2, 1, 1));
    let conflict = p.conflicts()[0].clone();
    assert_eq!(conflict.path.as_str(), "config/c.toml");
    sync::download(&inst, &remote, &p, 4, &|_| {}).unwrap();

    // UI가 보여줄 diff
    let d = mcl_sync::diff::unified(&game.join("config/c.toml"), &inst.staged(&conflict.sha256))
        .unwrap()
        .unwrap();
    assert!(d.contains("-y = 99") && d.contains("+x = 2"), "{d}");

    // 충돌을 결정하지 않으면 적용 거부, 아무것도 바뀌지 않음
    assert!(sync::apply(&inst, p, &HashMap::new()).is_err());
    assert_eq!(read(&game.join("mods/b.jar")), "b1");

    // 다시 준비 (이미 받은 파일은 다시 받지 않음)
    let before = http.log.lock().unwrap().len();
    let p = sync::prepare(&inst, remote.manifest("main").unwrap()).unwrap();
    sync::download(&inst, &remote, &p, 4, &|_| {}).unwrap();
    assert_eq!(
        http.log.lock().unwrap().len(),
        before + 1,
        "manifest 요청만 추가됨"
    );

    let res = HashMap::from([(
        RelPath::new("config/c.toml").unwrap(),
        Resolution::TakeRemote,
    )]);
    let r = sync::apply(&inst, p, &res).unwrap();
    assert_eq!((r.written, r.deleted), (3, 1));

    assert!(!game.join("mods/a.jar").exists(), "서버에서 빠진 모드 삭제");
    assert_eq!(read(&game.join("mods/b.jar")), "b2");
    assert_eq!(read(&game.join("mods/d.jar")), "d1");
    assert_eq!(read(&game.join("mods/user.jar")), "mine", "유저 모드 유지");
    assert_eq!(read(&game.join("options.txt")), "fov:110", "once 파일 유지");
    assert_eq!(read(&game.join("config/c.toml")), "x = 2\ny = 1\n");
    let backup = r.backup_dir.unwrap();
    assert_eq!(
        read(&backup.join("config/c.toml")),
        "x = 1\ny = 99\n",
        "유저 설정 백업"
    );

    let state = inst.state().unwrap();
    assert_eq!(state.version.as_deref(), Some("v2"));
    assert!(sync::prepare(&inst, remote.manifest("main").unwrap())
        .unwrap()
        .is_up_to_date());
}

#[test]
fn corrupted_download_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    pack_toml(root, "21.1.77");
    write(&root.join("src/mods/a.jar"), "good");
    do_publish(root, "v1");

    // 서버의 오브젝트를 변조
    let objects = root.join("public/objects");
    let shard = fs::read_dir(&objects).unwrap().find_map(|e| {
        let p = e.unwrap().path();
        (p.is_dir() && p.file_name().unwrap().len() == 2).then_some(p)
    });
    let obj = fs::read_dir(shard.unwrap())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&obj, "evil").unwrap();

    let http = FsHttp {
        root: root.join("public"),
        log: Mutex::new(vec![]),
    };
    let remote = Remote::new(BASE, &http);
    let inst = Prism::portable(root.join("prism")).instance("main");
    let p = sync::prepare(&inst, remote.manifest("main").unwrap()).unwrap();
    let err = format!(
        "{:#}",
        sync::download(&inst, &remote, &p, 2, &|_| {}).unwrap_err()
    );
    assert!(err.contains("불일치"), "{err}");
    assert!(sync::apply(&inst, p, &HashMap::new()).is_err());
    assert!(!inst.game_dir().join("mods/a.jar").exists());
}
