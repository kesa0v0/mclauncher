//! Modrinth 모드팩(.mrpack) 읽기.
//! 스펙: https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use mcl_core::{Loader, LoaderKind, RelPath};
use serde::Deserialize;

use crate::layers::{PackContents, RemoteFile, Source};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format_version: u32,
    game: String,
    files: Vec<IndexFile>,
    dependencies: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexFile {
    path: String,
    hashes: Hashes,
    env: Option<Env>,
    downloads: Vec<String>,
    file_size: u64,
}

#[derive(Deserialize)]
struct Hashes {
    sha1: Option<String>,
    sha512: Option<String>,
}

#[derive(Deserialize)]
struct Env {
    client: String,
}

pub fn read(path: &Path) -> Result<PackContents> {
    let mut zip = zip::ZipArchive::new(
        File::open(path).with_context(|| format!("{} 를 열 수 없음", path.display()))?,
    )?;
    let index: Index = serde_json::from_reader(
        zip.by_name("modrinth.index.json")
            .context("modrinth.index.json 이 없음 (.mrpack 파일이 맞는지 확인)")?,
    )
    .context("modrinth.index.json 파싱 실패")?;
    if index.format_version != 1 || index.game != "minecraft" {
        bail!(
            "지원하지 않는 mrpack (formatVersion={}, game={})",
            index.format_version,
            index.game
        );
    }

    let mut files = Vec::new();
    for f in index.files {
        if f.env.as_ref().is_some_and(|e| e.client == "unsupported") {
            continue; // 서버 전용
        }
        let rel = RelPath::new(f.path.clone())
            .with_context(|| format!("mrpack 안의 잘못된 경로: {:?}", f.path))?;
        if f.downloads.is_empty() {
            bail!("다운로드 URL이 없는 파일: {}", f.path);
        }
        files.push((
            rel,
            Source::Remote(RemoteFile {
                urls: f.downloads,
                sha1: f.hashes.sha1,
                sha512: f.hashes.sha512,
                size: Some(f.file_size),
            }),
        ));
    }

    for prefix in ["overrides/", "client-overrides/"] {
        zip_overrides(&mut zip, path, prefix, &mut files)?;
    }

    let d = &index.dependencies;
    let loader = [
        ("neoforge", LoaderKind::Neoforge),
        ("forge", LoaderKind::Forge),
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
    ]
    .into_iter()
    .find_map(|(k, kind)| {
        d.get(k).map(|v| Loader {
            kind,
            version: v.clone(),
        })
    });

    Ok(PackContents {
        minecraft: d.get("minecraft").cloned(),
        loader,
        files,
    })
}

/// zip 안의 `prefix` 폴더 파일들을 게임 폴더 기준 경로로 추가한다.
pub(crate) fn zip_overrides(
    zip: &mut zip::ZipArchive<File>,
    archive: &Path,
    prefix: &str,
    out: &mut Vec<(RelPath, Source)>,
) -> Result<()> {
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        let name = entry.name();
        if entry.is_dir() || !name.starts_with(prefix) {
            continue;
        }
        let rel = RelPath::new(&name[prefix.len()..])
            .with_context(|| format!("모드팩 안의 잘못된 경로: {name:?}"))?;
        out.push((
            rel,
            Source::ZipEntry {
                archive: PathBuf::from(archive),
                name: name.to_string(),
            },
        ));
    }
    Ok(())
}
