//! Modrinth API: 모드팩 프로젝트의 버전에서 .mrpack 파일을 찾는다.
//! https://docs.modrinth.com/api/operations/getprojectversions/

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::http::{get_json, Fetcher};
use crate::layers::RemoteFile;

pub const API: &str = "https://api.modrinth.com/v2";

#[derive(Deserialize)]
struct Version {
    id: String,
    version_number: String,
    date_published: String,
    files: Vec<VersionFile>,
}

#[derive(Deserialize)]
struct VersionFile {
    url: String,
    filename: String,
    primary: bool,
    size: u64,
    hashes: Hashes,
}

#[derive(Deserialize)]
struct Hashes {
    sha1: Option<String>,
    sha512: Option<String>,
}

/// (선택된 버전 번호, .mrpack 파일)
pub fn resolve(
    f: &dyn Fetcher,
    project: &str,
    version: Option<&str>,
) -> Result<(String, RemoteFile)> {
    if project.is_empty()
        || !project
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("잘못된 Modrinth 프로젝트 이름: {project:?}");
    }
    let mut versions: Vec<Version> = get_json(f, &format!("{API}/project/{project}/version"), &[])
        .with_context(|| format!("Modrinth 프로젝트 조회 실패: {project}"))?;
    versions.sort_by(|a, b| b.date_published.cmp(&a.date_published));

    let v = match version {
        Some(want) => versions
            .iter()
            .find(|v| v.version_number == want || v.id == want)
            .with_context(|| format!("{project} 에 버전 {want} 이(가) 없음"))?,
        None => versions
            .first()
            .with_context(|| format!("{project} 에 버전이 없음"))?,
    };
    let file = v
        .files
        .iter()
        .filter(|f| f.filename.ends_with(".mrpack"))
        .max_by_key(|f| f.primary)
        .with_context(|| format!("{project} {} 에 .mrpack 파일이 없음", v.version_number))?;

    Ok((
        v.version_number.clone(),
        RemoteFile {
            urls: vec![file.url.clone()],
            sha1: file.hashes.sha1.clone(),
            sha512: file.hashes.sha512.clone(),
            size: Some(file.size),
        },
    ))
}
