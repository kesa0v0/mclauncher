//! 클라이언트 / 서버 전용 모드 구분.
//!
//! 배포 파일은 클라이언트가 받아 가는 것이므로, 서버 전용 파일은 빼야 한다.
//! - pack.toml `[side]` 규칙 (glob → client / server / both, 마지막 매치 우선)이 가장 우선이다.
//! - 규칙이 없는 로컬 `mods/*.jar` 는 `auto-side` 가 켜져 있으면 Modrinth 에 파일 해시로 물어서
//!   "클라이언트 미지원"(서버 전용)으로 등록된 모드를 뺀다. 조회 실패는 경고만 하고 넘어간다.
//! - mrpack 레이어는 모드팩에 적힌 env 값으로 이미 걸러진다.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::PathBuf;

use anyhow::{Context, Result};
use globset::GlobMatcher;
use indexmap::IndexMap;
use mcl_core::RelPath;
use serde::Deserialize;
use sha1::{Digest as _, Sha1};

use crate::http::{get_json, post_json, Fetcher};
use crate::layers::Source;
use crate::log::Logger;
use crate::modrinth::API;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    /// 클라이언트 전용: 배포한다 (마크 서버에는 넣지 않는 모드)
    Client,
    /// 서버 전용: 배포하지 않는다
    Server,
    /// 양쪽 모두: 배포한다
    Both,
}

pub struct SideRules(Vec<(GlobMatcher, Side)>);

impl SideRules {
    pub fn new(rules: &IndexMap<String, Side>) -> Result<Self> {
        rules
            .iter()
            .map(|(p, s)| Ok((crate::globs::glob(p)?.compile_matcher(), *s)))
            .collect::<Result<_>>()
            .map(SideRules)
    }

    pub fn resolve(&self, path: &str) -> Option<Side> {
        self.0
            .iter()
            .rev()
            .find(|(m, _)| m.is_match(path))
            .map(|(_, s)| *s)
    }
}

/// 서버 전용으로 판정된 파일
#[derive(Debug, Clone)]
pub struct ServerOnly {
    pub path: RelPath,
    /// 판정 근거 ("[side] 규칙" 또는 "Modrinth: 모드 이름")
    pub reason: String,
}

/// 서버 전용 파일을 `files` 에서 빼고 목록을 돌려준다.
pub fn filter(
    files: &mut BTreeMap<String, (RelPath, Source)>,
    rules: &SideRules,
    auto: bool,
    fetcher: &dyn Fetcher,
    log: &Logger,
) -> Vec<ServerOnly> {
    let mut out = Vec::new();
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for (key, (path, src)) in files.iter() {
        match rules.resolve(path.as_str()) {
            Some(Side::Server) => out.push(ServerOnly {
                path: path.clone(),
                reason: "[side] 규칙".into(),
            }),
            Some(_) => {}
            None => {
                if let Source::Local(abs) = src {
                    if is_mod_jar(path) {
                        candidates.push((key.clone(), abs.clone()));
                    }
                }
            }
        }
    }

    if auto && !candidates.is_empty() {
        match detect(fetcher, &candidates) {
            Ok(found) => {
                for (key, title) in found {
                    out.push(ServerOnly {
                        path: files[&key].0.clone(),
                        reason: format!("Modrinth: {title}"),
                    });
                }
            }
            Err(e) => log.log(format!(
                "경고: Modrinth 에서 서버 전용 모드를 확인하지 못함 (모두 배포함): {e:#}"
            )),
        }
    }

    for s in &out {
        files.remove(&s.path.fold_key());
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn is_mod_jar(p: &RelPath) -> bool {
    let s = p.as_str().to_ascii_lowercase();
    s.starts_with("mods/") && s.ends_with(".jar") && !s["mods/".len()..].contains('/')
}

#[derive(Deserialize)]
struct VersionInfo {
    project_id: String,
}

#[derive(Deserialize)]
struct ProjectInfo {
    id: String,
    title: String,
    client_side: String,
    server_side: String,
}

/// (files 키, 모드 이름) 중 Modrinth 에 클라이언트 미지원으로 등록된 것
fn detect(f: &dyn Fetcher, candidates: &[(String, PathBuf)]) -> Result<Vec<(String, String)>> {
    let mut by_hash: HashMap<String, Vec<&str>> = HashMap::new();
    for (key, abs) in candidates {
        let mut h = Sha1::new();
        std::io::copy(
            &mut File::open(abs).with_context(|| format!("{}", abs.display()))?,
            &mut h,
        )?;
        by_hash
            .entry(hex::encode(h.finalize()))
            .or_default()
            .push(key);
    }

    let hashes: Vec<&String> = by_hash.keys().collect();
    let versions: HashMap<String, VersionInfo> = post_json(
        f,
        &format!("{API}/version_files"),
        &[],
        &serde_json::json!({ "hashes": hashes, "algorithm": "sha1" }),
    )?;
    if versions.is_empty() {
        return Ok(vec![]);
    }

    let mut ids: Vec<&str> = versions.values().map(|v| v.project_id.as_str()).collect();
    ids.sort();
    ids.dedup();
    let ids_json = serde_json::to_string(&ids)?;
    let projects: Vec<ProjectInfo> = get_json(
        f,
        &format!("{API}/projects?ids={}", urlencode(&ids_json)),
        &[],
    )?;
    let projects: HashMap<&str, &ProjectInfo> =
        projects.iter().map(|p| (p.id.as_str(), p)).collect();

    let mut out = Vec::new();
    for (hash, v) in &versions {
        let Some(p) = projects.get(v.project_id.as_str()) else {
            continue;
        };
        if p.client_side == "unsupported" && p.server_side != "unsupported" {
            for key in by_hash.get(hash).into_iter().flatten() {
                out.push((key.to_string(), p.title.clone()));
            }
        }
    }
    Ok(out)
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_jar_detection() {
        let mut m = IndexMap::new();
        m.insert("mods/".to_string(), Side::Both);
        m.insert("mods/spark-*.jar".to_string(), Side::Server);
        let r = SideRules::new(&m).unwrap();
        assert_eq!(r.resolve("mods/spark-1.0.jar"), Some(Side::Server));
        assert_eq!(r.resolve("mods/jei.jar"), Some(Side::Both));
        assert_eq!(r.resolve("config/a.toml"), None);

        assert!(is_mod_jar(&RelPath::new("mods/A.JAR").unwrap()));
        assert!(!is_mod_jar(&RelPath::new("mods/sub/a.jar").unwrap()));
        assert!(!is_mod_jar(&RelPath::new("config/a.jar").unwrap()));
        assert_eq!(urlencode("[\"a b\"]"), "%5B%22a%20b%22%5D");
    }
}
