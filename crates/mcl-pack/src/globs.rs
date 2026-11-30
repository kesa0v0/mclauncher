//! pack.toml의 glob 규칙.
//!
//! - `*` 는 '/'를 넘지 않고, `**` 는 넘는다.
//! - `config/` 처럼 '/'로 끝나면 그 폴더 아래 전부(`config/**`)를 뜻한다.
//! - Windows 기준이라 대소문자를 구분하지 않는다.

use anyhow::{Context, Result};
use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};

use crate::config::RulePolicy;

pub(crate) fn glob(pattern: &str) -> Result<Glob> {
    let p = if pattern.ends_with('/') {
        format!("{pattern}**")
    } else {
        pattern.to_string()
    };
    GlobBuilder::new(&p)
        .literal_separator(true)
        .case_insensitive(true)
        .build()
        .with_context(|| format!("잘못된 glob: {pattern:?}"))
}

pub fn set(patterns: &[String]) -> Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        b.add(glob(p)?);
    }
    Ok(b.build()?)
}

pub struct PolicyRules(Vec<(GlobMatcher, RulePolicy)>);

impl PolicyRules {
    pub fn new<'a>(rules: impl IntoIterator<Item = (&'a String, &'a RulePolicy)>) -> Result<Self> {
        rules
            .into_iter()
            .map(|(p, pol)| Ok((glob(p)?.compile_matcher(), *pol)))
            .collect::<Result<_>>()
            .map(PolicyRules)
    }

    /// 마지막으로 매칭된 규칙. 없으면 overwrite.
    pub fn resolve(&self, path: &str) -> RulePolicy {
        self.0
            .iter()
            .rev()
            .find(|(m, _)| m.is_match(path))
            .map(|(_, p)| *p)
            .unwrap_or(RulePolicy::Overwrite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantics() {
        let s = set(&["mods/*.jar".into(), "config/".into()]).unwrap();
        assert!(s.is_match("mods/a.jar"));
        assert!(s.is_match("MODS/A.JAR"));
        assert!(!s.is_match("mods/sub/a.jar"));
        assert!(s.is_match("config/a/b/c.toml"));
        assert!(!s.is_match("configs/a"));
    }

    #[test]
    fn last_rule_wins() {
        let rules: Vec<(String, RulePolicy)> = vec![
            ("config/".into(), RulePolicy::Ask),
            ("config/fixed.toml".into(), RulePolicy::Overwrite),
        ];
        let r = PolicyRules::new(rules.iter().map(|(a, b)| (a, b))).unwrap();
        assert_eq!(r.resolve("config/x.toml"), RulePolicy::Ask);
        assert_eq!(r.resolve("config/fixed.toml"), RulePolicy::Overwrite);
        assert_eq!(r.resolve("mods/a.jar"), RulePolicy::Overwrite);
    }
}
