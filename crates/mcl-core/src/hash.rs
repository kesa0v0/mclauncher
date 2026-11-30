//! SHA-256 해시와 오브젝트 저장소 경로 규칙.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest as _, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    /// 소문자 hex
    pub sha256: String,
    pub size: u64,
}

pub fn hash_reader<R: Read>(mut r: R) -> io::Result<Digest> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok(Digest {
        sha256: hex::encode(hasher.finalize()),
        size,
    })
}

pub fn hash_file(path: &Path) -> io::Result<Digest> {
    hash_reader(File::open(path)?)
}

/// 공개 디렉토리 기준 오브젝트 경로: `objects/ab/abcdef...`
pub fn object_rel_path(sha256: &str) -> String {
    format!("objects/{}/{}", &sha256[..2], sha256)
}

pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_known_value() {
        let d = hash_reader(&b"abc"[..]).unwrap();
        assert_eq!(
            d.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(d.size, 3);
        assert!(is_sha256_hex(&d.sha256));
        assert_eq!(&object_rel_path(&d.sha256)[..11], "objects/ba/");
    }
}
