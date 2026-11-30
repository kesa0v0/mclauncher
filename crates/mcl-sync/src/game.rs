//! 게임 실행 여부 감지.
//!
//! Windows에서는 실행 중인 게임이 mod jar를 잡고 있어 교체가 실패한다.
//! 동기화 전에 이 인스턴스로 실행된 Java 프로세스가 있는지 확인한다.
//! Prism은 게임 폴더를 작업 디렉터리로 쓰고, 명령줄에 인스턴스 경로(natives 등)를 넣는다.

use std::path::Path;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::sync::Instance;

/// 이 인스턴스로 실행 중인 게임이 있는지. 프로세스 정보를 읽을 수 없으면 false.
pub fn is_running(inst: &Instance) -> bool {
    let Ok(mut sys) = System::new() else {
        return false;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );
    sys.processes().values().any(|p| {
        let name = p
            .exe()
            .and_then(|e| e.file_name())
            .unwrap_or(p.name())
            .to_string_lossy()
            .into_owned();
        let cmd: Vec<String> = p
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        matches(&name, &cmd, p.cwd(), &inst.dir)
    })
}

fn norm(s: &str) -> String {
    let s = s.replace('\\', "/").trim_end_matches('/').to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

fn matches(exe_name: &str, cmd: &[String], cwd: Option<&Path>, inst_dir: &Path) -> bool {
    if !exe_name.to_lowercase().starts_with("java") {
        return false;
    }
    let inst = norm(&inst_dir.to_string_lossy());
    let inside = |s: &str| {
        let s = norm(s);
        s == inst || s.contains(&format!("{inst}/"))
    };
    cwd.is_some_and(|c| inside(&c.to_string_lossy())) || cmd.iter().any(|a| inside(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_instance_java() {
        let inst = Path::new("/data/prism/instances/main");
        let cmd = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(matches(
            "javaw.exe",
            &cmd(&[
                "-Djava.library.path=/data/prism/instances/main/natives",
                "-Xmx8G"
            ]),
            None,
            inst
        ));
        assert!(matches(
            "java",
            &[],
            Some(Path::new("/data/prism/instances/main/minecraft")),
            inst
        ));
        // 다른 인스턴스, java 아닌 프로세스는 무시
        assert!(!matches(
            "java",
            &cmd(&["/data/prism/instances/main2/natives"]),
            None,
            inst
        ));
        assert!(!matches(
            "explorer.exe",
            &[],
            Some(Path::new("/data/prism/instances/main/minecraft")),
            inst
        ));
    }

    /// detects_real_process 가 띄우는 보조 프로세스: 잠시 살아 있기만 한다.
    #[test]
    #[ignore]
    fn sleep_helper() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    #[test]
    fn detects_real_process() {
        let dir = tempfile::tempdir().unwrap();
        let inst = Instance::new(dir.path().join("instances/main"));
        assert!(!is_running(&inst));
        // 시스템 바이너리(sleep 등)는 환경마다 동작이 달라서, 이 테스트 바이너리 자신을
        // java 라는 이름으로 복사해 sleep_helper 만 실행시킨다.
        let fake_java = dir
            .path()
            .join(if cfg!(windows) { "java.exe" } else { "java" });
        std::fs::copy(std::env::current_exe().unwrap(), &fake_java).unwrap();
        // Prism처럼 게임 폴더를 작업 디렉터리로 실행
        std::fs::create_dir_all(inst.game_dir()).unwrap();
        let mut child = std::process::Command::new(&fake_java)
            .args(["--ignored", "--exact", "game::tests::sleep_helper"])
            .current_dir(inst.game_dir())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut running = false;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if is_running(&inst) {
                running = true;
                break;
            }
        }
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(running);
    }
}
