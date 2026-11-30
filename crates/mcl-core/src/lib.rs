//! MCLauncher 공용 crate.
//!
//! 서버(publish CLI)와 클라이언트(동기화 엔진)가 같은 정의를 쓰도록
//! manifest 스펙, 경로 규칙, 해시, 동기화 판정 로직을 이곳에 모아둔다.

pub mod changelog;
pub mod hash;
pub mod launcher;
pub mod manifest;
pub mod plan;
pub mod relpath;

pub use changelog::{Changelog, ChangelogEntry};
pub use hash::{hash_file, hash_reader, object_rel_path, Digest};
pub use launcher::{LauncherRelease, LAUNCHER_LATEST};
pub use manifest::{
    FileEntry, InstanceSettings, Loader, LoaderKind, Manifest, ManifestError, PackIndex,
    PackIndexEntry, Policy, SCHEMA_VERSION,
};
pub use plan::{plan, Action, InstalledFile, InstalledState, LocalState, Plan};
pub use relpath::{PathError, RelPath};

/// 팩 이름 / 버전 문자열처럼 URL과 파일 이름에 그대로 쓰이는 식별자를 검사한다.
pub fn is_valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !s.starts_with('.')
}
