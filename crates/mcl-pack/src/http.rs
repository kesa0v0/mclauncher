//! HTTP 추상화. 테스트에서는 가짜 구현으로 바꿔 끼운다.

use std::io::Read;

use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;

pub trait Fetcher {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Box<dyn Read>>;
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &serde_json::Value,
    ) -> Result<Box<dyn Read>>;
}

pub fn get_json<T: DeserializeOwned>(
    f: &dyn Fetcher,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<T> {
    let r = f.get(url, headers)?;
    serde_json::from_reader(r).with_context(|| format!("응답 파싱 실패: {url}"))
}

pub fn post_json<T: DeserializeOwned>(
    f: &dyn Fetcher,
    url: &str,
    headers: &[(&str, &str)],
    body: &serde_json::Value,
) -> Result<T> {
    let r = f.post_json(url, headers, body)?;
    serde_json::from_reader(r).with_context(|| format!("응답 파싱 실패: {url}"))
}

pub struct HttpFetcher(ureq::Agent);

impl HttpFetcher {
    pub fn new() -> Self {
        HttpFetcher(
            ureq::AgentBuilder::new()
                .user_agent(concat!("mclauncher-pack/", env!("CARGO_PKG_VERSION")))
                .try_proxy_from_env(true)
                .build(),
        )
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

fn finish(res: Result<ureq::Response, ureq::Error>) -> Result<Box<dyn Read>> {
    match res {
        Ok(r) => Ok(Box::new(r.into_reader())),
        Err(ureq::Error::Status(code, r)) => {
            let mut body = r.into_string().unwrap_or_default();
            body.truncate(300);
            bail!("HTTP {code}: {body}")
        }
        Err(e) => Err(e.into()),
    }
}

impl Fetcher for HttpFetcher {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Box<dyn Read>> {
        let mut req = self.0.get(url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        finish(req.call())
    }

    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &serde_json::Value,
    ) -> Result<Box<dyn Read>> {
        let mut req = self.0.post(url).set("Content-Type", "application/json");
        for (k, v) in headers {
            req = req.set(k, v);
        }
        finish(req.send_string(&body.to_string()))
    }
}
