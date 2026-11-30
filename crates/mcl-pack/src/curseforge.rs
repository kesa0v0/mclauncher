//! CurseForge 모드팩.
//! https://docs.curseforge.com/rest-api/
//!
//! API 키는 publish 하는 쪽(홈서버)에서만 쓴다. manifest에는 forgecdn 다운로드 URL만
//! 들어가므로 클라이언트는 키 없이 받는다.
//! 제작자가 외부 배포를 막은 파일은 API가 URL을 주지 않으므로 `Source::Unavailable`이 되고,
//! 뒤 레이어(dir)에서 같은 경로로 직접 넣어줘야 한다.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::{bail, Context, Result};
use mcl_core::{Loader, LoaderKind, RelPath};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::config::IdOrName;
use crate::http::{get_json, post_json, Fetcher};
use crate::layers::{PackContents, RemoteFile, Source};

pub const API: &str = "https://api.curseforge.com/v1";
const GAME_MINECRAFT: u32 = 432;
const CLASS_MODPACK: u32 = 4471;
const HASH_SHA1: u32 = 1;
const BATCH: usize = 100;

pub struct Api<'a> {
    f: &'a dyn Fetcher,
    key: &'a str,
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mod {
    id: u64,
    slug: String,
    class_id: Option<u32>,
    main_file_id: u64,
    links: Option<Links>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Links {
    website_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfFile {
    id: u64,
    display_name: String,
    file_name: String,
    download_url: Option<String>,
    hashes: Vec<CfHash>,
    file_length: u64,
}

#[derive(Deserialize)]
struct CfHash {
    value: String,
    algo: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    data: Vec<T>,
    pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    index: u64,
    result_count: u64,
    total_count: u64,
}

impl<'a> Api<'a> {
    pub fn new(f: &'a dyn Fetcher, key: &'a str) -> Self {
        Api { f, key }
    }

    fn headers(&self) -> [(&'static str, &str); 2] {
        [("x-api-key", self.key), ("Accept", "application/json")]
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(get_json::<Data<T>>(self.f, &format!("{API}{path}"), &self.headers())?.data)
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: serde_json::Value) -> Result<T> {
        Ok(post_json::<Data<T>>(self.f, &format!("{API}{path}"), &self.headers(), &body)?.data)
    }

    fn find_modpack(&self, project: &IdOrName) -> Result<Mod> {
        match project {
            IdOrName::Id(id) => self.get(&format!("/mods/{id}")),
            IdOrName::Name(slug) => {
                if !slug
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                {
                    bail!("잘못된 CurseForge slug: {slug:?}");
                }
                let found: Vec<Mod> = self.get(&format!(
                    "/mods/search?gameId={GAME_MINECRAFT}&classId={CLASS_MODPACK}&slug={slug}"
                ))?;
                found
                    .into_iter()
                    .find(|m| m.slug == *slug)
                    .with_context(|| format!("CurseForge에서 모드팩을 찾을 수 없음: {slug}"))
            }
        }
    }

    fn find_file(&self, m: &Mod, file: Option<&IdOrName>) -> Result<CfFile> {
        match file {
            None => self.get(&format!("/mods/{}/files/{}", m.id, m.main_file_id)),
            Some(IdOrName::Id(fid)) => self.get(&format!("/mods/{}/files/{fid}", m.id)),
            Some(IdOrName::Name(name)) => {
                let mut index = 0;
                loop {
                    let page: Page<CfFile> = get_json(
                        self.f,
                        &format!("{API}/mods/{}/files?index={index}&pageSize=50", m.id),
                        &self.headers(),
                    )?;
                    if let Some(f) = page
                        .data
                        .into_iter()
                        .find(|f| f.display_name == *name || f.file_name == *name)
                    {
                        return Ok(f);
                    }
                    index = page.pagination.index + page.pagination.result_count;
                    if page.pagination.result_count == 0 || index >= page.pagination.total_count {
                        bail!("{} 에 파일 {name:?} 이(가) 없음", m.slug);
                    }
                }
            }
        }
    }

    /// 모드팩 zip 파일을 찾는다. (선택된 파일 표시 이름, zip)
    pub fn resolve_pack(
        &self,
        project: &IdOrName,
        file: Option<&IdOrName>,
    ) -> Result<(String, RemoteFile)> {
        let m = self.find_modpack(project)?;
        let f = self.find_file(&m, file)?;
        let Some(url) = &f.download_url else {
            bail!(
                "모드팩 파일을 API로 받을 수 없음 (배포 제한). 직접 받아 curseforge-zip 레이어로 지정하세요"
            );
        };
        Ok((f.display_name.clone(), remote(&f, url)))
    }
}

fn remote(f: &CfFile, url: &str) -> RemoteFile {
    RemoteFile {
        urls: vec![url.to_string()],
        sha1: f
            .hashes
            .iter()
            .find(|h| h.algo == HASH_SHA1)
            .map(|h| h.value.clone()),
        sha512: None,
        size: Some(f.file_length),
    }
}

/// classId → 게임 폴더
fn class_folder(class_id: Option<u32>) -> Option<&'static str> {
    match class_id? {
        6 => Some("mods"),
        12 => Some("resourcepacks"),
        6552 => Some("shaderpacks"),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZipManifest {
    manifest_type: String,
    minecraft: McInfo,
    files: Vec<ZipFile>,
    overrides: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McInfo {
    version: String,
    mod_loaders: Vec<ModLoader>,
}

#[derive(Deserialize)]
struct ModLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Deserialize)]
struct ZipFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "yes")]
    required: bool,
}

