//! pack.toml 파싱.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use indexmap::IndexMap;
use mcl_core::{InstanceSettings, Loader};
use serde::Deserialize;

pub use crate::side::Side;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackConfig {
    pub name: String,
    /// 생략하면 모드팩 레이어에서 가져온다.
    pub minecraft: Option<String>,
    pub loader: Option<Loader>,
    /// 런처에 표시할 이름
    pub title: Option<String>,
    /// 실행 후 바로 접속할 서버 주소
    pub server: Option<String>,
    /// [instance] 메모리, JVM 인자
    #[serde(default)]
    pub instance: InstanceConfig,
    #[serde(default, rename = "layer")]
    pub layers: Vec<LayerConfig>,
    /// 최종 결과에서 뺄 파일 (glob)
    #[serde(default)]
    pub remove: Vec<String>,
    /// glob → 정책. 위에서부터 평가하고 마지막으로 매칭된 규칙이 이긴다. 기본값 overwrite.
    #[serde(default)]
    pub policy: IndexMap<String, RulePolicy>,
    /// glob → client / server / both. server 로 지정된 파일은 배포하지 않는다. 마지막 매치 우선.
    #[serde(default)]
    pub side: IndexMap<String, Side>,
    /// [side] 규칙이 없는 로컬 mods/*.jar 중 Modrinth 에 서버 전용으로 등록된 모드를 자동으로 뺀다.
    #[serde(default = "yes", rename = "auto-side")]
    pub auto_side: bool,
}

fn yes() -> bool {
    true
}

/// 레이어 하나. 소스 키(dir / mrpack / modrinth / curseforge / curseforge-zip) 중 정확히 하나를 쓴다.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LayerConfig {
    /// 게임 폴더 구조 그대로인 로컬 폴더 (예: 마크 서버 폴더, extras 폴더)
    pub dir: Option<PathBuf>,
    /// 로컬 Modrinth 모드팩 파일 (.mrpack)
    pub mrpack: Option<PathBuf>,
    /// Modrinth 모드팩 프로젝트 (slug 또는 ID)
    pub modrinth: Option<String>,
    /// modrinth 전용: 버전 번호 또는 버전 ID. 생략하면 최신.
    pub version: Option<String>,
    /// CurseForge 모드팩 프로젝트 (slug 또는 숫자 ID)
    pub curseforge: Option<IdOrName>,
    /// curseforge 전용: 파일 ID 또는 파일 이름/표시 이름. 생략하면 메인 파일.
    pub file: Option<IdOrName>,
    /// 로컬 CurseForge 모드팩 zip
    pub curseforge_zip: Option<PathBuf>,
    /// 이 레이어에서 가져올 파일 (glob, 비우면 전부)
    #[serde(default)]
    pub include: Vec<String>,
    /// 이 레이어에서 제외할 파일 (glob)
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// pack.toml 의 [instance] 테이블
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct InstanceConfig {
    /// 최소 메모리 (MB)
    pub min_memory: Option<u32>,
    /// 최대 메모리 (MB). 생략하면 Prism 전역 설정을 따른다.
    pub memory: Option<u32>,
    pub jvm_args: Option<String>,
}

