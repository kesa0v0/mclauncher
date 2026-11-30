//! 런처 자기 업데이트.
//!
//! 실행 중인 exe 는 Windows 에서 지울 수 없지만 이름은 바꿀 수 있다. 그래서
//! 1. 새 exe 를 `<exe>.new` 로 받아 sha256 을 검증하고
//! 2. 현재 exe 를 `<exe>.old` 로 옮긴 뒤 `.new` 를 원래 이름으로 옮긴다.
//! 3. 새 exe 를 실행하고 지금 프로세스는 끝낸다. `.old` 는 다음 실행 때 [`cleanup`] 이 지운다.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mcl_core::{hash_file, FileEntry, LauncherRelease, Policy, RelPath};

use crate::Remote;

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

/// 서버의 런처가 `exe` 와 다르면 그 정보를 돌려준다.
pub fn check(remote: &Remote, exe: &Path) -> Result<Option<LauncherRelease>> {
    let Some(r) = remote.launcher()? else {
        return Ok(None);
    };
    let mine = hash_file(exe).with_context(|| format!("{} 를 읽을 수 없음", exe.display()))?;
    Ok((mine.sha256 != r.sha256).then_some(r))
}

/// 새 exe 를 받아 `exe` 자리에 넣는다. 끝나면 호출한 쪽이 `exe` 를 다시 실행해야 한다.
pub fn install(remote: &Remote, release: &LauncherRelease, exe: &Path) -> Result<()> {
    let new = sibling(exe, ".new");
    let old = sibling(exe, ".old");
    let entry = FileEntry {
        path: RelPath::new("launcher.exe")?,
        sha256: release.sha256.clone(),
        size: release.size,
        policy: Policy::Overwrite,
        urls: vec![],
    };
    remote
        .download_verified(&entry, &new)
        .context("새 버전을 받지 못함")?;

    let _ = fs::remove_file(&old);
    fs::rename(exe, &old).context("현재 실행 파일을 옮길 수 없음")?;
    if let Err(e) = fs::rename(&new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(e).context("새 실행 파일을 넣을 수 없음");
    }
    Ok(())
}

/// 지난 업데이트가 남긴 파일 정리. 실패해도 무시한다 (예: 이전 프로세스가 아직 안 끝남).
pub fn cleanup(exe: &Path) {
    let _ = fs::remove_file(sibling(exe, ".old"));
    let _ = fs::remove_file(sibling(exe, ".new"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Http, HttpStatus};
    use std::collections::HashMap;
    use std::io::Read;

    struct Fake(HashMap<String, Vec<u8>>);
    impl Http for Fake {
        fn get(&self, url: &str) -> Result<Box<dyn Read>> {
            match self.0.get(url) {
                Some(b) => Ok(Box::new(std::io::Cursor::new(b.clone()))),
                None => Err(HttpStatus(404).into()),
            }
        }
    }

    fn release(bytes: &[u8]) -> LauncherRelease {
        let d = mcl_core::hash_reader(bytes).unwrap();
        LauncherRelease {
            version: "0.2.0".into(),
            sha256: d.sha256,
            size: d.size,
            published_at: "2026-11-30T00:00:00Z".into(),
            notes: None,
        }
    }

    #[test]
    fn check_and_install() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("mclauncher.exe");
        fs::write(&exe, b"old exe").unwrap();

        // 배포한 적 없음
        let none = Fake(HashMap::new());
        assert!(check(&Remote::new("http://s", &none), &exe)
            .unwrap()
            .is_none());

        let new_bytes = b"new exe!";
        let r = release(new_bytes);
        let mut routes = HashMap::new();
        routes.insert(
            "http://s/launcher/latest.json".to_string(),
            serde_json::to_vec(&r).unwrap(),
        );
        routes.insert(
            format!("http://s/{}", mcl_core::object_rel_path(&r.sha256)),
            new_bytes.to_vec(),
        );
        let http = Fake(routes);
        let remote = Remote::new("http://s", &http);

        let found = check(&remote, &exe).unwrap().expect("업데이트 있음");
        install(&remote, &found, &exe).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), new_bytes);
        assert_eq!(fs::read(sibling(&exe, ".old")).unwrap(), b"old exe");
        assert!(
            check(&remote, &exe).unwrap().is_none(),
            "같은 해시면 업데이트 없음"
        );

        cleanup(&exe);
        assert!(!sibling(&exe, ".old").exists());
    }

    #[test]
    fn corrupt_download_keeps_current_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("mclauncher.exe");
        fs::write(&exe, b"old exe").unwrap();
        let r = release(b"expected");
        let mut routes = HashMap::new();
        routes.insert(
            format!("http://s/{}", mcl_core::object_rel_path(&r.sha256)),
            b"tampered".to_vec(),
        );
        let http = Fake(routes);
        assert!(install(&Remote::new("http://s", &http), &r, &exe).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old exe");
        assert!(!sibling(&exe, ".old").exists());
    }
}
