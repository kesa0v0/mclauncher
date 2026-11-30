//! 팩 작업 폴더 파일 관리 (extras 업로드 등).
//! 경로는 mcl-core 의 RelPath 로 검증해 작업 폴더 밖으로 나가지 못하게 한다.

use std::path::PathBuf;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::Json;
use futures_util::StreamExt;
use mcl_core::RelPath;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use crate::api::{check_name, workspace};
use crate::{ApiError, ApiResult, Shared};

/// 업로드 한 파일 최대 크기
const MAX_UPLOAD: u64 = 2 * 1024 * 1024 * 1024;

fn resolve(st: &Shared, name: &str, path: &str) -> Result<(PathBuf, Option<RelPath>), ApiError> {
    check_name(name)?;
    let root = workspace(st, name);
    let path = path.trim_matches('/');
    if path.is_empty() {
        return Ok((root, None));
    }
    let rel = RelPath::new(path).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok((rel.to_native(&root), Some(rel)))
}

fn protect(rel: &Option<RelPath>) -> Result<(), ApiError> {
    match rel {
        None => Err(ApiError::bad("작업 폴더 자체는 바꿀 수 없습니다")),
        Some(r) if r.as_str().eq_ignore_ascii_case("pack.toml") => {
            Err(ApiError::bad("pack.toml 은 설정 탭에서 수정하세요"))
        }
        _ => Ok(()),
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    path: String,
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    path: String,
    dir: bool,
    size: u64,
    modified: Option<String>,
}

pub async fn list(
    State(st): State<Shared>,
    Path(name): Path<String>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Vec<Entry>> {
    let (dir, rel) = resolve(&st, &name, &q.path)?;
    let prefix = rel.map(|r| format!("{r}/")).unwrap_or_default();
    let mut rd = tokio::fs::read_dir(&dir).await?;
    let mut out = Vec::new();
    while let Some(e) = rd.next_entry().await? {
        let meta = e.metadata().await?;
        let file_name = e.file_name().to_string_lossy().into_owned();
        out.push(Entry {
            path: format!("{prefix}{file_name}"),
            name: file_name,
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta.modified().ok().map(|t| {
                chrono::DateTime::<chrono::Utc>::from(t)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
            }),
        });
    }
    out.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(Json(out))
}

/// 요청 본문을 그대로 파일로 저장한다 (임시 파일에 받은 뒤 교체).
pub async fn upload(
    State(st): State<Shared>,
    Path((name, path)): Path<(String, String)>,
    body: Body,
) -> ApiResult<serde_json::Value> {
    let (dest, rel) = resolve(&st, &name, &path)?;
    protect(&rel)?;
    if dest.is_dir() {
        return Err(ApiError::bad("같은 이름의 폴더가 있습니다"));
    }
    tokio::fs::create_dir_all(dest.parent().unwrap()).await?;
    let tmp = dest.with_file_name(format!(
        ".{}.upload",
        dest.file_name().unwrap().to_string_lossy()
    ));
    let total = save_body(body, &tmp, MAX_UPLOAD).await?;
    tokio::fs::rename(&tmp, &dest).await?;
    Ok(Json(
        json!({ "path": rel.unwrap().to_string(), "size": total }),
    ))
}

/// 요청 본문을 `path` 에 스트리밍으로 저장한다. 실패하면 파일을 지운다.
pub(crate) async fn save_body(
    body: Body,
    path: &std::path::Path,
    max: u64,
) -> Result<u64, ApiError> {
    let mut f = tokio::fs::File::create(path).await?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    let result: Result<(), ApiError> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ApiError::bad(format!("업로드 중단: {e}")))?;
            total += chunk.len() as u64;
            if total > max {
                return Err(ApiError::bad(format!(
                    "파일이 너무 큽니다 (최대 {} MB)",
                    max / 1024 / 1024
                )));
            }
            f.write_all(&chunk).await?;
        }
        f.flush().await?;
        Ok(())
    }
    .await;
    drop(f);
    if let Err(e) = result {
        let _ = tokio::fs::remove_file(path).await;
        return Err(e);
    }
    Ok(total)
}

pub async fn delete(
    State(st): State<Shared>,
    Path((name, path)): Path<(String, String)>,
) -> ApiResult<serde_json::Value> {
    let (target, rel) = resolve(&st, &name, &path)?;
    protect(&rel)?;
    let meta = tokio::fs::symlink_metadata(&target).await?;
    if meta.is_dir() {
        tokio::fs::remove_dir_all(&target).await?;
    } else {
        tokio::fs::remove_file(&target).await?;
    }
    Ok(Json(json!({ "deleted": rel.unwrap().to_string() })))
}

#[derive(Deserialize)]
pub struct MkdirReq {
    path: String,
}

pub async fn mkdir(
    State(st): State<Shared>,
    Path(name): Path<String>,
    Json(req): Json<MkdirReq>,
) -> ApiResult<serde_json::Value> {
    let (dir, rel) = resolve(&st, &name, &req.path)?;
    protect(&rel)?;
    tokio::fs::create_dir_all(&dir).await?;
    Ok(Json(json!({ "path": rel.unwrap().to_string() })))
}
