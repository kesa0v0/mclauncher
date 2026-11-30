//! mcl-server 실행 파일. 설정은 환경변수로 받는다.
//!
//! | 변수 | 기본값 | 설명 |
//! |---|---|---|
//! | `MCL_LISTEN` | `0.0.0.0:8080` | 수신 주소 |
//! | `MCL_PUBLIC_DIR` | `/srv/public` | 배포 디렉토리 |
//! | `MCL_PACKS_DIR` | `/srv/packs` | 팩 작업 폴더 |
//! | `MCL_UI_DIR` | `/app/ui` | 관리자 화면 빌드 결과 |
//! | `MCL_ADMIN_USER_HEADER` | (없음) | 프록시가 붙이는 사용자 헤더. 예: `X-authentik-username` |
//! | `MCL_ADMIN_NO_AUTH` | (없음) | `1` 이면 인증 없이 관리자 화면 허용 (개발용) |
//! | `MCL_CURSEFORGE_KEY` | (없음) | CurseForge API 키 |

use std::path::PathBuf;
use std::sync::Arc;

use mcl_pack::http::HttpFetcher;
use mcl_server::{app, AppState, Config, Jobs};

fn env_path(key: &str, default: &str) -> PathBuf {
    std::env::var_os(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| default.into())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let admin_user_header = std::env::var("MCL_ADMIN_USER_HEADER")
        .ok()
        .filter(|s| !s.is_empty());
    let no_auth = std::env::var("MCL_ADMIN_NO_AUTH").is_ok_and(|v| v == "1");
    if admin_user_header.is_none() && !no_auth {
        anyhow::bail!(
            "관리자 인증 헤더가 설정되지 않았습니다.\n\
             MCL_ADMIN_USER_HEADER=X-authentik-username 처럼 프록시가 붙이는 헤더를 지정하거나,\n\
             개발 중이라면 MCL_ADMIN_NO_AUTH=1 로 인증을 끄세요."
        );
    }
    let ui_dir = env_path("MCL_UI_DIR", "/app/ui");
    let cfg = Config {
        public_dir: env_path("MCL_PUBLIC_DIR", "/srv/public"),
        packs_dir: env_path("MCL_PACKS_DIR", "/srv/packs"),
        ui_dir: ui_dir.join("index.html").is_file().then_some(ui_dir),
        curseforge_key: std::env::var("MCL_CURSEFORGE_KEY")
            .ok()
            .filter(|s| !s.is_empty()),
        admin_user_header,
    };
    std::fs::create_dir_all(cfg.public_dir.join("packs"))?;
    std::fs::create_dir_all(&cfg.packs_dir)?;
    if cfg.ui_dir.is_none() {
        eprintln!("경고: 관리자 화면 파일이 없습니다 (MCL_UI_DIR). API만 동작합니다.");
    }

    let listen = std::env::var("MCL_LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let state = Arc::new(AppState {
        cfg,
        jobs: Jobs::default(),
        fetcher: Arc::new(HttpFetcher::new()),
    });
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    eprintln!("mcl-server: http://{listen}");
    axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
