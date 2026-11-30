//! 3-way 동기화 계획.
//!
//! - **base**: 지난 동기화 때 본 서버 버전 (클라이언트가 저장해 둔 상태)
//! - **local**: 지금 디스크에 있는 파일
//! - **remote**: 새 manifest
//!
//! 셋을 비교해 무엇을 받고, 지우고, 유저에게 물을지 결정한다.
//! 디스크/네트워크와 무관한 순수 함수라서 테스트가 쉽다.
//!
//! base에는 "유저가 최종적으로 어떤 걸 골랐는지"가 아니라 "마지막으로 본 서버 버전"을
//! 기록한다. 그래서 충돌을 어느 쪽으로 해결하든 다음 base는 같고,
//! 유저가 로컬 수정을 유지하기로 했다면 서버가 다시 바뀌기 전까지는 묻지 않는다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::manifest::{FileEntry, Manifest, Policy};
use crate::relpath::RelPath;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledFile {
    pub sha256: String,
    pub policy: Policy,
}

/// 클라이언트가 저장해 두는 base 상태.
pub type InstalledState = BTreeMap<RelPath, InstalledFile>;

/// 경로 → 로컬 파일 sha256. remote ∪ base에 있는 경로 중 디스크에 존재하는 것만.
pub type LocalState = BTreeMap<RelPath, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// 서버 파일로 쓴다. `overwrites_local_edit`이면 유저가 고친 파일을 덮어쓰는 것이므로
    /// 적용 전에 백업해야 한다.
    Download {
        entry: FileEntry,
        overwrites_local_edit: bool,
    },
    /// 로컬 파일 삭제. `local_edit`이면 백업 필요.
    Delete { path: RelPath, local_edit: bool },
    /// 유저에게 물어본다: 서버 버전으로 바꿀지, 로컬을 유지할지.
    Conflict { entry: FileEntry },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// 서버에서 빠졌지만 유저가 수정했거나 `once`라서 남겨두는 파일 (추적 중단).
    pub released: Vec<RelPath>,
    /// 모든 액션 적용 후 저장할 base 상태.
    pub next_base: InstalledState,
}

impl Plan {
    pub fn is_noop(&self) -> bool {
        self.actions.is_empty()
    }
}

pub fn plan(remote: &Manifest, base: &InstalledState, local: &LocalState) -> Plan {
    let mut out = Plan::default();

    for e in &remote.files {
        let l = local.get(&e.path).map(String::as_str);
        let b = base.get(&e.path).map(|f| f.sha256.as_str());
        let r = e.sha256.as_str();

        let action = match e.policy {
            Policy::Overwrite => match l {
                Some(l) if l == r => None,
                _ => Some(Action::Download {
                    entry: e.clone(),
                    overwrites_local_edit: l.is_some() && l != b,
                }),
            },
            Policy::Once => {
                // 이미 있거나, 예전에 설치했는데 유저가 지웠으면 그대로 둔다.
                if l.is_some() || b.is_some() {
                    None
                } else {
                    Some(download(e))
                }
            }
            Policy::Ask => match (l, b) {
                (None, _) => Some(download(e)),
                (Some(l), _) if l == r => None,
                // 유저가 손대지 않은 파일: 조용히 갱신
                (Some(l), Some(b)) if l == b => Some(download(e)),
                // 서버는 그대로이고 유저만 고침: 유지
                (Some(_), Some(b)) if b == r => None,
                // 처음 보는 로컬 파일이거나 양쪽 다 바뀜
                _ => Some(Action::Conflict { entry: e.clone() }),
            },
        };
        out.actions.extend(action);
        out.next_base.insert(
            e.path.clone(),
            InstalledFile {
                sha256: e.sha256.clone(),
                policy: e.policy,
            },
        );
    }

    let remote_keys: std::collections::HashSet<_> = remote.files.iter().map(|f| &f.path).collect();
    for (path, installed) in base {
        if remote_keys.contains(path) {
            continue;
        }
        let Some(l) = local.get(path) else { continue };
        let edited = *l != installed.sha256;
        match installed.policy {
            Policy::Overwrite => out.actions.push(Action::Delete {
                path: path.clone(),
                local_edit: edited,
            }),
            Policy::Ask if !edited => out.actions.push(Action::Delete {
                path: path.clone(),
                local_edit: false,
            }),
            Policy::Ask | Policy::Once => out.released.push(path.clone()),
        }
    }

    out
}

