//! mcl-sync CLI. UI 없이 동기화와 실행을 해보기 위한 도구.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};
use mcl_sync::http::UreqHttp;
use mcl_sync::prism::Prism;
use mcl_sync::{diff, sync, Remote, Resolution};

#[derive(Parser)]
#[command(name = "mcl-sync", version, about = "MCLauncher 동기화 도구")]
struct Cli {
    /// 배포 서버 URL
    #[arg(long, env = "MCL_SERVER", global = true)]
    server: Option<String>,
    /// 포터블 Prism Launcher 폴더 (prismlauncher.exe 가 있는 곳)
    #[arg(long, env = "MCL_PRISM_DIR", global = true, default_value = "prism")]
    prism: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 서버에 있는 팩 목록
    Packs,
    /// 팩을 동기화
    Sync {
        pack: String,
        /// 충돌 처리 방식
        #[arg(long, value_enum, default_value = "ask")]
        on_conflict: OnConflict,
    },
    /// 동기화 후 실행
    Play {
        pack: String,
        /// 실행 후 바로 접속할 서버 주소
        #[arg(long)]
        join: Option<String>,
        #[arg(long, value_enum, default_value = "ask")]
        on_conflict: OnConflict,
    },
    /// Prism에 로그인된 계정
    Accounts,
    /// Prism 창 열기 (로그인용)
    Open,
}

#[derive(Clone, Copy, ValueEnum)]
enum OnConflict {
    Ask,
    Remote,
    Local,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let prism = Prism::portable(&cli.prism);
    let http = UreqHttp::new();
    let server = || -> Result<Remote> {
        match &cli.server {
            Some(s) => Ok(Remote::new(s, &http)),
            None => bail!("--server 또는 MCL_SERVER 를 지정하세요"),
        }
    };

    match cli.cmd {
        Cmd::Packs => {
            for p in server()?.index()?.packs {
                println!(
                    "{}\t{}\tMC {} / {:?} {}",
                    p.name, p.version, p.minecraft, p.loader.kind, p.loader.version
                );
            }
        }
        Cmd::Sync { pack, on_conflict } => run_sync(&prism, &server()?, &pack, on_conflict)?,
        Cmd::Play {
            pack,
            join,
            on_conflict,
        } => {
            if !prism.logged_in()? {
                println!("Prism에 로그인된 계정이 없습니다. `mcl-sync open` 으로 로그인하세요.");
            }
            let remote = server()?;
            run_sync(&prism, &remote, &pack, on_conflict)?;
            let join = join.or(remote.manifest(&pack)?.server);
            prism.launch(&pack, join.as_deref())?;
            println!("실행했습니다.");
        }
        Cmd::Accounts => {
            for a in prism.accounts()? {
                println!("{}{}", a.name, if a.active { " (사용 중)" } else { "" });
            }
        }
        Cmd::Open => {
            prism.open()?;
        }
    }
    Ok(())
}

fn run_sync(prism: &Prism, remote: &Remote, pack: &str, on_conflict: OnConflict) -> Result<()> {
    let manifest = remote.manifest(pack)?;
    println!(
        "{} {} (MC {}, {:?} {})",
        manifest.pack,
        manifest.version,
        manifest.minecraft,
        manifest.loader.kind,
        manifest.loader.version
    );
    let inst = prism.instance(pack);
    if mcl_sync::game::is_running(&inst) {
        bail!("게임이 실행 중입니다. 종료한 뒤 다시 시도하세요.");
    }
    let title = manifest.title.clone().unwrap_or_else(|| pack.to_string());
    prism.write_instance(&inst, &manifest, &title)?;

    let prepared = sync::prepare(&inst, manifest)?;
    if prepared.is_up_to_date() {
        println!("최신 상태입니다.");
        return Ok(());
    }
    let s = prepared.summary();
    println!(
        "받기 {}개 ({:.1} MB), 삭제 {}개, 충돌 {}개",
        s.download,
        s.download_bytes as f64 / 1e6,
        s.delete,
        s.conflicts
    );

    sync::download(&inst, remote, &prepared, 6, &|p| {
        eprint!("\r[{}/{}] {:<60}", p.done, p.total, truncate(&p.path, 60));
    })?;
    eprintln!();

    let mut resolutions = HashMap::new();
    for e in prepared.conflicts() {
        let r = match on_conflict {
            OnConflict::Remote => Resolution::TakeRemote,
            OnConflict::Local => Resolution::KeepLocal,
            OnConflict::Ask => {
                let local = e.path.to_native(&inst.game_dir());
                match diff::unified(&local, &inst.staged(&e.sha256))? {
                    Some(d) => println!("\n{}\n{d}", e.path),
                    None => println!("\n{} (바이너리 파일)", e.path),
                }
                ask(&format!("{} : 서버 버전으로 바꿀까요? [y/N] ", e.path))?
            }
        };
        resolutions.insert(e.path.clone(), r);
    }

    let report = sync::apply(&inst, prepared, &resolutions)?;
    println!("완료: {}개 설치, {}개 삭제", report.written, report.deleted);
    if let Some(b) = report.backup_dir {
        println!("수정된 파일을 백업했습니다: {}", b.display());
    }
    for r in report.released {
        println!("서버에서 빠졌지만 수정된 파일이라 남겨둠: {r}");
    }
    Ok(())
}

fn ask(prompt: &str) -> Result<Resolution> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(if line.trim().eq_ignore_ascii_case("y") {
        Resolution::TakeRemote
    } else {
        Resolution::KeepLocal
    })
}

fn truncate(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        s.to_string()
    } else {
        format!("…{}", s.chars().skip(count - n + 1).collect::<String>())
    }
}
