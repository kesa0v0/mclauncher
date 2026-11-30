//! pack.toml 파싱.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use indexmap::IndexMap;
use mcl_core::Loader;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackConfig {
    pub name: String,
    /// 생략하면 mrpack 레이어에서 가져온다.
    pub minecraft: Option<String>,
    pub loader: Option<Loader>,
    #[serde(default, rename = "layer")]
    pub layers: Vec<LayerConfig>,
    /// 최종 결과에서 뺄 파일 (glob)
    #[serde(default)]
    pub remove: Vec<String>,
    /// glob → 정책. 위에서부터 평가하고 마지막으로 매칭된 규칙이 이긴다. 기본값 overwrite.
    #[serde(default)]
    pub policy: IndexMap<String, RulePolicy>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerConfig {
    /// 게임 폴더 구조 그대로인 로컬 폴더 (예: 마크 서버 폴더, extras 폴더)
    pub dir: Option<PathBuf>,
    /// Modrinth 모드팩 파일 (.mrpack)
    pub mrpack: Option<PathBuf>,
    /// 이 레이어에서 가져올 파일 (glob, 비우면 전부)
    #[serde(default)]
    pub include: Vec<String>,
    /// 이 레이어에서 제외할 파일 (glob)
    #[serde(default)]
    pub exclude: Vec<String>,
}

pub enum LayerSource {
    Dir(PathBuf),
    Mrpack(PathBuf),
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
        let cfg: PackConfig =
            toml::from_str(&text).with_context(|| format!("{} 파싱 실패", path.display()))?;
        if !mcl_core::is_valid_ident(&cfg.name) {
            bail!(
                "팩 이름은 영문/숫자/-/_/. 만 사용할 수 있음: {:?}",
                cfg.name
            );
        }
        if cfg.layers.is_empty() {
            bail!("[[layer]] 가 최소 하나 필요함");
        }
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        for (i, l) in cfg.layers.iter().enumerate() {
            l.source(&base)
                .with_context(|| format!("{}번째 [[layer]]", i + 1))?;
        }
        Ok((cfg, base))
    }
}

impl LayerConfig {
    pub fn source(&self, base: &Path) -> Result<LayerSource> {
        match (&self.dir, &self.mrpack) {
            (Some(d), None) => Ok(LayerSource::Dir(base.join(d))),
            (None, Some(m)) => Ok(LayerSource::Mrpack(base.join(m))),
            _ => bail!("dir 또는 mrpack 중 정확히 하나를 지정해야 함"),
        }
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
            dir = "/srv/mc"
            include = ["mods/", "config/"]

            [[layer]]
            dir = "extras"

            [policy]
            "config/" = "ask"
            "config/always.toml" = "overwrite"
            "options.txt" = "once"
            "#,
        )
        .unwrap();
        assert_eq!(cfg.layers.len(), 2);
        let keys: Vec<_> = cfg.policy.keys().cloned().collect();
        assert_eq!(keys, ["config/", "config/always.toml", "options.txt"]);
    }
}
