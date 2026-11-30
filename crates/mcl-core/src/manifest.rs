//! 서버가 배포하고 클라이언트가 읽는 manifest 스펙.
//!
//! 공개 디렉토리 구조:
//! ```text
//! public/
//! ├─ packs/index.json                  PackIndex  (배포 중인 팩 목록)
//! ├─ packs/<pack>/latest.json          Manifest   (현재 버전)
//! ├─ packs/<pack>/versions/<ver>.json  Manifest   (과거 버전, 롤백용)
//! ├─ packs/<pack>/changelog.json       Changelog  (버전별 메모와 변경 파일)
//! └─ objects/<sha256 앞 2자>/<sha256>   파일 본문 (내용 주소 저장, 불변)
//! ```

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::hash::is_sha256_hex;
use crate::relpath::RelPath;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Neoforge,
    Forge,
    Fabric,
    Quilt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    #[serde(rename = "type")]
    pub kind: LoaderKind,
    pub version: String,
}

/// 클라이언트에서 파일을 어떻게 다룰지.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Policy {
    /// 항상 서버와 동일하게. 서버에서 빠지면 삭제.
    Overwrite,
    /// 유저가 고친 파일과 서버 변경이 겹치면 diff를 보여주고 묻는다.
    Ask,
    /// 로컬에 없을 때 한 번만 설치하고 이후로는 건드리지 않는다.
    Once,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: RelPath,
    pub sha256: String,
    pub size: u64,
    pub policy: Policy,
    /// 외부 다운로드 URL (Modrinth/CurseForge CDN 등). 비어 있거나 모두 실패하면
    /// 서버의 `objects/` 에서 받는다. 오브젝트는 항상 서버에도 저장되어 있다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub pack: String,
    pub version: String,
    /// RFC 3339 (UTC)
    pub published_at: String,
    pub minecraft: String,
    pub loader: Loader,
    /// 런처에 표시할 이름
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 실행 후 바로 접속할 서버 주소 (예: `mc.example.com:25565`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// 인스턴스(Prism) 설정
    #[serde(default, skip_serializing_if = "InstanceSettings::is_empty")]
    pub instance: InstanceSettings,
    pub files: Vec<FileEntry>,
}

/// 팩이 권장하는 실행 설정.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceSettings {
    /// 최소 메모리 할당 (MB). 유저가 더 크게 잡아 두었으면 그대로 둔다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_memory: Option<u32>,
    /// 최대 메모리 할당 (MB). 유저가 더 크게 잡아 두었으면 그대로 둔다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_memory: Option<u32>,
    /// 추가 JVM 인자. 지정하면 항상 이 값으로 맞춘다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jvm_args: Option<String>,
}

impl InstanceSettings {
    pub fn is_empty(&self) -> bool {
        self == &InstanceSettings::default()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("지원하지 않는 schema 버전: {0} (지원: {SCHEMA_VERSION})")]
    Schema(u32),
    #[error("잘못된 팩 이름 또는 버전: {0}")]
    Ident(String),
    #[error("잘못된 sha256: {0}")]
    Hash(String),
    #[error("중복 경로 (대소문자 무시): {0}")]
    Duplicate(String),
}

impl Manifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema != SCHEMA_VERSION {
            return Err(ManifestError::Schema(self.schema));
        }
        for id in [&self.pack, &self.version] {
            if !crate::is_valid_ident(id) {
                return Err(ManifestError::Ident(id.clone()));
            }
        }
        let mut seen = HashSet::new();
        for f in &self.files {
            if !is_sha256_hex(&f.sha256) {
                return Err(ManifestError::Hash(f.path.to_string()));
            }
            if !seen.insert(f.path.fold_key()) {
                return Err(ManifestError::Duplicate(f.path.to_string()));
            }
        }
        Ok(())
    }

    /// 버전/시각을 제외한 실제 내용이 같은지. (변경 없는 publish 방지용)
    pub fn same_content(&self, other: &Manifest) -> bool {
        self.minecraft == other.minecraft
            && self.loader == other.loader
            && self.title == other.title
            && self.server == other.server
            && self.instance == other.instance
            && self.files == other.files
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackIndex {
    pub packs: Vec<PackIndexEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackIndexEntry {
    pub name: String,
    pub version: String,
    pub minecraft: String,
    pub loader: Loader,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl PackIndex {
    pub fn upsert(&mut self, m: &Manifest) {
        let entry = PackIndexEntry {
            name: m.pack.clone(),
            version: m.version.clone(),
            minecraft: m.minecraft.clone(),
            loader: m.loader.clone(),
            title: m.title.clone(),
        };
        match self.packs.iter_mut().find(|p| p.name == m.pack) {
            Some(p) => *p = entry,
            None => self.packs.push(entry),
        }
        self.packs.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str) -> FileEntry {
        FileEntry {
            path: RelPath::new(path).unwrap(),
            sha256: "a".repeat(64),
            size: 1,
            policy: Policy::Overwrite,
            urls: vec![],
        }
    }

    fn manifest(files: Vec<FileEntry>) -> Manifest {
        Manifest {
            schema: SCHEMA_VERSION,
            pack: "main".into(),
            version: "v1".into(),
            published_at: "2026-01-01T00:00:00Z".into(),
            minecraft: "1.21.1".into(),
            title: None,
            server: None,
            instance: Default::default(),
            loader: Loader {
                kind: LoaderKind::Neoforge,
                version: "21.1.77".into(),
            },
            files,
        }
    }

    #[test]
    fn rejects_case_insensitive_duplicates() {
        let m = manifest(vec![entry("mods/A.jar"), entry("mods/a.jar")]);
        assert!(matches!(m.validate(), Err(ManifestError::Duplicate(_))));
    }

    #[test]
    fn json_shape() {
        let m = manifest(vec![entry("mods/a.jar")]);
        m.validate().unwrap();
        let v: serde_json::Value = serde_json::to_value(&m).unwrap();
        assert_eq!(v["loader"]["type"], "neoforge");
        assert_eq!(v["files"][0]["policy"], "overwrite");
        assert!(v["files"][0].get("urls").is_none());
        let back: Manifest = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
    }
}
