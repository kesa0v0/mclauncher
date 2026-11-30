//! Prism Launcher 연동.
//!
//! 우리 앱과 함께 포터블 모드로 배포된 Prism을 백엔드처럼 쓴다.
//! - 인스턴스 설정(`instance.cfg`, `mmc-pack.json`)을 직접 작성해 MC/로더 버전을 맞춘다.
//!   로더 설치와 Java는 Prism이 실행 시 알아서 처리한다.
//! - 로그인 정보는 Prism의 `accounts.json` 을 읽기만 한다.
//! - 실행은 명령줄 옵션(`--dir`, `--launch`, `--server`, `--profile`)으로 한다.
//!   `--launch` 로 실행하면 Prism 메인 창은 뜨지 않고, 게임이 끝나면 Prism 도 종료된다.
//!
//! 동작은 Prism Launcher 11.1.1 소스 기준으로 확인했다.
//! (launcher/Application.cpp, settings/INIFile.cpp, InstanceList.cpp, minecraft/auth/AccountList.cpp)

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result};
use mcl_core::{InstanceSettings, LoaderKind, Manifest};
use serde_json::{json, Value};

use crate::ini::Ini;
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
    /// Prism 의 기본 계정
    pub active: bool,
    /// Microsoft 계정 여부 (오프라인 계정은 정식 서버에 접속할 수 없다)
    pub msa: bool,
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
    /// Prism 전역 설정이 없으면 첫 실행 마법사를 줄이는 기본값도 만든다.
    pub fn write_instance(&self, inst: &Instance, m: &Manifest, display_name: &str) -> Result<()> {
        self.ensure_defaults()?;
        std::fs::create_dir_all(inst.game_dir())?;
        write_instance_cfg(&inst.dir.join("instance.cfg"), display_name, &m.instance)?;
        write_mmc_pack(&inst.dir.join("mmc-pack.json"), m)
    }

    /// Prism 전역 설정 기본값. 파일이 이미 있으면 건드리지 않는다.
    ///
    /// 첫 실행 마법사는 언어, Java, 테마가 정해지지 않았거나 계정이 없을 때 뜬다.
    /// 언어/Java/테마를 미리 정해 두면 마법사에는 Microsoft 로그인 페이지만 남는다.
    /// Prism 자체 자동 업데이트는 끈다 (버전은 이 런처가 관리한다).
    pub fn ensure_defaults(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        let cfg = self.data_dir.join("prismlauncher.cfg");
        if !cfg.exists() {
            let mut ini = Ini::parse("");
            for (k, v) in [
                ("Language", "ko"),
                ("AutomaticJavaDownload", "true"),
                ("AutomaticJavaSwitch", "true"),
                ("UserAskedAboutAutomaticJavaDownload", "true"),
                ("ApplicationTheme", "system"),
                ("IconTheme", "pe_colored"),
            ] {
                ini.set(k, v);
            }
            crate::write_atomic(&cfg, ini.to_text().as_bytes())?;
        }
        let update = self.data_dir.join("prismlauncher_update.cfg");
        if !update.exists() {
            crate::write_atomic(&update, b"[General]\nauto_check=false\n")?;
        }
        Ok(())
    }

    /// 실행에 쓸 계정 이름. 기본 계정이 Microsoft 계정이면 None(Prism 기본값 사용),
    /// 기본 계정은 없지만 Microsoft 계정이 있으면 그 이름.
    pub fn profile_for_launch(&self) -> Result<Option<String>> {
        let accounts = self.accounts()?;
        if accounts.iter().any(|a| a.active && a.msa) {
            return Ok(None);
        }
        Ok(accounts.into_iter().find(|a| a.msa).map(|a| a.name))
    }

    /// Microsoft 계정으로 로그인되어 있는지
    pub fn logged_in(&self) -> Result<bool> {
        Ok(self.accounts()?.iter().any(|a| a.msa))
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
                    msa: a["type"] == "MSA",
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
        if let Some(p) = self.profile_for_launch()? {
            c.arg("--profile").arg(p);
        }
        Ok(c.spawn()?)
    }
}

