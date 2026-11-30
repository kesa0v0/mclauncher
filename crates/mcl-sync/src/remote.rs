//! 배포 서버(정적 디렉토리) 접근.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use mcl_core::{
    object_rel_path, Changelog, FileEntry, LauncherRelease, Manifest, PackIndex, LAUNCHER_LATEST,
};
use sha2::{Digest, Sha256};

use crate::http::{get_json, Http, HttpStatus};

pub struct Remote<'a> {
    base: String,
    http: &'a dyn Http,
}

impl<'a> Remote<'a> {
    /// `base`: 배포 디렉토리의 URL (예: `https://mc.example.com/mcl`)
    pub fn new(base: &str, http: &'a dyn Http) -> Self {
        Remote {
            base: base.trim_end_matches('/').to_string(),
            http,
        }
    }

    pub fn index(&self) -> Result<PackIndex> {
        get_json(self.http, &format!("{}/packs/index.json", self.base))
            .context("팩 목록을 가져올 수 없음")
    }

    pub fn manifest(&self, pack: &str) -> Result<Manifest> {
        if !mcl_core::is_valid_ident(pack) {
            bail!("잘못된 팩 이름: {pack:?}");
        }
        let m: Manifest = get_json(
            self.http,
            &format!("{}/packs/{pack}/latest.json", self.base),
        )
        .with_context(|| format!("{pack} manifest를 가져올 수 없음"))?;
        m.validate()?;
        if m.pack != pack {
            bail!("manifest의 팩 이름이 다름: {}", m.pack);
        }
        Ok(m)
    }

    /// 팩 변경 로그. 변경 로그 기능 이전에 배포한 팩이면 빈 목록.
    pub fn changelog(&self, pack: &str) -> Result<Changelog> {
        if !mcl_core::is_valid_ident(pack) {
            bail!("잘못된 팩 이름: {pack:?}");
        }
        let url = format!("{}/packs/{pack}/changelog.json", self.base);
        match get_json(self.http, &url) {
            Ok(c) => Ok(c),
            Err(e) if e.downcast_ref::<HttpStatus>().is_some_and(|s| s.0 == 404) => {
                Ok(Changelog::default())
            }
            Err(e) => Err(e.context("변경 로그를 가져올 수 없음")),
        }
    }

    /// 배포된 런처 정보. 배포한 적이 없으면 None.
    pub fn launcher(&self) -> Result<Option<LauncherRelease>> {
        let url = format!("{}/{LAUNCHER_LATEST}", self.base);
        let r: LauncherRelease = match get_json(self.http, &url) {
            Ok(r) => r,
            Err(e) if e.downcast_ref::<HttpStatus>().is_some_and(|s| s.0 == 404) => {
                return Ok(None)
            }
            Err(e) => return Err(e.context("런처 업데이트 정보를 가져올 수 없음")),
        };
        r.validate().map_err(|e| anyhow!("잘못된 런처 정보: {e}"))?;
        Ok(Some(r))
    }

    pub fn object_url(&self, sha256: &str) -> String {
        format!("{}/{}", self.base, object_rel_path(sha256))
    }

    /// 외부 URL → 서버 오브젝트 순으로 시도해 `dest`에 받는다. sha256과 크기를 검증한다.
    pub fn download_verified(&self, e: &FileEntry, dest: &Path) -> Result<()> {
        let part = dest.with_extension("part");
        let mut errors = Vec::new();
        let candidates = e.urls.iter().cloned().chain([self.object_url(&e.sha256)]);
        for url in candidates {
            let result = self
                .http
                .get(&url)
                .and_then(|r| write_verified(r, &part, e));
            match result {
                Ok(()) => {
                    fs::rename(&part, dest)?;
                    return Ok(());
                }
                Err(err) => {
                    let _ = fs::remove_file(&part);
                    errors.push(format!("{url}: {err:#}"));
                }
            }
        }
        Err(anyhow!("다운로드 실패:\n  {}", errors.join("\n  ")))
    }
}

fn write_verified(mut r: impl Read, path: &Path, e: &FileEntry) -> Result<()> {
    let mut f = File::create(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        f.write_all(&buf[..n])?;
        size += n as u64;
        if size > e.size {
            bail!("파일이 예상보다 큼");
        }
    }
    f.sync_all()?;
    if size != e.size {
        bail!("크기 불일치 (예상 {}, 실제 {size})", e.size);
    }
    if hex::encode(h.finalize()) != e.sha256 {
        bail!("sha256 불일치");
    }
    Ok(())
}
