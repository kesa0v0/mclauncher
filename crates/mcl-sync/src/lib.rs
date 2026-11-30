//! MCLauncher 클라이언트 동기화 엔진.
//!
//! 흐름:
//! 1. [`Remote::manifest`] 로 서버의 최신 manifest를 받는다.
//! 2. [`prism::Prism::write_instance`] 로 Prism 인스턴스(MC/로더 버전)를 맞춘다.
//! 3. [`sync::prepare`] 로 로컬을 스캔하고 3-way 계획을 세운다.
//! 4. [`sync::download`] 로 필요한 파일을 임시 폴더에 받아 검증한다.
//!    (충돌 파일도 여기서 받으므로 UI가 diff를 보여줄 수 있다)
//! 5. [`sync::apply`] 로 백업 후 적용하고 상태를 저장한다.
//! 6. [`prism::Prism::launch`] 로 실행한다.

pub mod diag;
pub mod diff;
pub mod game;
pub mod http;
pub mod ini;
pub mod prism;
pub mod remote;
pub mod scan;
pub mod state;
pub mod sync;
pub mod update;

pub use remote::Remote;
pub use sync::{Instance, Prepared, Progress, Resolution};

pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().expect("parent");
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("mcl-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
