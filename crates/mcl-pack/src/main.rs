use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mcl_pack::http::HttpFetcher;
use mcl_pack::publish::{self, Outcome, PublishArgs};

#[derive(Parser)]
#[command(name = "mcl-pack", version, about = "MCLauncher 모드팩 배포 도구")]
struct Cli {
    /// 배포 디렉토리 (웹 서버가 정적으로 서빙하는 폴더)
    #[arg(
        long,
        short,
        env = "MCL_PUBLIC_DIR",
        global = true,
        default_value = "public"
    )]
    out: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// pack.toml을 빌드해 새 버전으로 배포
    Publish {
        /// pack.toml 경로
        config: PathBuf,
        /// 버전 이름 (기본: 현재 UTC 시각)
        #[arg(long)]
        version: Option<String>,
        /// 내용이 바뀌지 않았어도 새 버전으로 배포
        #[arg(long)]
        force: bool,
        /// CurseForge API 키 (curseforge 레이어에 필요)
        #[arg(long, env = "MCL_CURSEFORGE_KEY", hide_env_values = true)]
        curseforge_key: Option<String>,
    },
    /// 배포된 버전 목록
    Versions { pack: String },
    /// 지정한 버전을 현재 버전(latest)으로 되돌림
    Rollback { pack: String, version: String },
    /// 쓰지 않는 파일과 오래된 버전 정리
    Gc {
        /// 팩마다 최근 N개 버전만 남김 (현재 버전은 항상 남김). 생략하면 버전은 지우지 않음
        #[arg(long)]
        keep_versions: Option<usize>,
        /// 실제로 지우지 않고 무엇이 지워질지만 출력
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Publish {
            config,
            version,
            force,
            curseforge_key,
        } => {
            let args = PublishArgs {
                config,
                out: cli.out,
                version,
                force,
                curseforge_key,
                log: Default::default(),
            };
            match publish::publish(&args, &HttpFetcher::new())? {
                Outcome::Unchanged { current } => {
                    println!("변경 사항 없음 (현재 버전 {current}). 강제로 배포하려면 --force");
                }
                Outcome::Published { manifest: m, diff } => {
                    println!(
                        "배포 완료: {} {} (MC {}, {:?} {}) 파일 {}개",
                        m.pack,
                        m.version,
                        m.minecraft,
                        m.loader.kind,
                        m.loader.version,
                        m.files.len()
                    );
                    for (sign, list) in [
                        ("+", &diff.added),
                        ("~", &diff.changed),
                        ("-", &diff.removed),
                    ] {
                        for p in list {
                            println!("  {sign} {p}");
                        }
                    }
                }
            }
        }
        Cmd::Versions { pack } => {
            for (v, current) in publish::versions(&cli.out, &pack)? {
                println!("{} {v}", if current { "*" } else { " " });
            }
        }
        Cmd::Gc {
            keep_versions,
            dry_run,
        } => {
            let r = mcl_pack::gc::gc(
                &cli.out,
                &mcl_pack::gc::GcOptions {
                    keep_versions,
                    dry_run,
                },
            )?;
            let verb = if dry_run { "지울 예정" } else { "삭제" };
            for v in &r.removed_versions {
                println!("  버전 {verb}: {v}");
            }
            println!(
                "오브젝트 {}개 {verb} ({:.1} MB), {}개 유지",
                r.removed_objects,
                r.freed_bytes as f64 / 1e6,
                r.kept_objects
            );
        }
        Cmd::Rollback { pack, version } => {
            let m = publish::rollback(&cli.out, &pack, &version)?;
            println!("{} 의 현재 버전을 {} 로 변경", m.pack, m.version);
        }
    }
    Ok(())
}