impl InstanceConfig {
    pub fn to_settings(&self) -> InstanceSettings {
        InstanceSettings {
            min_memory: self.min_memory,
            max_memory: self.memory,
            jvm_args: self.jvm_args.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum IdOrName {
    Id(u64),
    Name(String),
}

pub enum LayerSource {
    Dir(PathBuf),
    Mrpack(PathBuf),
    Modrinth {
        project: String,
        version: Option<String>,
    },
    CurseForge {
        project: IdOrName,
        file: Option<IdOrName>,
    },
    CurseForgeZip(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RulePolicy {
    Overwrite,
    Ask,
    Once,
    /// 배포하지 않음 (클라이언트의 로컬 파일을 건드리지 않음)
    KeepLocal,
}

impl PackConfig {
    /// pack.toml을 읽고, 상대 경로의 기준이 될 폴더(pack.toml이 있는 폴더)와 함께 돌려준다.
    pub fn load(path: &Path) -> Result<(Self, PathBuf)> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("{} 를 읽을 수 없음", path.display()))?;
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let cfg = Self::parse(&text, &base).with_context(|| format!("{} 오류", path.display()))?;
        Ok((cfg, base))
    }

    /// 문자열을 파싱하고 검증한다. (웹 편집기에서 저장 전 검사용)
    /// `base`는 상대 경로의 기준 폴더.
    pub fn parse(text: &str, base: &Path) -> Result<Self> {
        let cfg: PackConfig = toml::from_str(text).context("pack.toml 파싱 실패")?;
        if !mcl_core::is_valid_ident(&cfg.name) {
            bail!(
                "팩 이름은 영문/숫자/-/_/. 만 사용할 수 있음: {:?}",
                cfg.name
            );
        }
        if cfg.layers.is_empty() {
            bail!("[[layer]] 가 최소 하나 필요함");
        }
        for (i, l) in cfg.layers.iter().enumerate() {
            l.source(base)
                .with_context(|| format!("{}번째 [[layer]]", i + 1))?;
        }
        crate::globs::set(&cfg.remove)?;
        crate::globs::PolicyRules::new(&cfg.policy)?;
        crate::side::SideRules::new(&cfg.side)?;
        for l in &cfg.layers {
            crate::globs::set(&l.include)?;
            crate::globs::set(&l.exclude)?;
        }
        Ok(cfg)
    }
}

impl LayerConfig {
    pub fn source(&self, base: &Path) -> Result<LayerSource> {
        let n = [
            self.dir.is_some(),
            self.mrpack.is_some(),
            self.modrinth.is_some(),
            self.curseforge.is_some(),
            self.curseforge_zip.is_some(),
        ]
        .into_iter()
        .filter(|x| *x)
        .count();
        if n != 1 {
            bail!("dir / mrpack / modrinth / curseforge / curseforge-zip 중 정확히 하나를 지정해야 함");
        }
        if self.version.is_some() && self.modrinth.is_none() {
            bail!("version 은 modrinth 레이어에서만 쓸 수 있음");
        }
        if self.file.is_some() && self.curseforge.is_none() {
            bail!("file 은 curseforge 레이어에서만 쓸 수 있음");
        }
        Ok(if let Some(d) = &self.dir {
            LayerSource::Dir(base.join(d))
        } else if let Some(m) = &self.mrpack {
            LayerSource::Mrpack(base.join(m))
        } else if let Some(p) = &self.modrinth {
            LayerSource::Modrinth {
                project: p.clone(),
                version: self.version.clone(),
            }
        } else if let Some(p) = &self.curseforge {
            LayerSource::CurseForge {
                project: p.clone(),
                file: self.file.clone(),
            }
        } else {
            LayerSource::CurseForgeZip(base.join(self.curseforge_zip.as_ref().unwrap()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example() {
        let cfg: PackConfig = toml::from_str(
            r#"
            name = "main"
            minecraft = "1.21.1"
            loader = { type = "neoforge", version = "21.1.77" }
            remove = ["mods/x-*.jar"]

            [[layer]]
            curseforge = "all-the-mods-10"
            file = 6000000

            [[layer]]
            modrinth = "some-pack"
            version = "1.2.0"

            [[layer]]
            dir = "/srv/mc"
            include = ["mods/", "config/"]

            [policy]
            "config/" = "ask"
            "config/always.toml" = "overwrite"
            "options.txt" = "once"

            [instance]
            memory = 8192
            jvm-args = "-XX:+UseZGC"
            "#,
        )
        .unwrap();
        assert_eq!(cfg.layers.len(), 3);
        let inst = cfg.instance.to_settings();
        assert_eq!(inst.max_memory, Some(8192));
        assert_eq!(inst.jvm_args.as_deref(), Some("-XX:+UseZGC"));
        assert_eq!(cfg.layers[0].file, Some(IdOrName::Id(6000000)));
        let keys: Vec<_> = cfg.policy.keys().cloned().collect();
        assert_eq!(keys, ["config/", "config/always.toml", "options.txt"]);
    }

    #[test]
    fn example_file_is_valid() {
        let cfg =
            PackConfig::parse(include_str!("../../../examples/pack.toml"), Path::new(".")).unwrap();
        assert!(cfg.auto_side);
        assert_eq!(cfg.side.get("mods/spark-*.jar"), Some(&Side::Server));
        assert_eq!(cfg.instance.memory, Some(8192));
    }

    #[test]
    fn rejects_ambiguous_layers() {
        let base = Path::new(".");
        let two = LayerConfig {
            dir: Some("a".into()),
            modrinth: Some("b".into()),
            ..Default::default()
        };
        assert!(two.source(base).is_err());
        let stray = LayerConfig {
            dir: Some("a".into()),
            version: Some("1".into()),
            ..Default::default()
        };
        assert!(stray.source(base).is_err());
        assert!(LayerConfig::default().source(base).is_err());
    }
}
