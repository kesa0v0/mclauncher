//! 팩 변경 로그 (`packs/<pack>/changelog.json`). publish 할 때마다 한 항목씩 쌓인다 (최신순).
//!
//! 클라이언트는 설치된 버전 이후의 항목만 골라 "업데이트하면 바뀌는 것"으로 보여준다.

use serde::{Deserialize, Serialize};

/// 보관할 최대 항목 수
pub const CHANGELOG_LIMIT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogEntry {
    pub version: String,
    pub published_at: String,
    /// 관리자가 적은 메모
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub added: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
    #[serde(default)]
    pub changed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changelog {
    /// 최신순
    pub entries: Vec<ChangelogEntry>,
}

impl Changelog {
    pub fn push(&mut self, e: ChangelogEntry) {
        self.entries.retain(|x| x.version != e.version);
        self.entries.insert(0, e);
        self.entries.truncate(CHANGELOG_LIMIT);
    }

    /// `installed` 이후부터 `current` 까지의 항목 (최신순).
    ///
    /// - `current` 가 목록에 없으면 (변경 로그 기능 이전 버전) 빈 목록
    /// - `installed` 가 없거나 목록에 없으면 `current` 부터 끝까지 (최대 `max` 개)
    /// - 되돌리기로 `current` 가 `installed` 보다 오래된 경우도 빈 목록
    pub fn since(
        &self,
        installed: Option<&str>,
        current: &str,
        max: usize,
    ) -> Vec<&ChangelogEntry> {
        let Some(start) = self.entries.iter().position(|e| e.version == current) else {
            return vec![];
        };
        let end = installed
            .and_then(|v| self.entries.iter().position(|e| e.version == v))
            .unwrap_or(self.entries.len());
        if end <= start {
            return vec![];
        }
        self.entries[start..end].iter().take(max).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(v: &str) -> ChangelogEntry {
        ChangelogEntry {
            version: v.into(),
            published_at: String::new(),
            notes: None,
            added: vec![],
            removed: vec![],
            changed: vec![],
        }
    }

    #[test]
    fn since() {
        let mut c = Changelog::default();
        for v in ["v1", "v2", "v3", "v4"] {
            c.push(e(v));
        }
        let names =
            |x: Vec<&ChangelogEntry>| x.iter().map(|e| e.version.clone()).collect::<Vec<_>>();
        assert_eq!(names(c.since(Some("v2"), "v4", 10)), ["v4", "v3"]);
        assert_eq!(names(c.since(Some("v4"), "v4", 10)), Vec::<String>::new());
        assert_eq!(names(c.since(None, "v4", 2)), ["v4", "v3"]);
        assert_eq!(names(c.since(Some("old"), "v3", 10)), ["v3", "v2", "v1"]);
        // 되돌리기: 현재 v2, 설치 v4
        assert!(c.since(Some("v4"), "v2", 10).is_empty());
        assert!(c.since(Some("v1"), "unknown", 10).is_empty());

        // 같은 버전을 다시 넣으면 맨 앞으로
        c.push(e("v2"));
        assert_eq!(c.entries[0].version, "v2");
        assert_eq!(c.entries.len(), 4);
    }
}
