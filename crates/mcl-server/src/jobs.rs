//! 백그라운드 작업(publish, gc). 한 번에 하나만 실행하고, 로그는 화면에서 폴링해 본다.

use std::sync::{Arc, Mutex};

use serde::Serialize;

const KEEP_JOBS: usize = 30;
const MAX_LOG_LINES: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    /// "publish" | "gc"
    pub kind: String,
    pub pack: Option<String>,
    pub user: String,
    pub status: JobStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub log: Vec<String>,
    /// 성공 시 결과 (작업 종류별 JSON)
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Jobs {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    list: Vec<Arc<Mutex<Job>>>,
}

/// 실행 중인 작업에 로그를 남기는 핸들
#[derive(Clone)]
pub struct JobHandle(Arc<Mutex<Job>>);

impl JobHandle {
    pub fn log(&self, line: &str) {
        let mut j = self.0.lock().unwrap();
        if j.log.len() < MAX_LOG_LINES {
            j.log.push(line.to_string());
        }
    }

    pub fn finish(&self, result: anyhow::Result<serde_json::Value>) {
        let mut j = self.0.lock().unwrap();
        j.finished_at = Some(now());
        match result {
            Ok(v) => {
                j.status = JobStatus::Succeeded;
                j.result = Some(v);
            }
            Err(e) => {
                j.status = JobStatus::Failed;
                j.error = Some(format!("{e:#}"));
            }
        }
    }

    pub fn id(&self) -> u64 {
        self.0.lock().unwrap().id
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Jobs {
    /// 새 작업을 시작한다. 이미 실행 중인 작업이 있으면 None.
    pub fn start(&self, kind: &str, pack: Option<&str>, user: &str) -> Option<JobHandle> {
        let mut inner = self.inner.lock().unwrap();
        if inner
            .list
            .iter()
            .any(|j| j.lock().unwrap().status == JobStatus::Running)
        {
            return None;
        }
        inner.next_id += 1;
        let job = Arc::new(Mutex::new(Job {
            id: inner.next_id,
            kind: kind.to_string(),
            pack: pack.map(String::from),
            user: user.to_string(),
            status: JobStatus::Running,
            started_at: now(),
            finished_at: None,
            log: vec![],
            result: None,
            error: None,
        }));
        inner.list.push(job.clone());
        let excess = inner.list.len().saturating_sub(KEEP_JOBS);
        inner.list.drain(..excess);
        Some(JobHandle(job))
    }

    pub fn get(&self, id: u64) -> Option<Job> {
        let inner = self.inner.lock().unwrap();
        inner
            .list
            .iter()
            .map(|j| j.lock().unwrap().clone())
            .find(|j| j.id == id)
    }

    /// 최근 작업 (최신순, 로그 제외)
    pub fn list(&self) -> Vec<Job> {
        let inner = self.inner.lock().unwrap();
        inner
            .list
            .iter()
            .rev()
            .map(|j| {
                let mut j = j.lock().unwrap().clone();
                j.log.clear();
                j
            })
            .collect()
    }
}
