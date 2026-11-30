//! 문제 해결용: 런처 로그 파일, 크래시 리포트 찾기, 로그 끝부분 읽기.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// 이 크기를 넘으면 시작할 때 `mclauncher.1.log` 로 넘기고 새로 쓴다.
const ROTATE_BYTES: u64 = 1024 * 1024;

/// 런처 로그 (`<dir>/mclauncher.log`). 쓰기 실패는 무시한다 (로그 때문에 런처가 멈추면 안 됨).
pub struct LogFile {
    path: PathBuf,
    file: Option<File>,
}

impl LogFile {
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("mclauncher.log");
        let _ = fs::create_dir_all(dir);
        if fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_BYTES) {
            let _ = fs::rename(&path, dir.join("mclauncher.1.log"));
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        LogFile { path, file }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&mut self, msg: &str) {
        let Some(f) = &mut self.file else { return };
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        for (i, line) in msg.lines().enumerate() {
            let _ = if i == 0 {
                writeln!(f, "{ts} {line}")
            } else {
                writeln!(f, "                    {line}")
            };
        }
        let _ = f.flush();
    }
}

/// 파일의 마지막 `lines` 줄. 큰 파일도 끝부분 256KB 만 읽는다.
pub fn tail(path: &Path, lines: usize) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let all: Vec<&str> = text.lines().collect();
    Some(all[all.len().saturating_sub(lines)..].join("\n"))
}

/// `since` 이후에 생긴 가장 최근 크래시 기록:
/// 마인크래프트 `crash-reports/*.txt` 또는 JVM `hs_err_pid*.log`.
pub fn find_crash(game_dir: &Path, since: SystemTime) -> Option<PathBuf> {
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut scan = |dir: &Path, pred: &dyn Fn(&str) -> bool| {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !pred(&name) {
                continue;
            }
            if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                if t >= since {
                    candidates.push((t, e.path()));
                }
            }
        }
    };
    scan(&game_dir.join("crash-reports"), &|n| n.ends_with(".txt"));
    scan(game_dir, &|n| {
        n.starts_with("hs_err_pid") && n.ends_with(".log")
    });
    candidates
        .into_iter()
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// 크래시 리포트의 한 줄 요약 (마인크래프트 리포트의 `Description:` 줄, 없으면 첫 줄)
pub fn crash_summary(path: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(64 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("Description: "))
        .or_else(|| {
            text.lines()
                .map(|l| l.trim_start_matches(['#', ' ']).trim())
                .find(|l| !l.is_empty() && !l.starts_with("---"))
        })?;
    Some(line.trim().chars().take(200).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn log_rotation_and_tail() {
        let tmp = tempfile::tempdir().unwrap();
        let mut log = LogFile::open(tmp.path());
        log.write("첫 줄\n둘째 줄");
        log.write("셋째");
        drop(log);
        let t = tail(&tmp.path().join("mclauncher.log"), 2).unwrap();
        assert!(t.lines().next().unwrap().contains("둘째 줄"));
        assert!(t.ends_with("셋째"));

        fs::write(
            tmp.path().join("mclauncher.log"),
            vec![b'x'; 2 * 1024 * 1024],
        )
        .unwrap();
        let mut log = LogFile::open(tmp.path());
        log.write("새 파일");
        assert!(tmp.path().join("mclauncher.1.log").is_file());
        assert!(fs::metadata(log.path()).unwrap().len() < 100);
    }

    #[test]
    fn finds_newest_crash() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path();
        let before = SystemTime::now() - Duration::from_secs(5);
        fs::create_dir_all(game.join("crash-reports")).unwrap();
        assert!(find_crash(game, before).is_none());

        let report = game.join("crash-reports/crash-2026-11-30_12.00.00-client.txt");
        fs::write(
            &report,
            "---- Minecraft Crash Report ----\n// Oops\n\nTime: x\nDescription: Rendering overlay\n",
        )
        .unwrap();
        assert_eq!(find_crash(game, before), Some(report.clone()));
        assert_eq!(crash_summary(&report).as_deref(), Some("Rendering overlay"));
        // 실행 이후에 생긴 것만
        assert!(find_crash(game, SystemTime::now() + Duration::from_secs(60)).is_none());

        let jvm = game.join("hs_err_pid1234.log");
        fs::write(&jvm, "#\n# A fatal error has been detected\n").unwrap();
        assert_eq!(
            crash_summary(&jvm).as_deref(),
            Some("A fatal error has been detected")
        );
    }
}
