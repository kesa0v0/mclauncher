//! 로컬 파일 스캔. 모드 jar 수백 개를 매번 해시하지 않도록 (크기, 수정 시각) 캐시를 쓴다.

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::path::Path;

use anyhow::Result;
use mcl_core::{hash_file, LocalState, RelPath};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheEntry {
    pub size: u64,
    pub mtime_ns: u64,
    pub sha256: String,
}

pub type HashCache = BTreeMap<RelPath, CacheEntry>;

impl CacheEntry {
    pub fn new(meta: &Metadata, sha256: String) -> Self {
        CacheEntry {
            size: meta.len(),
            mtime_ns: mtime_ns(meta),
            sha256,
        }
    }

    fn matches(&self, meta: &Metadata) -> bool {
        self.size == meta.len() && self.mtime_ns == mtime_ns(meta)
    }
}

fn mtime_ns(meta: &Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// `paths` 중 디스크에 존재하는 파일의 sha256.
pub fn scan<'a>(
    game_dir: &Path,
    paths: impl IntoIterator<Item = &'a RelPath>,
    cache: &mut HashCache,
) -> Result<LocalState> {
    let mut out = LocalState::new();
    for p in paths {
        let native = p.to_native(game_dir);
        let meta = match std::fs::metadata(&native) {
            Ok(m) if m.is_file() => m,
            _ => {
                cache.remove(p);
                continue;
            }
        };
        let sha = match cache.get(p) {
            Some(c) if c.matches(&meta) => c.sha256.clone(),
            _ => {
                let d = hash_file(&native)?;
                cache.insert(p.clone(), CacheEntry::new(&meta, d.sha256.clone()));
                d.sha256
            }
        };
        out.insert(p.clone(), sha);
    }
    Ok(out)
}