fn write_instance_cfg(path: &Path, name: &str, settings: &InstanceSettings) -> Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut ini = Ini::parse(&existing);
    ini.set("InstanceType", "OneSix");
    ini.set("name", name);

    // 메모리: 팩 권장값보다 작을 때만 올린다 (유저가 더 크게 잡은 값은 유지)
    let overriding = ini.get("OverrideMemory").as_deref() == Some("true");
    let mut raise = |key: &str, want: Option<u32>| {
        if let Some(want) = want {
            let cur = ini.get(key).and_then(|v| v.parse::<u32>().ok());
            if !overriding || cur.is_none_or(|c| c < want) {
                ini.set(key, &want.to_string());
                ini.set("OverrideMemory", "true");
            }
        }
    };
    raise("MinMemAlloc", settings.min_memory);
    raise("MaxMemAlloc", settings.max_memory);
    // 최소가 최대보다 크면 Prism이 실행을 거부하므로 맞춘다
    if let (Some(min), Some(max)) = (
        ini.get("MinMemAlloc").and_then(|v| v.parse::<u32>().ok()),
        ini.get("MaxMemAlloc").and_then(|v| v.parse::<u32>().ok()),
    ) {
        if min > max {
            ini.set("MinMemAlloc", &max.to_string());
        }
    }

    if let Some(args) = &settings.jvm_args {
        ini.set("OverrideJavaArgs", "true");
        ini.set("JvmArgs", args);
    }

    let text = ini.to_text();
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
        std::fs::write(
            &p,
            "[General]\nConfigVersion=1.3\nShowConsole=true\nname=old\n",
        )
        .unwrap();
        write_instance_cfg(&p, "새 이름", &InstanceSettings::default()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "[General]\nConfigVersion=1.3\nShowConsole=true\nname=\"새 이름\"\nInstanceType=OneSix\n"
        );
    }

    #[test]
    fn memory_is_raised_but_never_lowered() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("instance.cfg");
        let pack = InstanceSettings {
            min_memory: Some(2048),
            max_memory: Some(6144),
            jvm_args: Some("-XX:+UseZGC".into()),
        };
        write_instance_cfg(&p, "m", &pack).unwrap();
        let ini = Ini::parse(&std::fs::read_to_string(&p).unwrap());
        assert_eq!(ini.get("OverrideMemory").as_deref(), Some("true"));
        assert_eq!(ini.get("MaxMemAlloc").as_deref(), Some("6144"));
        assert_eq!(ini.get("JvmArgs").as_deref(), Some("-XX:+UseZGC"));

        // 유저가 12GB로 올림 → 다음 동기화에서도 유지
        let mut ini = ini;
        ini.set("MaxMemAlloc", "12288");
        std::fs::write(&p, ini.to_text()).unwrap();
        write_instance_cfg(&p, "m", &pack).unwrap();
        let ini = Ini::parse(&std::fs::read_to_string(&p).unwrap());
        assert_eq!(ini.get("MaxMemAlloc").as_deref(), Some("12288"));

        // 팩 최소값이 유저 최대값보다 크면 최소값을 낮춘다
        let big = InstanceSettings {
            min_memory: Some(16384),
            ..Default::default()
        };
        write_instance_cfg(&p, "m", &big).unwrap();
        let ini = Ini::parse(&std::fs::read_to_string(&p).unwrap());
        assert_eq!(ini.get("MinMemAlloc").as_deref(), Some("12288"));
    }

    #[test]
    fn seeds_global_defaults_once() {
        let dir = tempfile::tempdir().unwrap();
        let prism = Prism::portable(dir.path());
        prism.ensure_defaults().unwrap();
        let cfg =
            Ini::parse(&std::fs::read_to_string(dir.path().join("prismlauncher.cfg")).unwrap());
        assert_eq!(cfg.get("AutomaticJavaDownload").as_deref(), Some("true"));
        assert_eq!(cfg.get("Language").as_deref(), Some("ko"));
        // 유저가 바꾼 설정은 덮어쓰지 않는다
        std::fs::write(
            dir.path().join("prismlauncher.cfg"),
            "[General]\nConfigVersion=1.3\nLanguage=en_US\n",
        )
        .unwrap();
        prism.ensure_defaults().unwrap();
        let cfg =
            Ini::parse(&std::fs::read_to_string(dir.path().join("prismlauncher.cfg")).unwrap());
        assert_eq!(cfg.get("Language").as_deref(), Some("en_US"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("prismlauncher_update.cfg")).unwrap(),
            "[General]\nauto_check=false\n"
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
                {"type":"Offline","active":true,"profile":{"name":"Offline1"}},
                {"type":"MSA","profile":{"name":"Steve","id":"x"}},
                {"type":"MSA","profile":{}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            prism.accounts().unwrap(),
            vec![
                Account {
                    name: "Offline1".into(),
                    active: true,
                    msa: false
                },
                Account {
                    name: "Steve".into(),
                    active: false,
                    msa: true
                },
            ]
        );
        assert!(prism.logged_in().unwrap());
        // 기본 계정이 오프라인이면 Microsoft 계정을 지정해서 실행
        assert_eq!(
            prism.profile_for_launch().unwrap().as_deref(),
            Some("Steve")
        );
    }
}
