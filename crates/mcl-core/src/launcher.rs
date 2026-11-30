//! 런처 자동 업데이트용 정보 (`<배포 서버>/launcher/latest.json`).
//!
//! 런처 exe 는 팩 파일과 같은 오브젝트 저장소(`objects/`)에 sha256 으로 저장된다.
//! 클라이언트는 자기 exe 의 sha256 이 다르면 업데이트한다. 버전 비교를 하지 않으므로
//! 예전 exe 를 다시 올리면 그대로 되돌리기가 된다.

use serde::{Deserialize, Serialize};

pub const LAUNCHER_LATEST: &str = "launcher/latest.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherRelease {
    /// 표시용 버전
    pub version: String,
    pub sha256: String,
    pub size: u64,
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl LauncherRelease {
    pub fn validate(&self) -> Result<(), String> {
        if !crate::hash::is_sha256_hex(&self.sha256) {
            return Err(format!("잘못된 sha256: {}", self.sha256));
        }
        if self.size == 0 {
            return Err("파일 크기가 0".into());
        }
        Ok(())
    }
}
