//! 내용 주소 오브젝트 저장소 (`public/objects/ab/<sha256>`).
//!
//! 외부 파일(Modrinth 등)도 publish 때 한 번 받아 sha256을 계산하고 저장해 둔다.
//! 그래서 manifest의 모든 파일은 같은 해시(sha256)로 검증할 수 있고,
//! 외부 CDN이 죽어도 클라이언트는 우리 서버에서 받을 수 있다.
//! 이미 받은 외부 파일은 캐시(sha512/sha1 → sha256)로 다시 받지 않는다.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use mcl_core::{object_rel_path, Digest};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest as _, Sha256, Sha512};

use crate::http::Fetcher;
use crate::layers::{RemoteFile, Source};
use crate::log::Logger;

fn cache_path(root: &Path) -> PathBuf {
    root.join(".mcl-pack").join("remote-cache.json")
}

/// gc 후: 지운 오브젝트를 가리키는 캐시 항목을 뺀다.
pub(crate) fn prune_cache(root: &Path, keep: &std::collections::HashSet<String>) -> Result<()> {
    let path = cache_path(root);
    let Ok(b) = fs::read(&path) else {
        return Ok(());
    };
    let mut cache: HashMap<String, Cached> = serde_json::from_slice(&b).unwrap_or_default();
    cache.retain(|_, c| keep.contains(&c.sha256));
    crate::publish::write_json(&path, &cache)
}

#[derive(Serialize, Deserialize, Clone)]
struct Cached {
    sha256: String,
    size: u64,
}

pub struct Store<'a> {
    root: PathBuf,
    cache_path: PathBuf,
    cache: HashMap<String, Cached>,
    pub fetcher: &'a dyn Fetcher,
    pub log: Logger,
    pub downloaded: usize,
}

impl<'a> Store<'a> {
    pub fn open(root: &Path, fetcher: &'a dyn Fetcher, log: Logger) -> Result<Self> {
        let cache_path = cache_path(root);
        let cache = match fs::read(&cache_path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => HashMap::new(),
        };
        fs::create_dir_all(root.join("objects"))?;
        Ok(Store {
            root: root.to_path_buf(),
            cache_path,
            cache,
            fetcher,
            log,
            downloaded: 0,
        })
    }

    pub fn put(&mut self, src: &Source) -> Result<Digest> {
        match src {
            Source::Local(p) => self.put_reader(
                File::open(p).with_context(|| format!("{}", p.display()))?,
                None,
            ),
            Source::ZipEntry { archive, name } => {
                let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
                let entry = zip.by_name(name)?;
                self.put_reader(entry, None)
            }
            Source::Remote(rf) => self.put_remote(rf),
            Source::Unavailable { .. } => bail!("자동으로 받을 수 없는 파일"),
        }
    }

    fn cache_key(rf: &RemoteFile) -> Option<String> {
        rf.sha512
            .as_ref()
            .map(|h| format!("sha512:{}", h.to_lowercase()))
            .or_else(|| {
                rf.sha1
                    .as_ref()
                    .map(|h| format!("sha1:{}", h.to_lowercase()))
            })
    }

    fn put_remote(&mut self, rf: &RemoteFile) -> Result<Digest> {
        let key = Self::cache_key(rf);
        if let Some(c) = key.as_ref().and_then(|k| self.cache.get(k)) {
            if self.root.join(object_rel_path(&c.sha256)).is_file() {
                return Ok(Digest {
                    sha256: c.sha256.clone(),
                    size: c.size,
                });
            }
        }
        let mut errors = Vec::new();
        for url in &rf.urls {
            self.log.log(format!("  다운로드: {url}"));
            let result = self
                .fetcher
                .get(url, &[])
                .and_then(|r| self.put_reader(r, Some(rf)));
            match result {
                Ok(d) => {
                    self.downloaded += 1;
                    if let Some(k) = key {
                        self.cache.insert(
                            k,
                            Cached {
                                sha256: d.sha256.clone(),
                                size: d.size,
                            },
                        );
                    }
                    return Ok(d);
                }
                Err(e) => errors.push(format!("{url}: {e:#}")),
            }
        }
        Err(anyhow!(
            "모든 URL에서 다운로드 실패:\n  {}",
            errors.join("\n  ")
        ))
    }

    /// 임시 파일에 쓰면서 해시를 계산하고, 검증이 끝나면 오브젝트 경로로 옮긴다.
    fn put_reader(&self, mut r: impl Read, expect: Option<&RemoteFile>) -> Result<Digest> {
        let objects = self.root.join("objects");
        let mut tmp = tempfile::NamedTempFile::new_in(&objects)?;
        let (mut s256, mut s1, mut s512) = (Sha256::new(), Sha1::new(), Sha512::new());
        let mut size = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let chunk = &buf[..n];
            s256.update(chunk);
            if expect.is_some() {
                s1.update(chunk);
                s512.update(chunk);
            }
            tmp.write_all(chunk)?;
            size += n as u64;
        }
        if let Some(rf) = expect {
            if rf.size.is_some_and(|s| s != size) {
                bail!("크기 불일치 (예상 {:?}, 실제 {size})", rf.size);
            }
            if rf
                .sha1
                .as_ref()
                .is_some_and(|h| !h.eq_ignore_ascii_case(&hex::encode(s1.finalize())))
            {
                bail!("sha1 불일치");
            }
            if rf
                .sha512
                .as_ref()
                .is_some_and(|h| !h.eq_ignore_ascii_case(&hex::encode(s512.finalize())))
            {
                bail!("sha512 불일치");
            }
        }
        let sha256 = hex::encode(s256.finalize());
        let dest = self.root.join(object_rel_path(&sha256));
        if !dest.exists() {
            fs::create_dir_all(dest.parent().unwrap())?;
            tmp.persist(&dest)?;
        }
        Ok(Digest { sha256, size })
    }

    /// 모드팩 파일 자체(.mrpack / CurseForge zip)를 받아 오브젝트로 저장하고 그 경로를 돌려준다.
    pub fn fetch_archive(&mut self, rf: &RemoteFile) -> Result<PathBuf> {
        let d = self.put_remote(rf)?;
        Ok(self.root.join(object_rel_path(&d.sha256)))
    }

    pub fn save_cache(&self) -> Result<()> {
        crate::publish::write_json(&self.cache_path, &self.cache)
    }
}
