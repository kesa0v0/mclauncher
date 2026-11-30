//! publish / versions / rollback.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use mcl_core::{Changelog, ChangelogEntry, FileEntry, Manifest, PackIndex, Policy, SCHEMA_VERSION};
use serde::{de::DeserializeOwned, Serialize};

use crate::config::{PackConfig, RulePolicy};
use crate::globs::PolicyRules;
use crate::http::Fetcher;
use crate::layers::{self, Source};
use crate::lock::Lock;
use crate::log::Logger;
use crate::side::{self, ServerOnly, SideRules};
use crate::store::Store;

#[derive(Debug, Default)]
pub struct PublishArgs {
    pub config: PathBuf,
    pub out: PathBuf,
    pub version: Option<String>,
    pub force: bool,
    pub curseforge_key: Option<String>,
    /// 변경 로그에 남길 메모 (플레이어 런처에 표시)
    pub notes: Option<String>,
    pub log: Logger,
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Outcome {
    Published {
        manifest: Manifest,
        diff: Diff,
        /// 서버 전용으로 판정되어 배포하지 않은 파일
        server_only: Vec<ServerOnly>,
    },
    Unchanged {
        current: String,
    },
}

#[derive(Debug, Default)]
pub struct Diff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

pub fn publish(args: &PublishArgs, fetcher: &dyn Fetcher) -> Result<Outcome> {
    let (cfg, base) = PackConfig::load(&args.config)?;
    let _lock = Lock::acquire(&args.out)?;
    let mut store = Store::open(&args.out, fetcher, args.log.clone())?;
    let mut collected = layers::collect(&cfg, &base, &mut store, args.curseforge_key.as_deref())?;
    let rules = PolicyRules::new(&cfg.policy)?;
    let server_only = side::filter(
        &mut collected.files,
        &SideRules::new(&cfg.side)?,
        cfg.auto_side,
        fetcher,
        &args.log,
    );
    for s in &server_only {
        args.log.log(format!(
            "서버 전용이라 배포하지 않음: {} ({})",
            s.path, s.reason
        ));
    }

    // 자동으로 받을 수 없는 파일이 남아 있으면 무엇을 직접 받아야 하는지 한 번에 알려준다.
    let unavailable: Vec<String> = collected
        .files
        .values()
        .filter_map(|(p, s)| match s {
            Source::Unavailable { hint } if rules.resolve(p.as_str()) != RulePolicy::KeepLocal => {
                Some(format!("  {p}\n    ← {hint}"))
            }
            _ => None,
        })
        .collect();
    if !unavailable.is_empty() {
        bail!(
            "제작자가 외부 배포를 막아 자동으로 받을 수 없는 파일이 있음.\n\
             직접 받아서 dir 레이어(예: extras/)의 같은 경로에 넣은 뒤 다시 publish 하세요:\n{}",
            unavailable.join("\n")
        );
    }

    let mut files = Vec::new();
    for (path, src) in collected.files.values() {
        let policy = match rules.resolve(path.as_str()) {
            RulePolicy::Overwrite => Policy::Overwrite,
            RulePolicy::Ask => Policy::Ask,
            RulePolicy::Once => Policy::Once,
            RulePolicy::KeepLocal => continue,
        };
        let digest = store
            .put(src)
            .with_context(|| format!("{path} 처리 실패"))?;
        let urls = match src {
            Source::Remote(rf) => rf.urls.clone(),
            _ => vec![],
        };
        files.push(FileEntry {
            path: path.clone(),
            sha256: digest.sha256,
            size: digest.size,
            policy,
            urls,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    store.save_cache()?;

    let minecraft = cfg.minecraft.or(collected.minecraft).context(
        "Minecraft 버전을 알 수 없음: pack.toml에 minecraft = \"...\" 를 지정하거나 mrpack 레이어를 사용",
    )?;
    let loader = cfg.loader.or(collected.loader).context(
        "로더를 알 수 없음: pack.toml에 loader = { type = \"neoforge\", version = \"...\" } 를 지정",
    )?;

    let now = chrono::Utc::now();
    let version = args
        .version
        .clone()
        .unwrap_or_else(|| now.format("%Y%m%d-%H%M%S").to_string());
    let pack_dir = args.out.join("packs").join(&cfg.name);
    let version_path = pack_dir.join("versions").join(format!("{version}.json"));
    if version_path.exists() {
        bail!("이미 존재하는 버전: {version}");
    }

    let manifest = Manifest {
        schema: SCHEMA_VERSION,
        pack: cfg.name.clone(),
        version,
        published_at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        minecraft,
        loader,
        title: cfg.title,
        server: cfg.server,
        instance: cfg.instance.to_settings(),
        files,
    };
    manifest.validate()?;

    let latest_path = pack_dir.join("latest.json");
    let previous: Option<Manifest> = read_json_opt(&latest_path)?;
    if let Some(prev) = &previous {
        if prev.same_content(&manifest) && !args.force {
            return Ok(Outcome::Unchanged {
                current: prev.version.clone(),
            });
        }
    }
    let diff = diff(previous.as_ref(), &manifest);

    write_json(&version_path, &manifest)?;
    let changelog_path = pack_dir.join("changelog.json");
    let mut changelog: Changelog = read_json_opt(&changelog_path)?.unwrap_or_default();
    changelog.push(ChangelogEntry {
        version: manifest.version.clone(),
        published_at: manifest.published_at.clone(),
        notes: clean_notes(args.notes.clone()),
        added: diff.added.clone(),
        removed: diff.removed.clone(),
        changed: diff.changed.clone(),
    });
    write_json(&changelog_path, &changelog)?;
    set_latest(&args.out, &manifest)?;
    Ok(Outcome::Published {
        manifest,
        diff,
        server_only,
    })
}

fn diff(prev: Option<&Manifest>, next: &Manifest) -> Diff {
    let map = |m: &Manifest| -> BTreeMap<String, String> {
        m.files
            .iter()
            .map(|f| (f.path.to_string(), f.sha256.clone()))
            .collect()
    };
    let old = prev.map(map).unwrap_or_default();
    let new = map(next);
    let mut d = Diff::default();
    for (p, h) in &new {
        match old.get(p) {
            None => d.added.push(p.clone()),
            Some(o) if o != h => d.changed.push(p.clone()),
            _ => {}
        }
    }
    d.removed = old
        .keys()
        .filter(|p| !new.contains_key(*p))
        .cloned()
        .collect();
    d
}

fn set_latest(out: &Path, m: &Manifest) -> Result<()> {
    write_json(&out.join("packs").join(&m.pack).join("latest.json"), m)?;
    let index_path = out.join("packs").join("index.json");
    let mut index: PackIndex = read_json_opt(&index_path)?.unwrap_or_default();
    index.upsert(m);
    write_json(&index_path, &index)
}

pub(crate) fn clean_notes(n: Option<String>) -> Option<String> {
    n.map(|n| n.trim().replace("\r\n", "\n"))
        .filter(|n| !n.is_empty())
}

pub fn changelog(out: &Path, pack: &str) -> Result<Changelog> {
    if !mcl_core::is_valid_ident(pack) {
        bail!("잘못된 팩 이름");
    }
    Ok(read_json_opt(&out.join("packs").join(pack).join("changelog.json"))?.unwrap_or_default())
}

/// 이미 배포한 버전의 메모를 바꾼다. 변경 로그에 그 버전이 없으면 (기능 도입 전 버전) 오류.
pub fn set_notes(out: &Path, pack: &str, version: &str, notes: Option<String>) -> Result<()> {
    let _lock = Lock::acquire(out)?;
    let mut c = changelog(out, pack)?;
    let e = c
        .entries
        .iter_mut()
        .find(|e| e.version == version)
        .with_context(|| format!("변경 로그에 없는 버전: {version}"))?;
    e.notes = clean_notes(notes);
    write_json(&out.join("packs").join(pack).join("changelog.json"), &c)
}

/// (버전, 현재 버전 여부) 목록. 오래된 순.
pub fn versions(out: &Path, pack: &str) -> Result<Vec<(String, bool)>> {
    let dir = out.join("packs").join(pack);
    let current = read_json_opt::<Manifest>(&dir.join("latest.json"))?.map(|m| m.version);
    let mut v: Vec<String> = fs::read_dir(dir.join("versions"))
        .with_context(|| format!("팩을 찾을 수 없음: {pack}"))?
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".json")
                .map(String::from)
        })
        .collect();
    v.sort();
    Ok(v.into_iter()
        .map(|x| {
            let cur = current.as_deref() == Some(x.as_str());
            (x, cur)
        })
        .collect())
}

pub fn rollback(out: &Path, pack: &str, version: &str) -> Result<Manifest> {
    let _lock = Lock::acquire(out)?;
    if !mcl_core::is_valid_ident(pack) || !mcl_core::is_valid_ident(version) {
        bail!("잘못된 팩 이름 또는 버전");
    }
    let path = out
        .join("packs")
        .join(pack)
        .join("versions")
        .join(format!("{version}.json"));
    let m: Manifest = read_json_opt(&path)?.with_context(|| format!("버전이 없음: {version}"))?;
    m.validate()?;
    set_latest(out, &m)?;
    Ok(m)
}

fn read_json_opt<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => {
            Ok(Some(serde_json::from_slice(&b).with_context(|| {
                format!("{} 파싱 실패", path.display())
            })?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// 임시 파일에 쓴 뒤 rename. 클라이언트가 반쯤 쓰인 JSON을 받는 일이 없도록.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let dir = path.parent().context("상위 폴더 없음")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut tmp, value)?;
    tmp.persist(path)?;
    Ok(())
}
