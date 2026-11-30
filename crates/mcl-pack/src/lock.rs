//! 배포 폴더 작업 잠금. publish / rollback / gc 가 동시에 돌면
//! gc 가 방금 쓴 오브젝트를 지우는 등 꼬일 수 있으므로 한 번에 하나만 실행한다.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

pub struct Lock(PathBuf);

impl Lock {
    pub fn acquire(out: &Path) -> Result<Lock> {
        let dir = out.join(".mcl-pack");
        fs::create_dir_all(&dir)?;
        let path = dir.join("lock");
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                let _ = writeln!(f, "{}", std::process::id());
                Ok(Lock(path))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => bail!(
                "다른 작업(publish/rollback/gc)이 진행 중입니다.\n\
                 진행 중인 작업이 없는데도 이 메시지가 나오면 잠금 파일을 지우세요: {}",
                path.display()
            ),
            Err(e) => Err(e.into()),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
