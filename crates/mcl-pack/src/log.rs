//! publish 진행 로그. CLI는 stderr로, 서버는 작업 로그 버퍼로 보낸다.

use std::fmt;
use std::sync::Arc;

#[derive(Clone)]
pub struct Logger(Arc<dyn Fn(&str) + Send + Sync>);

impl Logger {
    pub fn new(f: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Logger(Arc::new(f))
    }

    pub fn log(&self, msg: impl AsRef<str>) {
        (self.0)(msg.as_ref())
    }
}

impl Default for Logger {
    fn default() -> Self {
        Logger::new(|m| eprintln!("{m}"))
    }
}

impl fmt::Debug for Logger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Logger")
    }
}
