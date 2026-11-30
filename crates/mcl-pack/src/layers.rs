//! 레이어들을 순서대로 겹쳐 최종 파일 목록을 만든다. 뒤 레이어가 앞 레이어를 덮어쓴다.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mcl_core::{Loader, RelPath};

use crate::config::{LayerSource, PackConfig};
use crate::curseforge;
use crate::store::Store;
use crate::{globs, modrinth, mrpack};

#[derive(Debug, Clone)]
pub enum Source {
    Local(PathBuf),
    ZipEntry {
        archive: PathBuf,
        name: String,
    },
    Remote(RemoteFile),
    /// 자동으로 받을 수 없는 파일 (CurseForge 배포 제한). 뒤 레이어가 같은 경로를 채워야 한다.
    Unavailable {
        hint: String,
    },
}

#[derive(Debug, Clone)]
pub struct RemoteFile {
    pub urls: Vec<String>,
    pub sha1: Option<String>,
    pub sha512: Option<String>,
    pub size: Option<u64>,
}

/// 모드팩 하나를 읽은 결과.
pub struct PackContents {
    pub minecraft: Option<String>,
    pub loader: Option<Loader>,
    /// 적용 순서대로
    pub files: Vec<(RelPath, Source)>,
}

#[derive(Default)]
pub struct Collected {
    /// 대소문자 무시 키 → (경로, 원본)
    pub files: BTreeMap<String, (RelPath, Source)>,
    pub minecraft: Option<String>,
    pub loader: Option<Loader>,
}

impl Collected {
    fn insert(&mut self, path: RelPath, src: Source) {
        self.files.insert(path.fold_key(), (path, src));
    }
}

pub fn collect(
    cfg: &PackConfig,
    base: &Path,
    store: &mut Store,
    curseforge_key: Option<&str>,
) -> Result<Collected> {
    let mut out = Collected::default();
    let fetcher = store.fetcher;
    let log = store.log.clone();
    for (i, layer) in cfg.layers.iter().enumerate() {
        let include = globs::set(&layer.include)?;
        let exclude = globs::set(&layer.exclude)?;
        let keep = |p: &RelPath| {
            (layer.include.is_empty() || include.is_match(p.as_str()))
                && !exclude.is_match(p.as_str())
        };
        let ctx = || format!("{}번째 [[layer]]", i + 1);
        let cf_api = || -> Result<curseforge::Api> {
            let key = curseforge_key.context(
                "CurseForge API 키가 필요함: --curseforge-key 또는 MCL_CURSEFORGE_KEY 환경변수",
            )?;
            Ok(curseforge::Api::new(fetcher, key))
        };

        let pack = match layer.source(base)? {
            LayerSource::Dir(root) => {
                for (rel, abs) in walk(&root).with_context(ctx)? {
                    if keep(&rel) {
                        out.insert(rel, Source::Local(abs));
                    }
                }
                continue;
            }
            LayerSource::Mrpack(file) => mrpack::read(&file),
            LayerSource::Modrinth { project, version } => (|| {
                let (v, rf) = modrinth::resolve(fetcher, &project, version.as_deref())?;
                log.log(format!("Modrinth 모드팩: {project} {v}"));
                mrpack::read(&store.fetch_archive(&rf)?)
            })(),
            LayerSource::CurseForge { project, file } => (|| {
                let api = cf_api()?;
                let (v, rf) = api.resolve_pack(&project, file.as_ref())?;
                log.log(format!("CurseForge 모드팩: {v}"));
                let path = store.fetch_archive(&rf)?;
                curseforge::read_zip(&path, &cf_api()?, &log)
            })(),
            LayerSource::CurseForgeZip(file) => {
                (|| curseforge::read_zip(&file, &cf_api()?, &log))()
            }
        }
        .with_context(ctx)?;

        out.minecraft = pack.minecraft.or(out.minecraft.take());
        out.loader = pack.loader.or(out.loader.take());
        for (rel, src) in pack.files {
            if keep(&rel) {
                out.insert(rel, src);
            }
        }
    }

    let remove = globs::set(&cfg.remove)?;
    out.files.retain(|_, (p, _)| !remove.is_match(p.as_str()));
    Ok(out)
}

fn walk(root: &Path) -> Result<Vec<(RelPath, PathBuf)>> {
    if !root.is_dir() {
        anyhow::bail!("폴더가 없음: {}", root.display());
    }
    let mut out = Vec::new();
    for e in walkdir::WalkDir::new(root)
        .follow_links(true)
        .sort_by_file_name()
    {
        let e = e?;
        if !e.file_type().is_file() {
            continue;
        }
        let rel_os = e.path().strip_prefix(root)?;
        let rel = RelPath::from_path(rel_os)
            .with_context(|| format!("배포할 수 없는 파일 이름: {}", e.path().display()))?;
        out.push((rel, e.into_path()));
    }
    Ok(out)
}
