//! 동기화: prepare → download → apply.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};
use mcl_core::{hash_file, plan, Action, FileEntry, Manifest, Plan, RelPath};

use crate::remote::Remote;
use crate::scan::{self, CacheEntry};
use crate::state::State;

const KEEP_BACKUPS: usize = 5;

/// Prism 인스턴스 폴더 하나.
///
/// ```text
/// <dir>/
/// ├─ instance.cfg, mmc-pack.json   Prism 설정
/// ├─ minecraft/                    게임 폴더 (동기화 대상)
/// └─ .mcl/
///    ├─ state.json                 동기화 상태
///    ├─ staging/<sha256>           받은 뒤 검증된 파일 (적용 전)
///    └─ backups/<시각>/...          덮어쓰거나 지운 유저 수정 파일
/// ```
#[derive(Debug, Clone)]
pub struct Instance {
    pub dir: PathBuf,
}

impl Instance {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Instance { dir: dir.into() }
    }
    pub fn game_dir(&self) -> PathBuf {
        self.dir.join("minecraft")
    }
    fn mcl_dir(&self) -> PathBuf {
        self.dir.join(".mcl")
    }
    pub fn state_path(&self) -> PathBuf {
        self.mcl_dir().join("state.json")
    }
    pub fn staging_dir(&self) -> PathBuf {
        self.mcl_dir().join("staging")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.mcl_dir().join("backups")
    }
    /// 받아 둔 서버 파일 경로 (diff 표시용)
    pub fn staged(&self, sha256: &str) -> PathBuf {
        self.staging_dir().join(sha256)
    }
    pub fn state(&self) -> Result<State> {
        State::load(&self.state_path())
    }
}

pub struct Prepared {
    pub manifest: Manifest,
    pub plan: Plan,
    state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub download: usize,
    pub download_bytes: u64,
    pub delete: usize,
    pub conflicts: usize,
}

impl Prepared {
    pub fn conflicts(&self) -> Vec<&FileEntry> {
        self.plan
            .actions
            .iter()
            .filter_map(|a| match a {
                Action::Conflict { entry } => Some(entry),
                _ => None,
            })
            .collect()
    }

    /// 받아야 하는 파일 (sha256 기준 중복 제거). 충돌 파일도 diff를 위해 받는다.
    pub fn to_fetch(&self) -> Vec<&FileEntry> {
        let mut seen = HashSet::new();
        self.plan
            .actions
            .iter()
            .filter_map(|a| match a {
                Action::Download { entry, .. } | Action::Conflict { entry } => Some(entry),
                Action::Delete { .. } => None,
            })
            .filter(|e| seen.insert(e.sha256.clone()))
            .collect()
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary {
            download: 0,
            download_bytes: 0,
            delete: 0,
            conflicts: 0,
        };
        for a in &self.plan.actions {
            match a {
                Action::Download { entry, .. } => {
                    s.download += 1;
                    s.download_bytes += entry.size;
                }
                Action::Delete { .. } => s.delete += 1,
                Action::Conflict { .. } => s.conflicts += 1,
            }
        }
        s
    }

    /// 파일 변경도 없고 버전 기록도 최신인지
    pub fn is_up_to_date(&self) -> bool {
        self.plan.is_noop() && self.state.version.as_deref() == Some(&self.manifest.version)
    }
}

pub fn prepare(inst: &Instance, manifest: Manifest) -> Result<Prepared> {
    manifest.validate()?;
    let mut state = inst.state()?;
    if let Some(p) = &state.pack {
        if *p != manifest.pack {
            bail!("이 인스턴스는 다른 팩({p})용임");
        }
    }
    let paths: BTreeSet<&RelPath> = manifest
        .files
        .iter()
        .map(|f| &f.path)
        .chain(state.files.keys())
        .collect();
    let paths: Vec<RelPath> = paths.into_iter().cloned().collect();
    let local = scan::scan(&inst.game_dir(), &paths, &mut state.hash_cache)?;
    let plan = plan(&manifest, &state.files, &local);
    Ok(Prepared {
        manifest,
        plan,
        state,
    })
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// 방금 끝난 파일
    pub path: String,
}

/// 필요한 파일을 staging 폴더에 받는다. 이미 받아 둔(검증된) 파일은 건너뛴다.
pub fn download(
    inst: &Instance,
    remote: &Remote,
    p: &Prepared,
    threads: usize,
    on_progress: &(dyn Fn(&Progress) + Sync),
) -> Result<()> {
    let files = p.to_fetch();
    fs::create_dir_all(inst.staging_dir())?;
    let total = files.len();
    let bytes_total: u64 = files.iter().map(|f| f.size).sum();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let bytes_done = AtomicU64::new(0);
    let errors = Mutex::new(Vec::new());

    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, 16).min(total.max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(e) = files.get(i) else { break };
                match fetch_one(inst, remote, e) {
                    Ok(()) => {
                        let progress = Progress {
                            done: done.fetch_add(1, Ordering::Relaxed) + 1,
                            total,
                            bytes_done: bytes_done.fetch_add(e.size, Ordering::Relaxed) + e.size,
                            bytes_total,
                            path: e.path.to_string(),
                        };
                        on_progress(&progress);
                    }
                    Err(err) => errors.lock().unwrap().push(format!("{}: {err:#}", e.path)),
                }
            });
        }
    });

    let errors = errors.into_inner().unwrap();
    if !errors.is_empty() {
        bail!(
            "{}개 파일을 받지 못함:\n{}",
            errors.len(),
            errors.join("\n")
        );
    }
    Ok(())
}

