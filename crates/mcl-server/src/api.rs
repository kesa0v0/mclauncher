//! 관리자 API.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path as FsPath, PathBuf};

use axum::body::Body;
use axum::extract::{Extension, Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mcl_core::{LauncherRelease, Manifest};
use mcl_pack::config::{LayerSource, PackConfig};
use mcl_pack::gc::GcOptions;
use mcl_pack::log::Logger;
use mcl_pack::publish::{Outcome, PublishArgs};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::jobs::Job;
use crate::{files, AdminUser, ApiError, ApiResult, Shared};

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/me", get(me))
        .route("/packs", get(list_packs).post(create_pack))
        .route("/packs/{name}", get(pack_detail))
        .route("/packs/{name}/config", get(get_config).put(put_config))
        .route("/packs/{name}/versions/{version}/diff", get(version_diff))
        .route("/packs/{name}/versions/{version}/notes", put(put_notes))
        .route("/packs/{name}/publish", post(publish))
        .route("/packs/{name}/rollback", post(rollback))
        .route("/packs/{name}/files", get(files::list))
        .route(
            "/packs/{name}/files/{*path}",
            put(files::upload).delete(files::delete),
        )
        .route("/packs/{name}/mkdir", post(files::mkdir))
        .route("/gc", post(gc))
        .route("/launcher", get(get_launcher).put(put_launcher))
        .route("/jobs", get(list_jobs))
        .route("/jobs/{id}", get(get_job))
}

pub(crate) fn check_name(name: &str) -> Result<(), ApiError> {
    if mcl_core::is_valid_ident(name) {
        Ok(())
    } else {
        Err(ApiError::bad(format!("잘못된 팩 이름: {name:?}")))
    }
}

pub(crate) fn workspace(st: &Shared, name: &str) -> PathBuf {
    st.cfg.packs_dir.join(name)
}

fn config_path(st: &Shared, name: &str) -> PathBuf {
    workspace(st, name).join("pack.toml")
}

/// 블로킹 작업을 별도 스레드에서 실행
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

// ───────────────────────── 조회 ─────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Me {
    user: String,
    curseforge_key: bool,
}