fn download(e: &FileEntry) -> Action {
    Action::Download {
        entry: e.clone(),
        overwrites_local_edit: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Loader, LoaderKind, SCHEMA_VERSION};

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }
    fn p(s: &str) -> RelPath {
        RelPath::new(s).unwrap()
    }
    fn remote(files: &[(&str, char, Policy)]) -> Manifest {
        Manifest {
            schema: SCHEMA_VERSION,
            pack: "main".into(),
            version: "v".into(),
            published_at: String::new(),
            minecraft: "1.21.1".into(),
            title: None,
            server: None,
            instance: Default::default(),
            loader: Loader {
                kind: LoaderKind::Neoforge,
                version: "x".into(),
            },
            files: files
                .iter()
                .map(|(path, c, pol)| FileEntry {
                    path: p(path),
                    sha256: h(*c),
                    size: 0,
                    policy: *pol,
                    urls: vec![],
                })
                .collect(),
        }
    }
    fn base(files: &[(&str, char, Policy)]) -> InstalledState {
        files
            .iter()
            .map(|(path, c, pol)| {
                (
                    p(path),
                    InstalledFile {
                        sha256: h(*c),
                        policy: *pol,
                    },
                )
            })
            .collect()
    }
    fn local(files: &[(&str, char)]) -> LocalState {
        files.iter().map(|(path, c)| (p(path), h(*c))).collect()
    }
    fn kinds(plan: &Plan) -> Vec<(String, &'static str)> {
        plan.actions
            .iter()
            .map(|a| match a {
                Action::Download {
                    entry,
                    overwrites_local_edit: false,
                } => (entry.path.to_string(), "download"),
                Action::Download {
                    entry,
                    overwrites_local_edit: true,
                } => (entry.path.to_string(), "download!"),
                Action::Delete {
                    path,
                    local_edit: false,
                } => (path.to_string(), "delete"),
                Action::Delete {
                    path,
                    local_edit: true,
                } => (path.to_string(), "delete!"),
                Action::Conflict { entry } => (entry.path.to_string(), "conflict"),
            })
            .collect()
    }
    use Policy::*;

    #[test]
    fn fresh_install_downloads_everything() {
        let r = remote(&[
            ("mods/a.jar", 'a', Overwrite),
            ("config/c.toml", 'c', Ask),
            ("options.txt", 'o', Once),
        ]);
        let pl = plan(&r, &base(&[]), &local(&[]));
        assert_eq!(pl.actions.len(), 3);
        assert_eq!(pl.next_base.len(), 3);
    }

    #[test]
    fn up_to_date_is_noop() {
        let r = remote(&[("mods/a.jar", 'a', Overwrite)]);
        let pl = plan(
            &r,
            &base(&[("mods/a.jar", 'a', Overwrite)]),
            &local(&[("mods/a.jar", 'a')]),
        );
        assert!(pl.is_noop());
    }

    #[test]
    fn mod_update_renamed_file() {
        let r = remote(&[("mods/sodium-1.1.jar", 'n', Overwrite)]);
        let b = base(&[("mods/sodium-1.0.jar", 'o', Overwrite)]);
        let l = local(&[("mods/sodium-1.0.jar", 'o'), ("mods/user-added.jar", 'u')]);
        let pl = plan(&r, &b, &l);
        assert_eq!(
            kinds(&pl),
            vec![
                ("mods/sodium-1.1.jar".into(), "download"),
                ("mods/sodium-1.0.jar".into(), "delete")
            ]
        );
        // 유저가 직접 넣은 모드는 base에 없으므로 건드리지 않는다.
        assert!(!pl.next_base.contains_key(&p("mods/user-added.jar")));
    }

    #[test]
    fn overwrite_replaces_tampered_file() {
        let r = remote(&[("mods/a.jar", 'a', Overwrite)]);
        let pl = plan(
            &r,
            &base(&[("mods/a.jar", 'a', Overwrite)]),
            &local(&[("mods/a.jar", 'x')]),
        );
        assert_eq!(kinds(&pl), vec![("mods/a.jar".into(), "download!")]);
    }

    #[test]
    fn ask_unmodified_updates_silently() {
        let r = remote(&[("config/c.toml", '2', Ask)]);
        let pl = plan(
            &r,
            &base(&[("config/c.toml", '1', Ask)]),
            &local(&[("config/c.toml", '1')]),
        );
        assert_eq!(kinds(&pl), vec![("config/c.toml".into(), "download")]);
    }

    #[test]
    fn ask_user_edit_with_unchanged_server_is_kept() {
        let r = remote(&[("config/c.toml", '1', Ask)]);
        let pl = plan(
            &r,
            &base(&[("config/c.toml", '1', Ask)]),
            &local(&[("config/c.toml", 'u')]),
        );
        assert!(pl.is_noop());
    }

    #[test]
    fn ask_both_changed_conflicts() {
        let r = remote(&[("config/c.toml", '2', Ask)]);
        let pl = plan(
            &r,
            &base(&[("config/c.toml", '1', Ask)]),
            &local(&[("config/c.toml", 'u')]),
        );
        assert_eq!(kinds(&pl), vec![("config/c.toml".into(), "conflict")]);
        // 어느 쪽을 고르든 base는 서버 버전으로 기록된다.
        assert_eq!(pl.next_base[&p("config/c.toml")].sha256, h('2'));
    }

    #[test]
    fn ask_preexisting_local_file_conflicts() {
        let r = remote(&[("config/c.toml", '2', Ask)]);
        let pl = plan(&r, &base(&[]), &local(&[("config/c.toml", 'u')]));
        assert_eq!(kinds(&pl), vec![("config/c.toml".into(), "conflict")]);
    }

    #[test]
    fn once_respects_existing_and_deleted() {
        let r = remote(&[("options.txt", '2', Once), ("servers.dat", 's', Once)]);
        let b = base(&[("servers.dat", 's', Once)]);
        let l = local(&[("options.txt", 'u')]);
        // options.txt 는 이미 있음, servers.dat 는 유저가 지웠음 → 둘 다 손대지 않음
        assert!(plan(&r, &b, &l).is_noop());
    }

    #[test]
    fn removed_upstream() {
        let r = remote(&[]);
        let b = base(&[
            ("mods/a.jar", 'a', Overwrite),
            ("config/clean.toml", 'c', Ask),
            ("config/edited.toml", 'e', Ask),
            ("options.txt", 'o', Once),
            ("mods/gone.jar", 'g', Overwrite),
        ]);
        let l = local(&[
            ("mods/a.jar", 'a'),
            ("config/clean.toml", 'c'),
            ("config/edited.toml", 'X'),
            ("options.txt", 'o'),
        ]);
        let pl = plan(&r, &b, &l);
        assert_eq!(
            kinds(&pl),
            vec![
                ("config/clean.toml".into(), "delete"),
                ("mods/a.jar".into(), "delete")
            ]
        );
        assert_eq!(pl.released, vec![p("config/edited.toml"), p("options.txt")]);
        assert!(pl.next_base.is_empty());
    }
}
