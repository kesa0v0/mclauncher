//! 인스턴스별 동기화 상태 (`<instance>/.mcl/state.json`).

use std::path::Path;

use anyhow::{Context, Result};
use mcl_core::InstalledState;
use serde::{Deserialize, Serialize};

use crate::scan::HashCache;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub pack: Option<String>,
    /// 마지막으로 적용한 manifest 버전
    pub version: Option<String>,
    /// base: 마지막으로 본 서버 파일 상태
    #[serde(default)]
    pub files: InstalledState,
    /// (크기, 수정 시각) 이 같으면 해시를 다시 계산하지 않기 위한 캐시
    #[serde(default)]
    pub hash_cache: HashCache,
}

impl State {
    pub fn load(path: &Path) -> Result<State> {
        match std::fs::read(path) {
            Ok(b) => {
                serde_json::from_slice(&b).with_context(|| format!("{} 가 손상됨", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::write_atomic(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}
