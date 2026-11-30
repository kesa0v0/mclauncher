//! MCLauncher 데스크톱 앱 백엔드: mcl-sync 를 프론트엔드 명령으로 노출한다.
//!
//! 배포 폴더 구조 (포터블):
//! ```text
//! MCLauncher/
//! ├─ mclauncher.exe
//! ├─ mclauncher.json     { "server": "https://..." }  (관리자가 미리 넣어 배포)
//! │                      "autoUpdate": false 로 자동 업데이트를 끌 수 있다
//! └─ prism/              포터블 Prism Launcher
//! ```
//! 개발 중에는 `MCL_HOME`, `MCL_SERVER`, `MCL_PRISM_DIR` 환경변수로 바꿀 수 있다.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use mcl_core::{LoaderKind, RelPath};
use mcl_sync::diag::{self, LogFile};
use mcl_sync::http::UreqHttp;
use mcl_sync::prism::Prism;
use mcl_sync::sync::{self, Prepared};
use mcl_sync::{Remote, Resolution};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

// ───────────────────────── 설정 ─────────────────────────

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    server: Option<String>,
    /// false 면 시작할 때 런처 업데이트를 확인하지 않는다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_update: Option<bool>,
}

fn app_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MCL_HOME") {
        return d.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_path() -> PathBuf {
    app_dir().join("mclauncher.json")
}

