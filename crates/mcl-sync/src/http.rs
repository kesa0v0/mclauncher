//! HTTP 추상화. 다운로드를 여러 스레드에서 하므로 Sync 여야 한다.

use std::io::Read;

use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;

pub trait Http: Sync {
    fn get(&self, url: &str) -> Result<Box<dyn Read>>;
}

pub fn get_json<T: DeserializeOwned>(h: &dyn Http, url: &str) -> Result<T> {
    serde_json::from_reader(h.get(url)?).with_context(|| format!("응답 파싱 실패: {url}"))
}

pub struct UreqHttp(ureq::Agent);

impl UreqHttp {
    pub fn new() -> Self {
        UreqHttp(
            ureq::AgentBuilder::new()
                .user_agent(concat!("mclauncher/", env!("CARGO_PKG_VERSION")))
                .timeout_connect(std::time::Duration::from_secs(10))
                .timeout_read(std::time::Duration::from_secs(60))
                .build(),
        )
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str) -> Result<Box<dyn Read>> {
        match self.0.get(url).call() {
            Ok(r) => Ok(Box::new(r.into_reader())),
            Err(ureq::Error::Status(code, _)) => bail!("HTTP {code}"),
            Err(e) => Err(e.into()),
        }
    }
}
