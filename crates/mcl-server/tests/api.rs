use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use mcl_server::{app, AppState, Config, Jobs};
use serde_json::{json, Value};
use tower::ServiceExt;

const USER: &str = "x-authentik-username";

struct NoNet;
impl mcl_pack::http::Fetcher for NoNet {
    fn get(&self, url: &str, _: &[(&str, &str)]) -> anyhow::Result<Box<dyn Read>> {
        anyhow::bail!("no network: {url}")
    }
    fn post_json(&self, url: &str, _: &[(&str, &str)], _: &Value) -> anyhow::Result<Box<dyn Read>> {
        anyhow::bail!("no network: {url}")
    }
}

fn ui_dir(root: &Path) -> std::path::PathBuf {
    let ui = root.join("ui");
    std::fs::create_dir_all(ui.join("assets")).unwrap();
    std::fs::write(ui.join("index.html"), "<html>admin</html>").unwrap();
    std::fs::write(ui.join("assets/app.js"), "js").unwrap();
    ui
}

fn setup(root: &Path) -> Router {
    let state = Arc::new(AppState {
        cfg: Config {
            public_dir: root.join("public"),
            packs_dir: root.join("packs"),
            ui_dir: Some(ui_dir(root)),
            curseforge_key: None,
            admin_user_header: Some(USER.into()),
        },
        jobs: Jobs::default(),
        fetcher: Arc::new(NoNet),
    });
    app(state)
}

struct Resp {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Body>,
    admin: bool,
    csrf: bool,
) -> Resp {
    let mut req = Request::builder().method(method).uri(uri);
    if admin {
        req = req.header(USER, "alice");
    }
    if csrf {
        req = req.header("x-mcl-request", "1");
    }
    let req = req
        .header("content-type", "application/json")
        .body(body.unwrap_or_else(Body::empty))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Resp {
        status,
        headers,
        body,
    }
}

async fn admin_get(app: &Router, uri: &str) -> Resp {
    send(app, "GET", uri, None, true, false).await
}

async fn admin_post(app: &Router, method: &str, uri: &str, body: Value) -> Resp {
    send(
        app,
        method,
        uri,
        Some(Body::from(body.to_string())),
        true,
        true,
    )
    .await
}