fn fetch_one(inst: &Instance, remote: &Remote, e: &FileEntry) -> Result<()> {
    let dest = inst.staged(&e.sha256);
    if dest.is_file()
        && hash_file(&dest)
            .map(|d| d.sha256 == e.sha256)
            .unwrap_or(false)
    {
        return Ok(());
    }
    remote.download_verified(e, &dest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// 서버 버전으로 바꾼다 (로컬은 백업)
    TakeRemote,
    /// 로컬 파일을 유지한다
    KeepLocal,
}

#[derive(Debug, Default)]
pub struct ApplyReport {
    pub written: usize,
    pub deleted: usize,
    /// 유저 파일을 백업했다면 그 폴더
    pub backup_dir: Option<PathBuf>,
    /// 서버에서 빠졌지만 유저 수정 등으로 남겨둔 파일
    pub released: Vec<RelPath>,
}

/// 계획을 적용한다. 모든 충돌에 대한 결정이 `resolutions`에 있어야 한다.
pub fn apply(
    inst: &Instance,
    p: Prepared,
    resolutions: &HashMap<RelPath, Resolution>,
) -> Result<ApplyReport> {
    let unresolved: Vec<_> = p
        .conflicts()
        .into_iter()
        .filter(|e| !resolutions.contains_key(&e.path))
        .map(|e| e.path.to_string())
        .collect();
    if !unresolved.is_empty() {
        bail!("결정하지 않은 충돌: {}", unresolved.join(", "));
    }
    for e in p.to_fetch() {
        let keep_local = resolutions.get(&e.path) == Some(&Resolution::KeepLocal);
        if !keep_local && !inst.staged(&e.sha256).is_file() {
            bail!("받지 않은 파일: {} (download 먼저 실행)", e.path);
        }
    }
    let Prepared {
        manifest,
        plan,
        mut state,
    } = p;

    let game = inst.game_dir();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut backup = Backup {
        dir: inst.backups_dir().join(stamp),
        used: false,
    };
    let mut report = ApplyReport {
        released: plan.released.clone(),
        ..Default::default()
    };

    for a in &plan.actions {
        match a {
            Action::Download {
                entry,
                overwrites_local_edit,
            } => {
                if *overwrites_local_edit {
                    backup.save(&game, &entry.path)?;
                }
                place(inst, &game, entry, &mut state)?;
                report.written += 1;
            }
            Action::Conflict { entry } => {
                if resolutions[&entry.path] == Resolution::TakeRemote {
                    backup.save(&game, &entry.path)?;
                    place(inst, &game, entry, &mut state)?;
                    report.written += 1;
                }
            }
            Action::Delete { path, local_edit } => {
                if *local_edit {
                    backup.save(&game, path)?;
                }
                match fs::remove_file(path.to_native(&game)) {
                    Ok(()) => report.deleted += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e).with_context(|| format!("{path} 삭제 실패")),
                }
            }
        }
    }

    state.pack = Some(manifest.pack.clone());
    state.version = Some(manifest.version.clone());
    state.files = plan.next_base;
    let tracked = &state.files;
    state.hash_cache.retain(|k, _| tracked.contains_key(k));
    state.save(&inst.state_path())?;

    let _ = fs::remove_dir_all(inst.staging_dir());
    if backup.used {
        report.backup_dir = Some(backup.dir.clone());
        prune_backups(&inst.backups_dir())?;
    }
    Ok(report)
}

/// staging 파일을 임시 이름으로 복사한 뒤 rename 으로 교체한다.
fn place(inst: &Instance, game: &Path, e: &FileEntry, state: &mut State) -> Result<()> {
    let dst = e.path.to_native(game);
    let parent = dst.parent().unwrap();
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.mcl-tmp",
        dst.file_name().unwrap().to_string_lossy()
    ));
    fs::copy(inst.staged(&e.sha256), &tmp).with_context(|| format!("{} 쓰기 실패", e.path))?;
    fs::rename(&tmp, &dst).with_context(|| {
        format!(
            "{} 교체 실패 (게임이 실행 중이면 종료 후 다시 시도)",
            e.path
        )
    })?;
    let meta = fs::metadata(&dst)?;
    state
        .hash_cache
        .insert(e.path.clone(), CacheEntry::new(&meta, e.sha256.clone()));
    Ok(())
}

struct Backup {
    dir: PathBuf,
    used: bool,
}

impl Backup {
    fn save(&mut self, game: &Path, p: &RelPath) -> Result<()> {
        let src = p.to_native(game);
        if !src.is_file() {
            return Ok(());
        }
        let dst = p.to_native(&self.dir);
        fs::create_dir_all(dst.parent().unwrap())?;
        fs::copy(&src, &dst).with_context(|| format!("{p} 백업 실패"))?;
        self.used = true;
        Ok(())
    }
}

fn prune_backups(dir: &Path) -> Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    let excess = entries.len().saturating_sub(KEEP_BACKUPS);
    for old in &entries[..excess] {
        fs::remove_dir_all(old)?;
    }
    Ok(())
}