fn yes() -> bool {
    true
}

fn parse_loader(id: &str) -> Option<Loader> {
    let (kind, version) = id.split_once('-')?;
    let kind = match kind {
        "neoforge" => LoaderKind::Neoforge,
        "forge" => LoaderKind::Forge,
        "fabric" => LoaderKind::Fabric,
        "quilt" => LoaderKind::Quilt,
        _ => return None,
    };
    Some(Loader {
        kind,
        version: version.to_string(),
    })
}

/// CurseForge 모드팩 zip을 읽는다. 모드 다운로드 정보를 얻으려면 API가 필요하다.
pub fn read_zip(path: &Path, api: &Api) -> Result<PackContents> {
    let mut zip = zip::ZipArchive::new(
        File::open(path).with_context(|| format!("{} 를 열 수 없음", path.display()))?,
    )?;
    let m: ZipManifest = serde_json::from_reader(
        zip.by_name("manifest.json")
            .context("manifest.json 이 없음 (CurseForge 모드팩 zip이 맞는지 확인)")?,
    )
    .context("manifest.json 파싱 실패")?;
    if m.manifest_type != "minecraftModpack" {
        bail!("지원하지 않는 manifestType: {}", m.manifest_type);
    }
    let loader = m
        .minecraft
        .mod_loaders
        .iter()
        .max_by_key(|l| l.primary)
        .map(|l| parse_loader(&l.id).with_context(|| format!("알 수 없는 로더: {}", l.id)))
        .transpose()?;

    let wanted: Vec<&ZipFile> = m.files.iter().filter(|f| f.required).collect();
    let mut files: HashMap<u64, CfFile> = HashMap::new();
    let mut mods: HashMap<u64, Mod> = HashMap::new();
    for chunk in wanted.chunks(BATCH) {
        let ids: Vec<u64> = chunk.iter().map(|f| f.file_id).collect();
        let got: Vec<CfFile> = api.post("/mods/files", serde_json::json!({ "fileIds": ids }))?;
        files.extend(got.into_iter().map(|f| (f.id, f)));
        let ids: Vec<u64> = chunk.iter().map(|f| f.project_id).collect();
        let got: Vec<Mod> = api.post("/mods", serde_json::json!({ "modIds": ids }))?;
        mods.extend(got.into_iter().map(|m| (m.id, m)));
    }

    let mut out = Vec::new();
    for w in wanted {
        let f = files.get(&w.file_id).with_context(|| {
            format!(
                "CurseForge 파일을 찾을 수 없음: {}/{}",
                w.project_id, w.file_id
            )
        })?;
        let md = mods.get(&w.project_id);
        let Some(folder) = class_folder(md.and_then(|m| m.class_id)) else {
            eprintln!(
                "  경고: {} 는 설치 위치를 알 수 없는 종류라 건너뜀 (필요하면 dir 레이어로 직접 추가)",
                f.file_name
            );
            continue;
        };
        let rel = RelPath::new(format!("{folder}/{}", f.file_name))
            .with_context(|| format!("잘못된 파일 이름: {:?}", f.file_name))?;
        let src = match &f.download_url {
            Some(url) => Source::Remote(remote(f, url)),
            None => {
                let page = md
                    .and_then(|m| m.links.as_ref()?.website_url.clone())
                    .unwrap_or_else(|| {
                        format!("https://www.curseforge.com/projects/{}", w.project_id)
                    });
                Source::Unavailable {
                    hint: format!("{page}/files/{}", f.id),
                }
            }
        };
        out.push((rel, src));
    }

    let prefix = format!("{}/", m.overrides.as_deref().unwrap_or("overrides"));
    crate::mrpack::zip_overrides(&mut zip, path, &prefix, &mut out)?;

    Ok(PackContents {
        minecraft: Some(m.minecraft.version),
        loader,
        files: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_ids() {
        assert_eq!(
            parse_loader("neoforge-21.1.77"),
            Some(Loader {
                kind: LoaderKind::Neoforge,
                version: "21.1.77".into()
            })
        );
        assert_eq!(
            parse_loader("forge-47.2.0").unwrap().kind,
            LoaderKind::Forge
        );
        assert_eq!(parse_loader("liteloader-1"), None);
    }
}
