//! 런처 exe 배포: 오브젝트 저장소에 넣고 `launcher/latest.json` 을 갱신한다.

use std::fs;
use std::io::Read;
use std::path::Path;

use anyhow::{bail, Context, Result};
use mcl_core::{hash_file, object_rel_path, LauncherRelease, LAUNCHER_LATEST};

use crate::lock::Lock;
use crate::publish::write_json;

/// 현재 배포된 런처. 없으면 None.
pub fn current(out: &Path) -> Result<Option<LauncherRelease>> {
    match fs::read(out.join(LAUNCHER_LATEST)) {
        Ok(b) => Ok(Some(
            serde_json::from_slice(&b).context("launcher/latest.json 파싱 실패")?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn publish_launcher(
    out: &Path,
    exe: &Path,
    version: &str,
    notes: Option<String>,
) -> Result<LauncherRelease> {
    if !mcl_core::is_valid_ident(version) {
        bail!("버전은 영문/숫자/-/_/. 만 사용할 수 있음: {version:?}");
    }
    let mut magic = [0u8; 2];
    fs::File::open(exe)
        .with_context(|| format!("{} 를 열 수 없음", exe.display()))?
        .read_exact(&mut magic)
        .ok();
    if &magic != b"MZ" {
        bail!("Windows 실행 파일(.exe)이 아님. zip 이 아니라 mclauncher.exe 를 올려야 함");
    }

    let _lock = Lock::acquire(out)?;
    let d = hash_file(exe)?;
    let dest = out.join(object_rel_path(&d.sha256));
    if !dest.is_file() {
        let objects = out.join("objects");
        fs::create_dir_all(&objects)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&objects)?;
        std::io::copy(&mut fs::File::open(exe)?, &mut tmp)?;
        fs::create_dir_all(dest.parent().unwrap())?;
        tmp.persist(&dest)?;
    }
    let notes = notes
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    let release = LauncherRelease {
        version: version.to_string(),
        sha256: d.sha256,
        size: d.size,
        published_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        notes,
    };
    write_json(&out.join(LAUNCHER_LATEST), &release)?;
    Ok(release)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_and_rejects_non_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("public");
        let exe = tmp.path().join("mclauncher.exe");
        fs::write(&exe, b"MZ fake exe").unwrap();
        assert!(current(&out).unwrap().is_none());

        let r = publish_launcher(&out, &exe, "0.2.0", Some("  고침 \n".into())).unwrap();
        assert_eq!(r.size, 11);
        assert_eq!(r.notes.as_deref(), Some("고침"));
        assert_eq!(
            fs::read(out.join(object_rel_path(&r.sha256))).unwrap(),
            b"MZ fake exe"
        );
        assert_eq!(current(&out).unwrap().as_ref(), Some(&r));

        // gc 는 배포 중인 런처를 지우지 않는다
        crate::gc::gc(&out, &Default::default()).unwrap();
        assert!(out.join(object_rel_path(&r.sha256)).is_file());

        let zip = tmp.path().join("x.zip");
        fs::write(&zip, b"PK\x03\x04").unwrap();
        assert!(publish_launcher(&out, &zip, "0.3.0", None).is_err());
        assert!(publish_launcher(&out, &exe, "../x", None).is_err());
    }
}