async fn wait_job(app: &Router, id: u64) -> Value {
    for _ in 0..200 {
        let j = admin_get(app, &format!("/admin/api/jobs/{id}"))
            .await
            .json();
        if j["status"] != "running" {
            return j;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("작업이 끝나지 않음");
}

#[tokio::test]
async fn auth_and_csrf() {
    let tmp = tempfile::tempdir().unwrap();
    let app = setup(tmp.path());

    // 공개 영역은 인증 불필요
    assert_eq!(
        send(&app, "GET", "/", None, false, false).await.status,
        StatusCode::OK
    );
    // 관리자 영역: 사용자 헤더 없으면 401
    assert_eq!(
        send(&app, "GET", "/admin/api/me", None, false, false)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let me = admin_get(&app, "/admin/api/me").await;
    assert_eq!(me.json()["user"], "alice");
    // 변경 요청에 CSRF 헤더가 없으면 403
    let r = send(
        &app,
        "POST",
        "/admin/api/packs",
        Some(Body::from(r#"{"name":"main"}"#)),
        true,
        false,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // /admin → admin/ (상대 경로 리다이렉트)
    let r = send(&app, "GET", "/admin", None, false, false).await;
    assert_eq!(r.headers["location"], "admin/");
    // 관리자 화면: /admin/, 정적 파일, 화면 내부 경로(index.html로), 인증 필요
    for (uri, body) in [
        ("/admin/", "<html>admin</html>"),
        ("/admin/assets/app.js", "js"),
        ("/admin/some/route", "<html>admin</html>"),
    ] {
        let r = admin_get(&app, uri).await;
        assert_eq!(
            (r.status, String::from_utf8_lossy(&r.body).to_string()),
            (StatusCode::OK, body.to_string()),
            "{uri}"
        );
        assert_eq!(
            send(&app, "GET", uri, None, false, false).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn full_admin_flow() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app = setup(root);

    // 마크 서버 폴더 흉내
    std::fs::create_dir_all(root.join("mc/mods")).unwrap();
    std::fs::write(root.join("mc/mods/server-mod.jar"), "mod").unwrap();

    // 팩 생성 → 템플릿 pack.toml
    let r = admin_post(
        &app,
        "POST",
        "/admin/api/packs",
        json!({ "name": "main", "title": "메인 서버" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.json());
    let cfg = admin_get(&app, "/admin/api/packs/main/config").await.json();
    assert!(cfg["text"]
        .as_str()
        .unwrap()
        .contains("title = \"메인 서버\""));

    // 잘못된 설정은 저장 거부
    let r = admin_post(
        &app,
        "PUT",
        "/admin/api/packs/main/config",
        json!({ "text": "name = \"other\"\n[[layer]]\ndir = \"x\"\n" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json()["error"].as_str().unwrap().contains("폴더 이름"));

    // 없는 경로는 경고와 함께 저장
    let mc = root.join("mc").display().to_string();
    let text = format!(
        "name = \"main\"\ntitle = \"메인 서버\"\nminecraft = \"1.21.1\"\nloader = {{ type = \"neoforge\", version = \"21.1.77\" }}\n\
         [[layer]]\ndir = \"{mc}\"\n[[layer]]\ndir = \"extras\"\n[[layer]]\ndir = \"nope\"\n"
    );
    let r = admin_post(
        &app,
        "PUT",
        "/admin/api/packs/main/config",
        json!({ "text": text }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.json());
    assert_eq!(r.json()["warnings"].as_array().unwrap().len(), 1);
    // 경고대로면 publish 가 실패하니 다시 고친다
    let text = text.replace("[[layer]]\ndir = \"nope\"\n", "");
    admin_post(
        &app,
        "PUT",
        "/admin/api/packs/main/config",
        json!({ "text": text }),
    )
    .await;

    // 파일 업로드 (extras)
    let r = send(
        &app,
        "PUT",
        "/admin/api/packs/main/files/extras/mods/client.jar",
        Some(Body::from("client")),
        true,
        true,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.json());
    let list = admin_get(&app, "/admin/api/packs/main/files?path=extras/mods")
        .await
        .json();
    assert_eq!(list[0]["name"], "client.jar");
    assert_eq!(list[0]["size"], 6);
    // 경로 탈출과 pack.toml 덮어쓰기 거부
    for bad in [
        "/admin/api/packs/main/files/..%2F..%2Fetc%2Fx",
        "/admin/api/packs/main/files/pack.toml",
    ] {
        let r = send(&app, "PUT", bad, Some(Body::from("x")), true, true).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(
        admin_get(&app, "/admin/api/packs/main/files?path=../")
            .await
            .status,
        StatusCode::BAD_REQUEST
    );

    // publish 작업
    let id = admin_post(
        &app,
        "POST",
        "/admin/api/packs/main/publish",
        json!({ "version": "v1" }),
    )
    .await
    .json()["id"]
        .as_u64()
        .unwrap();
    let job = wait_job(&app, id).await;
    assert_eq!(job["status"], "succeeded", "{job}");
    assert_eq!(job["user"], "alice");
    assert_eq!(
        job["result"]["added"],
        json!(["mods/client.jar", "mods/server-mod.jar"])
    );
    assert!(job["log"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l.as_str().unwrap().contains("배포 완료")));

    // 같은 내용 → unchanged
    let id = admin_post(&app, "POST", "/admin/api/packs/main/publish", json!({}))
        .await
        .json()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(wait_job(&app, id).await["result"]["status"], "unchanged");

    // 변경 → v2, 버전 목록과 diff
    std::fs::write(root.join("mc/mods/server-mod.jar"), "mod v2").unwrap();
    let id = admin_post(
        &app,
        "POST",
        "/admin/api/packs/main/publish",
        json!({ "version": "v2", "notes": "서버 모드 업데이트" }),
    )
    .await
    .json()["id"]
        .as_u64()
        .unwrap();
    wait_job(&app, id).await;
    let log: Value = serde_json::from_slice(
        &std::fs::read(root.join("public/packs/main/changelog.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(log["entries"][0]["notes"], "서버 모드 업데이트");
    assert_eq!(log["entries"][0]["changed"], json!(["mods/server-mod.jar"]));
    // 메모 수정
    let r = admin_post(
        &app,
        "PUT",
        "/admin/api/packs/main/versions/v1/notes",
        json!({ "notes": "첫 배포" }),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.json());
    let detail = admin_get(&app, "/admin/api/packs/main").await.json();
    assert_eq!(detail["current"], "v2");
    assert_eq!(detail["title"], "메인 서버");
    let versions = detail["versionList"].as_array().unwrap();
    assert_eq!(versions.len(), 2);
    let v2 = versions.iter().find(|v| v["version"] == "v2").unwrap();
    assert_eq!(v2["notes"], "서버 모드 업데이트");
    let v1 = versions.iter().find(|v| v["version"] == "v1").unwrap();
    assert_eq!(
        (v1["notes"].as_str(), v1["inChangelog"].as_bool()),
        (Some("첫 배포"), Some(true))
    );
    assert_eq!(
        (v2["changed"].as_u64(), v2["current"].as_bool()),
        (Some(1), Some(true))
    );
    let d = admin_get(&app, "/admin/api/packs/main/versions/v2/diff")
        .await
        .json();
    assert_eq!(d["diff"]["changed"], json!(["mods/server-mod.jar"]));

    // 공개 영역: 클라이언트가 받는 파일과 캐시 헤더
    let latest = send(&app, "GET", "/packs/main/latest.json", None, false, false).await;
    assert_eq!(latest.status, StatusCode::OK);
    assert_eq!(latest.headers["cache-control"], "no-cache");
    let sha = latest.json()["files"][1]["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let obj = send(
        &app,
        "GET",
        &format!("/objects/{}/{sha}", &sha[..2]),
        None,
        false,
        false,
    )
    .await;
    assert_eq!(obj.body, b"mod v2");
    assert!(obj.headers["cache-control"]
        .to_str()
        .unwrap()
        .contains("immutable"));
    // 내부 캐시 폴더는 서빙하지 않음
    assert_eq!(
        send(
            &app,
            "GET",
            "/.mcl-pack/remote-cache.json",
            None,
            false,
            false
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // 롤백
    let r = admin_post(
        &app,
        "POST",
        "/admin/api/packs/main/rollback",
        json!({ "version": "v1" }),
    )
    .await;
    assert_eq!(r.json()["version"], "v1");
    assert_eq!(
        admin_get(&app, "/admin/api/packs").await.json()[0]["current"],
        "v1"
    );

    // 정리 (gc)
    let id = admin_post(&app, "POST", "/admin/api/gc", json!({ "keepVersions": 1 }))
        .await
        .json()["id"]
        .as_u64()
        .unwrap();
    let job = wait_job(&app, id).await;
    assert_eq!(job["status"], "succeeded", "{job}");
    assert_eq!(
        admin_get(&app, "/admin/api/jobs")
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // 파일 삭제
    let r = send(
        &app,
        "DELETE",
        "/admin/api/packs/main/files/extras/mods/client.jar",
        None,
        true,
        true,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!root.join("packs/main/extras/mods/client.jar").exists());
}

#[tokio::test]
async fn launcher_upload_and_serve() {
    let tmp = tempfile::tempdir().unwrap();
    let app = setup(tmp.path());

    assert_eq!(
        admin_get(&app, "/admin/api/launcher").await.json(),
        Value::Null
    );
    let r = send(
        &app,
        "PUT",
        "/admin/api/launcher?version=0.2.0&notes=%EC%88%98%EC%A0%95",
        Some(Body::from("MZ launcher")),
        true,
        false,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "CSRF 헤더 필요");

    let r = send(
        &app,
        "PUT",
        "/admin/api/launcher?version=0.2.0&notes=%EC%88%98%EC%A0%95",
        Some(Body::from("MZ launcher")),
        true,
        true,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.json());
    let sha = r.json()["sha256"].as_str().unwrap().to_string();

    let r = send(&app, "GET", "/launcher/latest.json", None, false, false).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers["cache-control"], "no-cache");
    let rel: mcl_core::LauncherRelease = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(
        (rel.version.as_str(), rel.notes.as_deref()),
        ("0.2.0", Some("수정"))
    );
    assert_eq!(rel.sha256, sha);

    let obj = format!("/{}", mcl_core::object_rel_path(&sha));
    let r = send(&app, "GET", &obj, None, false, false).await;
    assert_eq!(r.body, b"MZ launcher");

    // exe 가 아니면 거부, 임시 파일은 남지 않음
    let r = send(
        &app,
        "PUT",
        "/admin/api/launcher?version=0.3.0",
        Some(Body::from("PK zip")),
        true,
        true,
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path().join("public/.mcl-pack"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("launcher-upload")
        })
        .collect();
    assert!(leftovers.is_empty());
}