async fn me(State(st): State<Shared>, Extension(user): Extension<AdminUser>) -> Json<Me> {
    Json(Me {
        user: user.0,
        curseforge_key: st.cfg.curseforge_key.is_some(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionSummary {
    version: String,
    published_at: String,
    files: usize,
    bytes: u64,
    added: usize,
    changed: usize,
    removed: usize,
    current: bool,
    /// 변경 로그 메모
    notes: Option<String>,
    /// 변경 로그에 항목이 있어 메모를 고칠 수 있는지
    in_changelog: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackSummary {
    name: String,
    title: Option<String>,
    configured: bool,
    config_error: Option<String>,
    current: Option<String>,
    published_at: Option<String>,
    minecraft: Option<String>,
    loader: Option<String>,
    files: usize,
    bytes: u64,
    versions: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackDetail {
    #[serde(flatten)]
    summary: PackSummary,
    server: Option<String>,
    version_list: Vec<VersionSummary>,
}

fn read_manifest(path: &FsPath) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// (버전 이름, manifest) 최신순
fn versions_of(st: &Shared, name: &str) -> Vec<(String, Manifest)> {
    let dir = st.cfg.public_dir.join("packs").join(name).join("versions");
    let mut v: Vec<(String, Manifest)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let p = e.ok()?.path();
            let n = p.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            Some((n, read_manifest(&p)?))
        })
        .collect();
    v.sort_by(|a, b| b.1.published_at.cmp(&a.1.published_at).then(b.0.cmp(&a.0)));
    v
}

fn current_of(st: &Shared, name: &str) -> Option<Manifest> {
    read_manifest(
        &st.cfg
            .public_dir
            .join("packs")
            .join(name)
            .join("latest.json"),
    )
}

#[derive(Serialize, Default)]
struct Diff {
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
}

fn diff(old: Option<&Manifest>, new: &Manifest) -> Diff {
    let map = |m: &Manifest| -> BTreeMap<String, String> {
        m.files
            .iter()
            .map(|f| (f.path.to_string(), f.sha256.clone()))
            .collect()
    };
    let o = old.map(map).unwrap_or_default();
    let n = map(new);
    let mut d = Diff::default();
    for (p, h) in &n {
        match o.get(p) {
            None => d.added.push(p.clone()),
            Some(x) if x != h => d.changed.push(p.clone()),
            _ => {}
        }
    }
    d.removed = o.keys().filter(|p| !n.contains_key(*p)).cloned().collect();
    d
}

fn loader_text(m: &Manifest) -> String {
    use mcl_core::LoaderKind::*;
    let kind = match m.loader.kind {
        Neoforge => "NeoForge",
        Forge => "Forge",
        Fabric => "Fabric",
        Quilt => "Quilt",
    };
    format!("{kind} {}", m.loader.version)
}

fn summary(st: &Shared, name: &str, versions: &[(String, Manifest)]) -> PackSummary {
    let cfg_path = config_path(st, name);
    let configured = cfg_path.is_file();
    let (title, config_error) = if configured {
        match PackConfig::load(&cfg_path) {
            Ok((c, _)) => (c.title, None),
            Err(e) => (None, Some(format!("{e:#}"))),
        }
    } else {
        (None, None)
    };
    let cur = current_of(st, name);
    PackSummary {
        name: name.to_string(),
        title: title.or_else(|| cur.as_ref().and_then(|m| m.title.clone())),
        configured,
        config_error,
        current: cur.as_ref().map(|m| m.version.clone()),
        published_at: cur.as_ref().map(|m| m.published_at.clone()),
        minecraft: cur.as_ref().map(|m| m.minecraft.clone()),
        loader: cur.as_ref().map(loader_text),
        files: cur.as_ref().map_or(0, |m| m.files.len()),
        bytes: cur
            .as_ref()
            .map_or(0, |m| m.files.iter().map(|f| f.size).sum()),
        versions: versions.len(),
    }
}

fn pack_names(st: &Shared) -> BTreeSet<String> {
    let dirs = |p: PathBuf| {
        std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(String::from))
            .filter(|n| mcl_core::is_valid_ident(n))
            .collect::<Vec<_>>()
    };
    dirs(st.cfg.packs_dir.clone())
        .into_iter()
        .chain(dirs(st.cfg.public_dir.join("packs")))
        .collect()
}

async fn list_packs(State(st): State<Shared>) -> ApiResult<Vec<PackSummary>> {
    blocking(move || {
        Ok(pack_names(&st)
            .into_iter()
            .map(|n| {
                let v = versions_of(&st, &n);
                summary(&st, &n, &v)
            })
            .collect())
    })
    .await
    .map(Json)
}

async fn pack_detail(State(st): State<Shared>, Path(name): Path<String>) -> ApiResult<PackDetail> {
    check_name(&name)?;
    blocking(move || {
        if !pack_names(&st).contains(&name) {
            return Err(ApiError::not_found("팩이 없습니다"));
        }
        let versions = versions_of(&st, &name);
        let current = current_of(&st, &name);
        let changelog = mcl_pack::publish::changelog(&st.cfg.public_dir, &name)?;
        let list = versions
            .iter()
            .enumerate()
            .map(|(i, (v, m))| {
                let d = diff(versions.get(i + 1).map(|x| &x.1), m);
                let entry = changelog.entries.iter().find(|e| e.version == *v);
                VersionSummary {
                    version: v.clone(),
                    published_at: m.published_at.clone(),
                    files: m.files.len(),
                    bytes: m.files.iter().map(|f| f.size).sum(),
                    added: d.added.len(),
                    changed: d.changed.len(),
                    removed: d.removed.len(),
                    current: current.as_ref().is_some_and(|c| c.version == *v),
                    notes: entry.and_then(|e| e.notes.clone()),
                    in_changelog: entry.is_some(),
                }
            })
            .collect();
        Ok(PackDetail {
            summary: summary(&st, &name, &versions),
            server: current.and_then(|m| m.server),
            version_list: list,
        })
    })
    .await
    .map(Json)
}

async fn version_diff(
    State(st): State<Shared>,
    Path((name, version)): Path<(String, String)>,
) -> ApiResult<serde_json::Value> {
    check_name(&name)?;
    blocking(move || {
        let versions = versions_of(&st, &name);
        let i = versions
            .iter()
            .position(|(v, _)| *v == version)
            .ok_or_else(|| ApiError::not_found("버전이 없습니다"))?;
        let d = diff(versions.get(i + 1).map(|x| &x.1), &versions[i].1);
        Ok(json!({ "previous": versions.get(i + 1).map(|x| &x.0), "diff": d }))
    })
    .await
    .map(Json)
}

// ───────────────────────── 설정 ─────────────────────────

#[derive(Deserialize)]
struct CreatePack {
    name: String,
    title: Option<String>,
}

fn template(name: &str, title: &str) -> String {
    format!(
        r#"name = "{name}"
title = "{title}"
# server = "mc.example.com"      # 플레이 시 바로 접속할 주소
minecraft = "1.21.1"
loader = {{ type = "neoforge", version = "21.1.77" }}
# remove = ["mods/unwanted-*.jar"]
# 서버 폴더의 모드 중 Modrinth 에 서버 전용으로 등록된 모드는 자동으로 뺀다. 끄려면 false.
# auto-side = false

# 기반 모드팩 (선택)
# [[layer]]
# modrinth = "some-modpack"
# version = "1.0.0"

# 마크 서버 폴더 (itzg/minecraft-server 의 /data 를 읽기 전용으로 마운트한 경로)
[[layer]]
dir = "/mc/{name}"
include = ["mods/", "config/", "defaultconfigs/", "kubejs/"]

# 클라이언트 전용 추가 파일. 관리자 화면의 '파일' 탭에서 올릴 수 있다.
[[layer]]
dir = "extras"

[policy]
"config/" = "ask"
"options.txt" = "once"
"servers.dat" = "once"

# 클라이언트 / 서버 전용 지정 (자동 판정보다 우선). server 는 배포하지 않는다.
# [side]
# "mods/spark-*.jar" = "server"
# "mods/some-mod.jar" = "both"       # 자동 판정이 틀렸을 때

# [instance]
# memory = 8192
"#
    )
}

async fn create_pack(
    State(st): State<Shared>,
    Json(req): Json<CreatePack>,
) -> ApiResult<serde_json::Value> {
    check_name(&req.name)?;
    blocking(move || {
        let dir = workspace(&st, &req.name);
        if dir.join("pack.toml").exists() {
            return Err(ApiError::conflict("이미 있는 팩입니다"));
        }
        std::fs::create_dir_all(dir.join("extras"))?;
        let title = req
            .title
            .unwrap_or_else(|| req.name.clone())
            .replace('"', "'");
        write_atomic(
            &dir.join("pack.toml"),
            template(&req.name, &title).as_bytes(),
        )?;
        Ok(json!({ "name": req.name }))
    })
    .await
    .map(Json)
}

#[derive(Serialize, Deserialize)]
struct ConfigText {
    text: String,
}

async fn get_config(State(st): State<Shared>, Path(name): Path<String>) -> ApiResult<ConfigText> {
    check_name(&name)?;
    let text = tokio::fs::read_to_string(config_path(&st, &name)).await?;
    Ok(Json(ConfigText { text }))
}

/// 저장 전에 파싱/검증하고, 없는 폴더/파일은 경고로 알려준다.
async fn put_config(
    State(st): State<Shared>,
    Path(name): Path<String>,
    Json(req): Json<ConfigText>,
) -> ApiResult<serde_json::Value> {
    check_name(&name)?;
    blocking(move || {
        let base = workspace(&st, &name);
        let cfg = PackConfig::parse(&req.text, &base)?;
        if cfg.name != name {
            return Err(ApiError::bad(format!("name 은 폴더 이름과 같아야 합니다: \"{name}\"")));
        }
        let mut warnings = Vec::new();
        for (i, l) in cfg.layers.iter().enumerate() {
            let missing = match l.source(&base)? {
                LayerSource::Dir(p) => (!p.is_dir()).then_some(p),
                LayerSource::Mrpack(p) | LayerSource::CurseForgeZip(p) => (!p.is_file()).then_some(p),
                LayerSource::CurseForge { .. } if st.cfg.curseforge_key.is_none() => {
                    warnings.push(format!("{}번째 레이어: CurseForge API 키(MCL_CURSEFORGE_KEY)가 설정되지 않았습니다", i + 1));
                    None
                }
                _ => None,
            };
            if let Some(p) = missing {
                warnings.push(format!("{}번째 레이어: 없는 경로 {}", i + 1, p.display()));
            }
        }
        std::fs::create_dir_all(&base)?;
        write_atomic(&base.join("pack.toml"), req.text.as_bytes())?;
        Ok(json!({ "warnings": warnings }))
    })
    .await
    .map(Json)
}

pub(crate) fn write_atomic(path: &FsPath, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("mcl-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

// ───────────────────────── 작업 ─────────────────────────

#[derive(Serialize)]
struct JobRef {
    id: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PublishReq {
    force: bool,
    version: Option<String>,
    notes: Option<String>,
}

async fn publish(
    State(st): State<Shared>,
    Extension(user): Extension<AdminUser>,
    Path(name): Path<String>,
    body: Option<Json<PublishReq>>,
) -> ApiResult<JobRef> {
    check_name(&name)?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let config = config_path(&st, &name);
    if !config.is_file() {
        return Err(ApiError::not_found("pack.toml 이 없습니다"));
    }
    let job = st
        .jobs
        .start("publish", Some(&name), &user.0)
        .ok_or_else(|| ApiError::conflict("다른 작업이 진행 중입니다"))?;
    let id = job.id();
    tokio::task::spawn_blocking(move || {
        let log = job.clone();
        let args = PublishArgs {
            config,
            out: st.cfg.public_dir.clone(),
            version: req.version,
            force: req.force,
            curseforge_key: st.cfg.curseforge_key.clone(),
            notes: req.notes,
            log: Logger::new(move |m| log.log(m)),
        };
        job.log(&format!("{name} 배포 시작"));
        let result = mcl_pack::publish::publish(&args, &*st.fetcher).map(|o| match o {
            Outcome::Unchanged { current } => {
                job.log(&format!("변경 사항 없음 (현재 버전 {current})"));
                json!({ "status": "unchanged", "version": current })
            }
            Outcome::Published {
                manifest,
                diff,
                server_only,
            } => {
                job.log(&format!(
                    "배포 완료: {} (파일 {}개)",
                    manifest.version,
                    manifest.files.len()
                ));
                for (sign, list) in [
                    ("+", &diff.added),
                    ("~", &diff.changed),
                    ("-", &diff.removed),
                ] {
                    for p in list {
                        job.log(&format!("  {sign} {p}"));
                    }
                }
                json!({
                    "status": "published",
                    "version": manifest.version,
                    "files": manifest.files.len(),
                    "added": diff.added,
                    "changed": diff.changed,
                    "removed": diff.removed,
                    "serverOnly": server_only.iter().map(|s| s.path.to_string()).collect::<Vec<_>>(),
                })
            }
        });
        job.finish(result);
    });
    Ok(Json(JobRef { id }))
}

#[derive(Deserialize)]
struct NotesReq {
    notes: Option<String>,
}

async fn put_notes(
    State(st): State<Shared>,
    Path((name, version)): Path<(String, String)>,
    Json(req): Json<NotesReq>,
) -> ApiResult<serde_json::Value> {
    check_name(&name)?;
    blocking(move || {
        mcl_pack::publish::set_notes(&st.cfg.public_dir, &name, &version, req.notes)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
struct RollbackReq {
    version: String,
}

async fn rollback(
    State(st): State<Shared>,
    Path(name): Path<String>,
    Json(req): Json<RollbackReq>,
) -> ApiResult<serde_json::Value> {
    check_name(&name)?;
    blocking(move || {
        let m = mcl_pack::publish::rollback(&st.cfg.public_dir, &name, &req.version)?;
        Ok(json!({ "version": m.version }))
    })
    .await
    .map(Json)
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct GcReq {
    keep_versions: Option<usize>,
    dry_run: bool,
}

async fn gc(
    State(st): State<Shared>,
    Extension(user): Extension<AdminUser>,
    Json(req): Json<GcReq>,
) -> ApiResult<JobRef> {
    let job = st
        .jobs
        .start("gc", None, &user.0)
        .ok_or_else(|| ApiError::conflict("다른 작업이 진행 중입니다"))?;
    let id = job.id();
    tokio::task::spawn_blocking(move || {
        let opts = GcOptions {
            keep_versions: req.keep_versions,
            dry_run: req.dry_run,
        };
        job.log(if req.dry_run {
            "정리 미리보기 시작"
        } else {
            "정리 시작"
        });
        let result = mcl_pack::gc::gc(&st.cfg.public_dir, &opts).map(|r| {
            for v in &r.removed_versions {
                job.log(&format!("  버전 삭제: {v}"));
            }
            job.log(&format!(
                "오브젝트 {}개 삭제 ({:.1} MB), {}개 유지",
                r.removed_objects,
                r.freed_bytes as f64 / 1e6,
                r.kept_objects
            ));
            json!({
                "dryRun": req.dry_run,
                "removedVersions": r.removed_versions,
                "removedObjects": r.removed_objects,
                "freedBytes": r.freed_bytes,
                "keptObjects": r.kept_objects,
            })
        });
        job.finish(result);
    });
    Ok(Json(JobRef { id }))
}

// ───────────────────────── 런처 ─────────────────────────

async fn get_launcher(State(st): State<Shared>) -> ApiResult<Option<LauncherRelease>> {
    blocking(move || Ok(mcl_pack::launcher::current(&st.cfg.public_dir)?))
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct LauncherQuery {
    version: String,
    notes: Option<String>,
}

/// 본문: mclauncher.exe 바이트. `?version=0.2.0&notes=...`
async fn put_launcher(
    State(st): State<Shared>,
    Query(q): Query<LauncherQuery>,
    body: Body,
) -> ApiResult<LauncherRelease> {
    if !mcl_core::is_valid_ident(&q.version) {
        return Err(ApiError::bad(
            "버전은 영문/숫자/-/_/. 만 사용할 수 있습니다",
        ));
    }
    let dir = st.cfg.public_dir.join(".mcl-pack");
    tokio::fs::create_dir_all(&dir).await?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let tmp = dir.join(format!("launcher-upload-{nonce}.exe"));
    files::save_body(body, &tmp, 512 * 1024 * 1024).await?;
    let path = tmp.clone();
    let result = blocking(move || {
        Ok(mcl_pack::launcher::publish_launcher(
            &st.cfg.public_dir,
            &path,
            &q.version,
            q.notes,
        )?)
    })
    .await;
    let _ = tokio::fs::remove_file(&tmp).await;
    result.map(Json)
}

async fn list_jobs(State(st): State<Shared>) -> Json<Vec<Job>> {
    Json(st.jobs.list())
}

async fn get_job(State(st): State<Shared>, Path(id): Path<u64>) -> ApiResult<Job> {
    st.jobs
        .get(id)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("작업이 없습니다"))
}
