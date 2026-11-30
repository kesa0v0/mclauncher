//! 쓰지 않는 오브젝트와 오래된 버전 정리.
//!
//! - `keep_versions`를 주면 팩마다 최근 N개 버전만 남긴다. 현재 버전(latest)은 항상 남긴다.
//! - 남은 버전 어디에서도 쓰지 않는 오브젝트를 지운다.
//! - 모드팩 파일(.mrpack / CurseForge zip)도 오브젝트에 저장되지만 manifest 에서 쓰지 않으므로
//!   지워진다. 다음 publish 때 다시 받는다.
//! - 현재 배포 중인 런처 exe (`launcher/latest.json`) 는 남긴다.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use mcl_core::hash::is_sha256_hex;
use mcl_core::Manifest;

use crate::lock::Lock;

#[derive(Debug, Default)]
pub struct GcOptions {
    pub keep_versions: Option<usize>,
    pub dry_run: bool,
}

#[derive(Debug, Default)]
pub struct GcReport {
    /// "팩/버전"
    pub removed_versions: Vec<String>,
    pub removed_objects: usize,
    pub freed_bytes: u64,
    pub kept_objects: usize,
}

fn read_manifest(path: &Path) -> Result<Manifest> {
    serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("{} 파싱 실패", path.display()))
}

pub fn gc(out: &Path, opts: &GcOptions) -> Result<GcReport> {
    let _lock = Lock::acquire(out)?;
    let mut report = GcReport::default();
    let mut referenced: HashSet<String> = HashSet::new();

    // 배포 중인 런처 exe
    if let Some(r) = crate::launcher::current(out)? {
        referenced.insert(r.sha256);
    }

    let packs_dir = out.join("packs");
    let pack_dirs = match fs::read_dir(&packs_dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect(),
        Err(_) => vec![],
    };
    for pack_dir in pack_dirs {
        let pack = pack_dir.file_name().unwrap().to_string_lossy().into_owned();
        let current = read_manifest(&pack_dir.join("latest.json")).ok();
        if let Some(m) = &current {
            referenced.extend(m.files.iter().map(|f| f.sha256.clone()));
        }

        let mut versions: Vec<(String, Manifest, std::path::PathBuf)> = Vec::new();
        if let Ok(rd) = fs::read_dir(pack_dir.join("versions")) {
            for e in rd.filter_map(|e| e.ok()) {
                let path = e.path();
                let Some(name) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".json"))
                else {
                    continue;
                };
                versions.push((name.to_string(), read_manifest(&path)?, path));
            }
        }
        // 최신순 (버전 이름은 임의로 정할 수 있으므로 배포 시각 기준)
        versions.sort_by(|a, b| b.1.published_at.cmp(&a.1.published_at).then(b.0.cmp(&a.0)));

        for (i, (name, m, path)) in versions.iter().enumerate() {
            let is_current = current.as_ref().is_some_and(|c| c.version == *name);
            let keep = is_current || opts.keep_versions.is_none_or(|n| i < n);
            if keep {
                referenced.extend(m.files.iter().map(|f| f.sha256.clone()));
            } else {
                report.removed_versions.push(format!("{pack}/{name}"));
                if !opts.dry_run {
                    fs::remove_file(path)?;
                }
            }
        }
    }

    let objects = out.join("objects");
    let stale_tmp = SystemTime::now() - Duration::from_secs(3600);
    if let Ok(rd) = fs::read_dir(&objects) {
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            let meta = entry.metadata()?;
            if meta.is_file() {
                // 중단된 publish 가 남긴 임시 파일
                if meta.modified().is_ok_and(|t| t < stale_tmp) {
                    report.freed_bytes += meta.len();
                    if !opts.dry_run {
                        fs::remove_file(&path)?;
                    }
                }
                continue;
            }
            for obj in fs::read_dir(&path)?.filter_map(|e| e.ok()) {
                let name = obj.file_name().to_string_lossy().into_owned();
                if !is_sha256_hex(&name) {
                    continue;
                }
                if referenced.contains(&name) {
                    report.kept_objects += 1;
                    continue;
                }
                report.removed_objects += 1;
                report.freed_bytes += obj.metadata()?.len();
                if !opts.dry_run {
                    fs::remove_file(obj.path())?;
                }
            }
            if !opts.dry_run && fs::read_dir(&path)?.next().is_none() {
                fs::remove_dir(&path)?;
            }
        }
    }

    if !opts.dry_run {
        crate::store::prune_cache(out, &referenced)?;
    }
    Ok(report)
}
