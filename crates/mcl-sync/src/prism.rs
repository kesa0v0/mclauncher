//! Prism Launcher 연동.
//!
//! 우리 앱과 함께 포터블 모드로 배포된 Prism을 백엔드처럼 쓴다.
//! - 인스턴스 설정(`instance.cfg`, `mmc-pack.json`)을 직접 작성해 MC/로더 버전을 맞춘다.
//!   로더 설치와 Java는 Prism이 실행 시 알아서 처리한다.
//! - 로그인 정보는 Prism의 `accounts.json` 을 읽기만 한다.
//! - 실행은 명령줄 옵션(`--dir`, `--launch`, `--server`)으로 한다.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result};
use mcl_core::{LoaderKind, Manifest};
use serde_json::{json, Value};

use crate::sync::Instance;

pub struct Prism {
    /// Prism 데이터 폴더 (포터블 모드면 실행 파일이 있는 폴더)
    pub data_dir: PathBuf,
    /// 실행 파일. 동기화만 할 때는 없어도 된다.
    pub exe: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub active: bool,
}

pub const EXE_NAME: &str = if cfg!(windows) {
    "prismlauncher.exe"
} else {
    "prismlauncher"
};

impl Prism {
    /// 포터블 Prism 폴더에서 연다.
    pub fn portable(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let exe = dir.join(EXE_NAME);
        Prism {
            exe: exe.is_file().then_some(exe),
            data_dir: dir,
        }
    }

    pub fn instance(&self, id: &str) -> Instance {
        Instance::new(self.data_dir.join("instances").join(id))
    }

    /// 인스턴스 설정을 manifest에 맞춘다. 유저가 Prism에서 바꾼 다른 설정은 유지한다.
    pub fn write_instance(&self, inst: &Instance, m: &Manifest, display_name: &str) -> Result<()> {
        std::fs::create_dir_all(inst.game_dir())?;
        write_instance_cfg(&inst.dir.join("instance.cfg"), display_name)?;
        write_mmc_pack(&inst.dir.join("mmc-pack.json"), m)
    }

    /// 로그인된 계정 목록 (accounts.json). 형식이 바뀌어도 죽지 않도록 느슨하게 읽는다.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        let path = self.data_dir.join("accounts.json");
        let v: Value = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).context("accounts.json 파싱 실패")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        Ok(v["accounts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| {
                Some(Account {
                    name: a["profile"]["name"].as_str()?.to_string(),
                    active: a["active"].as_bool().unwrap_or(false),
                })
            })
            .collect())
    }

    fn command(&self) -> Result<Command> {
        let exe = self
            .exe
            .as_ref()
            .context("Prism Launcher 실행 파일을 찾을 수 없음")?;
        let mut c = Command::new(exe);
        c.arg("--dir").arg(&self.data_dir);
        Ok(c)
    }

    /// Prism 창을 연다 (로그인 안내용).
    pub fn open(&self) -> Result<Child> {
        Ok(self.command()?.spawn()?)
    }

    /// 인스턴스를 실행한다. `server`를 주면 접속까지 한다.
    pub fn launch(&self, id: &str, server: Option<&str>) -> Result<Child> {
        let mut c = self.command()?;
        c.arg("--launch").arg(id);
        if let Some(s) = server {
            c.arg("--server").arg(s);
        }
        Ok(c.spawn()?)
    }
}

fn write_instance_cfg(path: &Path, name: &str) -> Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(String::from).collect();
    for (key, value) in [("InstanceType", "OneSix"), ("name", name)] {
        let line = format!("{key}={value}");
        match lines
            .iter_mut()
            .find(|l| l.split_once('=').map(|(k, _)| k.trim()) == Some(key))
        {
            Some(l) => *l = line,
            None => lines.push(line),
        }
    }
    let text = lines.join("\n") + "\n";
    if text != existing {
        crate::write_atomic(path, text.as_bytes())?;
    }
    Ok(())
}

fn loader_uid(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Neoforge => "net.neoforged",
        LoaderKind::Forge => "net.minecraftforge",
        LoaderKind::Fabric => "net.fabricmc.fabric-loader",
        LoaderKind::Quilt => "org.quiltmc.quilt-loader",
    }
}

const LOADER_UIDS: &[&str] = &[
    "net.neoforged",
    "net.minecraftforge",
    "net.fabricmc.fabric-loader",
    "org.quiltmc.quilt-loader",
];

/// mmc-pack.json 의 컴포넌트 버전이 manifest와 같은지
fn mmc_pack_matches(v: &Value, m: &Manifest) -> bool {
    let Some(comps) = v["components"].as_array() else {
        return false;
    };
    let version_of = |uid: &str| {
        comps
            .iter()
            .find(|c| c["uid"] == uid)
            .and_then(|c| c["version"].as_str())
    };
    let want = loader_uid(m.loader.kind);
    version_of("net.minecraft") == Some(m.minecraft.as_str())
        && version_of(want) == Some(m.loader.version.as_str())
        && LOADER_UIDS
            .iter()
            .filter(|u| **u != want)
            .all(|u| version_of(u).is_none())
}

fn write_mmc_pack(path: &Path, m: &Manifest) -> Result<()> {
    // Prism은 이 파일에 해석 결과를 덧붙여 저장하므로, 버전이 같으면 건드리지 않는다.
    if let Ok(b) = std::fs::read(path) {
        if serde_json::from_slice::<Value>(&b).is_ok_and(|v| mmc_pack_matches(&v, m)) {
            return Ok(());
        }
    }
    let mut components =
        vec![json!({ "uid": "net.minecraft", "version": m.minecraft, "important": true })];
    if matches!(m.loader.kind, LoaderKind::Fabric | LoaderKind::Quilt) {
        components.push(json!({ "uid": "net.fabricmc.intermediary", "version": m.minecraft }));
    }
    components.push(json!({ "uid": loader_uid(m.loader.kind), "version": m.loader.version }));
    let v = json!({ "formatVersion": 1, "components": components });
    crate::write_atomic(path, &serde_json::to_vec_pretty(&v)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_cfg_preserves_user_settings() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("instance.cfg");
        std::fs::write(&p, "[General]\nMaxMemAlloc=8192\nname=old\n").unwrap();
        write_instance_cfg(&p, "새 이름").unwrap();
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "[General]\nMaxMemAlloc=8192\nname=새 이름\nInstanceType=OneSix\n"
        );
    }

    #[test]
    fn reads_accounts_loosely() {
        let dir = tempfile::tempdir().unwrap();
        let prism = Prism::portable(dir.path());
        assert!(prism.accounts().unwrap().is_empty());
        std::fs::write(
            dir.path().join("accounts.json"),
            r#"{"formatVersion":3,"accounts":[
                {"type":"MSA","active":true,"profile":{"name":"Steve","id":"x"}},
                {"type":"MSA","profile":{}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            prism.accounts().unwrap(),
            vec![Account {
                name: "Steve".into(),
                active: true
            }]
        );
    }
}