fn load_config() -> Config {
    let mut cfg: Config = std::fs::read(config_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if let Ok(s) = std::env::var("MCL_SERVER") {
        cfg.server = Some(s);
    }
    cfg
}

// ───────────────────────── 로그 ─────────────────────────

static LOG: OnceLock<Mutex<LogFile>> = OnceLock::new();

fn log_dir() -> PathBuf {
    app_dir().join("logs")
}

/// 런처 로그 파일(`logs/mclauncher.log`)에 한 줄 남긴다.
fn applog(msg: impl AsRef<str>) {
    if let Some(Ok(mut l)) = LOG.get().map(|l| l.lock()) {
        l.write(msg.as_ref());
    }
}

fn open_in_shell(path: &std::path::Path) -> CmdResult<()> {
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

fn prism() -> Prism {
    let dir = std::env::var_os("MCL_PRISM_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_dir().join("prism"));
    Prism::portable(dir)
}

// ───────────────────────── 상태 ─────────────────────────

/// 다운로드까지 끝나고 충돌 결정을 기다리는 동기화
struct Session {
    pack: String,
    prepared: Prepared,
}

#[derive(Default)]
struct AppState {
    http: UreqHttp,
    session: Mutex<Option<Session>>,
    /// 마지막으로 감지한 크래시 리포트
    last_crash: Mutex<Option<PathBuf>>,
}

impl AppState {
    fn remote(&self) -> Result<Remote<'_>> {
        let server = load_config()
            .server
            .context("배포 서버 주소가 설정되지 않았습니다")?;
        Ok(Remote::new(&server, &self.http))
    }
}

// ───────────────────────── 응답 타입 ─────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    server: Option<String>,
    prism_dir: String,
    prism_found: bool,
    /// 런처 버전
    version: String,
    log_dir: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PackView {
    name: String,
    title: String,
    version: String,
    minecraft: String,
    loader: String,
    installed_version: Option<String>,
}

#[derive(Serialize)]
struct AccountView {
    name: String,
    active: bool,
    /// Microsoft 계정 여부 (오프라인 계정으로는 서버에 접속할 수 없음)
    msa: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressView {
    done: usize,
    total: usize,
    bytes_done: u64,
    bytes_total: u64,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConflictView {
    path: String,
    /// unified diff. 바이너리 파일이면 null
    diff: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncPlanView {
    up_to_date: bool,
    version: String,
    server: Option<String>,
    download: usize,
    download_bytes: u64,
    delete: usize,
    conflicts: Vec<ConflictView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyView {
    written: usize,
    deleted: usize,
    backup_dir: Option<String>,
    released: Vec<String>,
}

fn loader_name(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Neoforge => "NeoForge",
        LoaderKind::Forge => "Forge",
        LoaderKind::Fabric => "Fabric",
        LoaderKind::Quilt => "Quilt",
    }
}

// ───────────────────────── 명령 ─────────────────────────

type CmdResult<T> = std::result::Result<T, String>;

/// 블로킹 작업(HTTP, 파일)을 별도 스레드에서 돌리고 에러를 문자열로 바꾼다.
async fn blocking<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle, &AppState) -> Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app, app.state::<AppState>().inner()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| {
            let msg = format!("{e:#}");
            applog(format!("오류: {msg}"));
            msg
        })
}

#[tauri::command]
fn get_config() -> ConfigView {
    let p = prism();
    ConfigView {
        server: load_config().server,
        prism_dir: p.data_dir.display().to_string(),
        prism_found: p.exe.is_some(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        log_dir: log_dir().display().to_string(),
    }
}

#[tauri::command]
fn set_server(server: String) -> CmdResult<()> {
    let server = server.trim().trim_end_matches('/').to_string();
    if !(server.starts_with("http://") || server.starts_with("https://")) {
        return Err("http:// 또는 https:// 로 시작하는 주소를 입력하세요".into());
    }
    let mut cfg: Config = std::fs::read(config_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    cfg.server = Some(server);
    std::fs::write(config_path(), serde_json::to_vec_pretty(&cfg).unwrap())
        .map_err(|e| format!("설정을 저장할 수 없습니다: {e}"))
}

#[tauri::command]
async fn list_packs(app: AppHandle) -> CmdResult<Vec<PackView>> {
    blocking(app, |_, st| {
        let prism = prism();
        Ok(st
            .remote()?
            .index()?
            .packs
            .into_iter()
            .map(|p| PackView {
                installed_version: prism.instance(&p.name).state().ok().and_then(|s| s.version),
                title: p.title.unwrap_or_else(|| p.name.clone()),
                loader: format!("{} {}", loader_name(p.loader.kind), p.loader.version),
                name: p.name,
                version: p.version,
                minecraft: p.minecraft,
            })
            .collect())
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangelogView {
    version: String,
    published_at: String,
    notes: Option<String>,
    added: Vec<String>,
    removed: Vec<String>,
    changed: Vec<String>,
}

/// 설치된 버전 이후의 변경 로그 (최신순, 최대 20개)
#[tauri::command]
async fn changelog(app: AppHandle, pack: String) -> CmdResult<Vec<ChangelogView>> {
    blocking(app, move |_, st| {
        let remote = st.remote()?;
        let current = remote.manifest(&pack)?.version;
        let installed = prism().instance(&pack).state().ok().and_then(|s| s.version);
        let log = remote.changelog(&pack)?;
        Ok(log
            .since(installed.as_deref(), &current, 20)
            .into_iter()
            .map(|e| ChangelogView {
                version: e.version.clone(),
                published_at: e.published_at.clone(),
                notes: e.notes.clone(),
                added: e.added.clone(),
                removed: e.removed.clone(),
                changed: e.changed.clone(),
            })
            .collect())
    })
    .await
}

#[tauri::command]
fn accounts() -> CmdResult<Vec<AccountView>> {
    Ok(prism()
        .accounts()
        .map_err(|e| format!("{e:#}"))?
        .into_iter()
        .map(|a| AccountView {
            name: a.name,
            active: a.active,
            msa: a.msa,
        })
        .collect())
}

#[tauri::command]
fn open_prism() -> CmdResult<()> {
    prism().open().map(drop).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn open_game_folder(pack: String) -> CmdResult<()> {
    if !mcl_core::is_valid_ident(&pack) {
        return Err("잘못된 팩 이름".into());
    }
    let dir = prism().instance(&pack).game_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open_in_shell(&dir)
}

/// manifest 확인 → 인스턴스 설정 → 계획 → 다운로드. 진행 상황은 `sync-progress` 이벤트로 보낸다.
/// 충돌이 있으면 diff와 함께 돌려주고, `finish_sync` 로 결정을 받는다.
#[tauri::command]
async fn start_sync(app: AppHandle, pack: String) -> CmdResult<SyncPlanView> {
    blocking(app, move |app, st| {
        *st.session.lock().unwrap() = None;
        let remote = st.remote()?;
        let manifest = remote.manifest(&pack)?;
        let prism = prism();
        let inst = prism.instance(&pack);
        if mcl_sync::game::is_running(&inst) {
            anyhow::bail!("게임이 실행 중이에요. 게임을 종료한 뒤 다시 시도하세요.");
        }
        let title = manifest.title.clone().unwrap_or_else(|| pack.clone());
        prism.write_instance(&inst, &manifest, &title)?;

        let prepared = sync::prepare(&inst, manifest)?;
        let summary = prepared.summary();
        applog(format!(
            "동기화 시작: {pack} {} (받기 {}개 {}바이트, 삭제 {}개)",
            prepared.manifest.version, summary.download, summary.download_bytes, summary.delete
        ));
        let mut view = SyncPlanView {
            up_to_date: prepared.is_up_to_date(),
            version: prepared.manifest.version.clone(),
            server: prepared.manifest.server.clone(),
            download: summary.download,
            download_bytes: summary.download_bytes,
            delete: summary.delete,
            conflicts: vec![],
        };
        if !view.up_to_date {
            sync::download(&inst, &remote, &prepared, 6, &|p| {
                let _ = app.emit(
                    "sync-progress",
                    ProgressView {
                        done: p.done,
                        total: p.total,
                        bytes_done: p.bytes_done,
                        bytes_total: p.bytes_total,
                        path: p.path.clone(),
                    },
                );
            })?;
            for e in prepared.conflicts() {
                let local = e.path.to_native(&inst.game_dir());
                view.conflicts.push(ConflictView {
                    path: e.path.to_string(),
                    diff: mcl_sync::diff::unified(&local, &inst.staged(&e.sha256))?,
                });
            }
        }
        *st.session.lock().unwrap() = Some(Session { pack, prepared });
        Ok(view)
    })
    .await
}

/// `resolutions`: 충돌 경로 → "remote" | "local"
#[tauri::command]
async fn finish_sync(
    app: AppHandle,
    pack: String,
    resolutions: HashMap<String, String>,
) -> CmdResult<ApplyView> {
    blocking(app, move |_, st| {
        let session = st
            .session
            .lock()
            .unwrap()
            .take()
            .filter(|s| s.pack == pack)
            .context("진행 중인 동기화가 없습니다. 다시 시도하세요")?;
        let mut res = HashMap::new();
        for (path, choice) in resolutions {
            let r = match choice.as_str() {
                "remote" => Resolution::TakeRemote,
                "local" => Resolution::KeepLocal,
                other => anyhow::bail!("알 수 없는 선택: {other}"),
            };
            res.insert(RelPath::new(path)?, r);
        }
        let report = sync::apply(&prism().instance(&pack), session.prepared, &res)?;
        applog(format!(
            "동기화 완료: {pack} (설치 {}개, 삭제 {}개, 충돌 선택 {}개)",
            report.written,
            report.deleted,
            res.len()
        ));
        Ok(ApplyView {
            written: report.written,
            deleted: report.deleted,
            backup_dir: report.backup_dir.map(|p| p.display().to_string()),
            released: report.released.iter().map(|p| p.to_string()).collect(),
        })
    })
    .await
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CrashView {
    pack: String,
    summary: Option<String>,
}

#[tauri::command]
fn launch(app: AppHandle, pack: String, server: Option<String>) -> CmdResult<()> {
    if !mcl_core::is_valid_ident(&pack) {
        return Err("잘못된 팩 이름".into());
    }
    let prism = prism();
    let inst = prism.instance(&pack);
    if mcl_sync::game::is_running(&inst) {
        return Err("이미 게임이 실행 중이에요.".into());
    }
    let started = SystemTime::now();
    let child = prism.launch(&pack, server.as_deref()).map_err(|e| {
        let msg = format!("{e:#}");
        applog(format!("실행 실패: {msg}"));
        msg
    })?;
    applog(format!(
        "실행: {pack} (접속 서버 {})",
        server.as_deref().unwrap_or("없음")
    ));
    std::thread::spawn(move || watch_game(app, pack, inst, child, started));
    Ok(())
}

/// 게임이 끝날 때까지 기다렸다가, 실행 이후 생긴 크래시 리포트가 있으면 `game-crashed` 이벤트를 보낸다.
fn watch_game(
    app: AppHandle,
    pack: String,
    inst: mcl_sync::Instance,
    mut child: std::process::Child,
    started: SystemTime,
) {
    let t0 = Instant::now();
    let status = child.wait();
    // Prism 이 이미 떠 있었으면 실행 요청만 넘기고 바로 끝난다. 그때는 게임 프로세스를 직접 지켜본다.
    if t0.elapsed() < Duration::from_secs(30) {
        let mut seen = false;
        let wait_start = Instant::now();
        loop {
            let running = mcl_sync::game::is_running(&inst);
            if running {
                seen = true;
            } else if seen || wait_start.elapsed() > Duration::from_secs(90) {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    let code = status.ok().and_then(|s| s.code());
    match diag::find_crash(&inst.game_dir(), started) {
        Some(path) => {
            let summary = diag::crash_summary(&path);
            applog(format!(
                "게임 비정상 종료: {pack} → {} ({})",
                path.display(),
                summary.as_deref().unwrap_or("요약 없음")
            ));
            *app.state::<AppState>().last_crash.lock().unwrap() = Some(path);
            let _ = app.emit("game-crashed", CrashView { pack, summary });
        }
        None => applog(format!("게임 종료: {pack} (Prism 종료 코드 {code:?})")),
    }
}

#[tauri::command]
fn open_crash(app: AppHandle) -> CmdResult<()> {
    let path = app
        .state::<AppState>()
        .last_crash
        .lock()
        .unwrap()
        .clone()
        .ok_or("크래시 리포트가 없어요")?;
    open_in_shell(&path)
}

#[tauri::command]
fn open_logs() -> CmdResult<()> {
    let dir = log_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open_in_shell(&dir)
}

/// 관리자에게 보낼 진단 정보 (계정 이름은 넣지 않는다)
#[tauri::command]
fn diagnostics(app: AppHandle, pack: Option<String>) -> String {
    let cfg = load_config();
    let p = prism();
    let mut out = vec![
        format!(
            "MCLauncher {} ({} {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        format!(
            "시각: {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S %z")
        ),
        format!("서버: {}", cfg.server.as_deref().unwrap_or("(설정 안 됨)")),
        format!(
            "Prism: {} ({})",
            p.data_dir.display(),
            if p.exe.is_some() {
                "있음"
            } else {
                "실행 파일 없음"
            }
        ),
    ];
    match p.accounts() {
        Ok(a) => out.push(format!(
            "계정: {}개 (Microsoft {}개)",
            a.len(),
            a.iter().filter(|x| x.msa).count()
        )),
        Err(e) => out.push(format!("계정: 읽기 실패 ({e:#})")),
    }
    for e in std::fs::read_dir(p.data_dir.join("instances"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let id = e.file_name().to_string_lossy().into_owned();
        if let Ok(st) = p.instance(&id).state() {
            out.push(format!(
                "팩 {id}: 설치 버전 {}",
                st.version.as_deref().unwrap_or("-")
            ));
        }
    }
    if let Some(c) = app.state::<AppState>().last_crash.lock().unwrap().as_ref() {
        out.push(format!(
            "최근 크래시: {} ({})",
            c.display(),
            diag::crash_summary(c).unwrap_or_default()
        ));
    }
    out.push(String::new());
    out.push("--- 런처 로그 (마지막 60줄) ---".into());
    out.push(diag::tail(&log_dir().join("mclauncher.log"), 60).unwrap_or_default());
    if let Some(pack) = pack.filter(|p| mcl_core::is_valid_ident(p)) {
        let latest = p.instance(&pack).game_dir().join("logs").join("latest.log");
        if let Some(t) = diag::tail(&latest, 40) {
            out.push(String::new());
            out.push(format!("--- 게임 로그 {pack} (마지막 40줄) ---"));
            out.push(t);
        }
    }
    out.join("\n")
}

// ───────────────────────── 자동 업데이트 ─────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateView {
    version: String,
    notes: Option<String>,
    size: u64,
}

fn current_exe() -> Result<PathBuf> {
    std::env::current_exe().context("실행 파일 경로를 알 수 없음")
}

/// 서버에 다른 런처가 올라와 있으면 그 정보. 개발 빌드나 `autoUpdate: false` 면 확인하지 않는다.
#[tauri::command]
async fn check_update(app: AppHandle) -> CmdResult<Option<UpdateView>> {
    if cfg!(debug_assertions) || load_config().auto_update == Some(false) {
        return Ok(None);
    }
    blocking(app, |_, st| {
        let Ok(remote) = st.remote() else {
            return Ok(None);
        };
        Ok(
            mcl_sync::update::check(&remote, &current_exe()?)?.map(|r| UpdateView {
                version: r.version,
                notes: r.notes,
                size: r.size,
            }),
        )
    })
    .await
}

/// 새 런처를 받아 교체한 뒤 다시 시작한다.
#[tauri::command]
async fn install_update(app: AppHandle) -> CmdResult<()> {
    blocking(app.clone(), |_, st| {
        let remote = st.remote()?;
        let exe = current_exe()?;
        let release = mcl_sync::update::check(&remote, &exe)?.context("이미 최신 버전입니다")?;
        applog(format!(
            "런처 업데이트: {} → {}",
            env!("CARGO_PKG_VERSION"),
            release.version
        ));
        mcl_sync::update::install(&remote, &release, &exe)
    })
    .await?;
    app.restart()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|_| {
            let _ = LOG.set(Mutex::new(LogFile::open(&log_dir())));
            applog(format!(
                "시작: MCLauncher {} ({})",
                env!("CARGO_PKG_VERSION"),
                std::env::current_exe()
                    .map(|e| e.display().to_string())
                    .unwrap_or_default()
            ));
            if let Ok(exe) = std::env::current_exe() {
                mcl_sync::update::cleanup(&exe);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            set_server,
            list_packs,
            accounts,
            open_prism,
            open_game_folder,
            start_sync,
            finish_sync,
            launch,
            check_update,
            install_update,
            changelog,
            open_crash,
            open_logs,
            diagnostics
        ])
        .run(tauri::generate_context!())
        .expect("MCLauncher 실행 실패");
}
