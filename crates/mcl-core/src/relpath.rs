//! 게임 폴더 기준 상대 경로.
//!
//! manifest에 적힌 경로는 클라이언트가 그대로 디스크에 쓰기 때문에,
//! 폴더 밖으로 나가는 경로(`..`, 절대 경로)나 Windows에서 문제가 되는 이름을
//! 역직렬화 단계에서 전부 거부한다.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("빈 경로")]
    Empty,
    #[error("절대 경로는 허용되지 않음: {0}")]
    Absolute(String),
    #[error("구분자는 '/'만 사용해야 함: {0}")]
    Backslash(String),
    #[error("빈 경로 조각 또는 '.', '..' 포함: {0}")]
    BadComponent(String),
    #[error("Windows에서 사용할 수 없는 문자 포함: {0}")]
    BadChar(String),
    #[error("Windows 예약 이름 또는 끝이 '.'/공백인 이름: {0}")]
    ReservedName(String),
}

/// `mods/sodium.jar` 처럼 '/'로 구분된, 검증된 상대 경로.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(String);

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

impl RelPath {
    pub fn new(s: impl Into<String>) -> Result<Self, PathError> {
        let s = s.into();
        if s.is_empty() {
            return Err(PathError::Empty);
        }
        if s.contains('\\') {
            return Err(PathError::Backslash(s));
        }
        if s.starts_with('/') {
            return Err(PathError::Absolute(s));
        }
        for comp in s.split('/') {
            if comp.is_empty() || comp == "." || comp == ".." {
                return Err(PathError::BadComponent(s));
            }
            // ':'는 드라이브 문자(C:)와 NTFS 대체 데이터 스트림을 막기 위해 금지.
            if comp
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
            {
                return Err(PathError::BadChar(s));
            }
            if comp.ends_with('.') || comp.ends_with(' ') {
                return Err(PathError::ReservedName(s));
            }
            let stem = comp.split('.').next().unwrap_or(comp).trim_end();
            if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
                return Err(PathError::ReservedName(s));
            }
        }
        Ok(RelPath(s))
    }

    /// OS 경로 조각들로부터 만든다. (폴더 스캔 결과 변환용)
    pub fn from_path(p: &Path) -> Result<Self, PathError> {
        let mut parts = Vec::new();
        for comp in p.components() {
            match comp {
                std::path::Component::Normal(os) => parts.push(os.to_string_lossy().into_owned()),
                _ => return Err(PathError::BadComponent(p.display().to_string())),
            }
        }
        RelPath::new(parts.join("/"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Windows는 대소문자를 구분하지 않으므로 충돌 검사에 쓰는 키.
    pub fn fold_key(&self) -> String {
        self.0.to_lowercase()
    }

    /// `root` 아래의 실제 파일 경로.
    pub fn to_native(&self, root: &Path) -> PathBuf {
        let mut p = root.to_path_buf();
        p.extend(self.0.split('/'));
        p
    }
}

impl TryFrom<String> for RelPath {
    type Error = PathError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        RelPath::new(s)
    }
}

impl From<RelPath> for String {
    fn from(p: RelPath) -> String {
        p.0
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_paths() {
        for ok in [
            "mods/a.jar",
            "config/x/y.toml",
            "options.txt",
            "kubejs/server_scripts/a.js",
        ] {
            assert!(RelPath::new(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_escaping_and_windows_hazards() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "mods/../../x",
            "mods//a",
            "./a",
            "mods\\a.jar",
            "C:/x",
            "a:stream",
            "mods/CON",
            "mods/nul.txt",
            "mods/a.",
            "mods/a ",
            "a?b",
        ] {
            assert!(RelPath::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn serde_validates() {
        assert!(serde_json::from_str::<RelPath>("\"../x\"").is_err());
        let p: RelPath = serde_json::from_str("\"mods/a.jar\"").unwrap();
        assert_eq!(p.as_str(), "mods/a.jar");
    }
}
