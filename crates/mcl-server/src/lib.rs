//! MCLauncher 배포 서버.
//!
//! ```text
//! /packs/*, /objects/*    배포 파일 (누구나 접근, 클라이언트가 받아 감)
//! /launcher/latest.json    런처 자동 업데이트 정보
//! /admin/                 관리자 웹 화면
//! /admin/api/*            관리자 API
//! ```
//!
//! 관리자 영역은 리버스 프록시(Traefik + Authentik forward auth)가 인증을 맡는다.
//! 서버는 프록시가 붙여 주는 사용자 헤더(`MCL_ADMIN_USER_HEADER`, 예: `X-authentik-username`)가
//! 없으면 거부하고, 데이터를 바꾸는 요청에는 CSRF 방지용 `X-MCL-Request` 헤더를 요구한다.
//! 컨테이너 포트는 외부에 열지 말고 프록시를 통해서만 접근하게 해야 한다.

mod api;
mod files;
mod jobs;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use mcl_pack::http::Fetcher;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

pub use jobs::Jobs;

pub struct Config {
    /// 배포 디렉토리 (mcl-pack --out)
    pub public_dir: PathBuf,
    /// 팩 작업 폴더: `<packs_dir>/<팩>/pack.toml` 과 extras 등
    pub packs_dir: PathBuf,
    /// 관리자 화면 빌드 결과 폴더 (index.html)
    pub ui_dir: Option<PathBuf>,
    pub curseforge_key: Option<String>,
    /// 인증된 사용자 이름이 담긴 헤더. None 이면 인증 검사를 하지 않는다 (개발용).
    pub admin_user_header: Option<String>,
}

pub struct AppState {
    pub cfg: Config,
    pub jobs: Jobs,
    pub fetcher: Arc<dyn Fetcher + Send + Sync>,
}

pub type Shared = Arc<AppState>;

pub fn app(state: Shared) -> Router {
    let public = &state.cfg.public_dir;
    let immutable = SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    let no_cache = SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );

    let guard = || middleware::from_fn_with_state(state.clone(), admin_guard);
    let mut admin = Router::new().nest("/api", api::router());
    // axum 0.8 의 nest 는 끝에 '/'가 붙은 "/admin/" 자체를 받지 않으므로 따로 등록한다
    let mut admin_index = Router::new();
    if let Some(ui) = &state.cfg.ui_dir {
        let index = ui.join("index.html");
        admin = admin.fallback_service(ServeDir::new(ui).fallback(ServeFile::new(&index)));
        admin_index = admin_index.route_service("/admin/", ServeFile::new(&index));
    }
    let admin = admin.layer(guard());
    let admin_index = admin_index.route_layer(guard());

    Router::new()
        .route("/", get(|| async { "MCLauncher 배포 서버" }))
        .nest_service(
            "/objects",
            tower::ServiceBuilder::new()
                .layer(immutable)
                .service(ServeDir::new(public.join("objects"))),
        )
        .nest_service(
            "/packs",
            tower::ServiceBuilder::new()
                .layer(no_cache.clone())
                .service(ServeDir::new(public.join("packs"))),
        )
        .nest_service(
            "/launcher",
            tower::ServiceBuilder::new()
                .layer(no_cache.clone())
                .service(ServeDir::new(public.join("launcher"))),
        )
        // 경로 접두사(예: /mcl) 아래에 있어도 동작하도록 상대 경로로 보낸다
        .route("/admin", get(|| async { Redirect::permanent("admin/") }))
        .nest("/admin", admin)
        .merge(admin_index)
        .with_state(state)
}

#[derive(Clone)]
pub struct AdminUser(pub String);

async fn admin_guard(State(st): State<Shared>, mut req: Request, next: Next) -> Response {
    let user = match &st.cfg.admin_user_header {
        Some(h) => match req
            .headers()
            .get(h)
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.is_empty())
        {
            Some(u) => u.to_string(),
            None => return (StatusCode::UNAUTHORIZED, "인증되지 않은 요청").into_response(),
        },
        None => "admin".to_string(),
    };
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && req.headers().get("x-mcl-request").is_none() {
        return (StatusCode::FORBIDDEN, "X-MCL-Request 헤더가 필요합니다").into_response();
    }
    req.extensions_mut().insert(AdminUser(user));
    next.run(req).await
}

/// API 오류: `{ "error": "..." }`
pub(crate) struct ApiError(pub(crate) StatusCode, pub(crate) String);

impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self {
        ApiError(StatusCode::BAD_REQUEST, msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        ApiError(StatusCode::NOT_FOUND, msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        ApiError(StatusCode::CONFLICT, msg.into())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        let msg = format!("{e:#}");
        let code = if msg.contains("다른 작업") {
            StatusCode::CONFLICT
        } else {
            StatusCode::BAD_REQUEST
        };
        ApiError(code, msg)
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        let code = if e.kind() == std::io::ErrorKind::NotFound {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        ApiError(code, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

pub(crate) type ApiResult<T> = Result<Json<T>, ApiError>;
