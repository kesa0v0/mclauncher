import { useCallback, useEffect, useState } from "react";
import { api, errorText, formatBytes, isMock, primaryAccount, type Account, type ApplyResult, type Choice, type ConfigView, type Pack, type Progress, type ChangelogEntry, type CrashInfo, type SyncPlan, type UpdateInfo } from "./api";
import { Changelog } from "./components/Changelog";
import { ConflictDialog } from "./components/ConflictDialog";
import { LoginDialog } from "./components/LoginDialog";
import { SettingsDialog } from "./components/SettingsDialog";

type Phase =
  | { kind: "idle" }
  | { kind: "syncing"; progress: Progress | null }
  | { kind: "conflicts"; plan: SyncPlan }
  | { kind: "applying" };

export default function App() {
  const [config, setConfig] = useState<ConfigView | null>(null);
  const [packs, setPacks] = useState<Pack[] | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const [launchAfter, setLaunchAfter] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [showLogin, setShowLogin] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [updating, setUpdating] = useState(false);
  const [changes, setChanges] = useState<ChangelogEntry[]>([]);
  const [crash, setCrash] = useState<CrashInfo | null>(null);

  const account = primaryAccount(accounts);
  const pack = packs?.find((p) => p.name === selected) ?? null;
  const busy = phase.kind !== "idle";
  const hasUpdate = !!pack?.installedVersion && pack.installedVersion !== pack.version;

  // 업데이트가 있는 팩이면 설치된 버전 이후의 변경 로그를 보여준다
  useEffect(() => {
    setChanges([]);
    if (!pack || !hasUpdate) return;
    let alive = true;
    api
      .changelog(pack.name)
      .then((c) => alive && setChanges(c))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [pack?.name, pack?.version, pack?.installedVersion, hasUpdate]);

  const refreshAccounts = useCallback(async () => {
    try {
      setAccounts(await api.accounts());
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  const refreshPacks = useCallback(async () => {
    try {
      const cfg = await api.getConfig();
      setConfig(cfg);
      if (!cfg.server) {
        setShowSettings(true);
        return;
      }
      const list = await api.listPacks();
      setPacks(list);
      setSelected((cur) => (cur && list.some((p) => p.name === cur) ? cur : list[0]?.name ?? null));
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  useEffect(() => {
    refreshPacks();
    refreshAccounts();
    // 업데이트 확인 실패는 런처 사용에 지장이 없으므로 조용히 넘어간다
    api.checkUpdate().then(setUpdate).catch(() => {});
  }, [refreshPacks, refreshAccounts]);

  useEffect(() => {
    let off: (() => void) | null = null;
    let dead = false;
    api.onCrash((c) => setCrash(c)).then((f) => (dead ? f() : (off = f)));
    return () => {
      dead = true;
      off?.();
    };
  }, []);

  async function copyDiagnostics(packName: string) {
    try {
      await navigator.clipboard.writeText(await api.diagnostics(packName));
      setNotice("진단 정보를 복사했어요. 서버 관리자에게 붙여 넣어 보내 주세요.");
    } catch (e) {
      setError(`복사하지 못했어요: ${errorText(e)}`);
    }
  }

  async function installUpdate() {
    setUpdating(true);
    setError(null);
    try {
      await api.installUpdate();
    } catch (e) {
      setError(`런처 업데이트 실패: ${errorText(e)}`);
      setUpdating(false);
    }
  }

  // Prism 창에서 돌아왔을 때 등: 창이 포커스를 받으면 계정과 Prism 위치를 다시 확인한다.
  useEffect(() => {
    const onFocus = () => {
      refreshAccounts();
      api.getConfig().then(setConfig).catch(() => {});
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refreshAccounts]);

  // 로그인 안내 창이 열려 있는 동안 Prism 로그인 완료를 감지한다.
  useEffect(() => {
    if (!showLogin) return;
    const t = setInterval(refreshAccounts, 2000);
    return () => clearInterval(t);
  }, [showLogin, refreshAccounts]);

  useEffect(() => {
    if (showLogin && account) {
      setShowLogin(false);
      setNotice(`${account.name} 계정으로 로그인했어요.`);
    }
  }, [showLogin, account]);

  async function start(launch: boolean) {
    if (!pack) return;
    if (launch && !account) {
      setShowLogin(true);
      return;
    }
    setError(null);
    setNotice(null);
    setLaunchAfter(launch);
    setPhase({ kind: "syncing", progress: null });
    try {
      const plan = await api.startSync(pack.name, (progress) => setPhase({ kind: "syncing", progress }));
      if (plan.conflicts.length > 0) {
        setPhase({ kind: "conflicts", plan });
        return;
      }
      await finish(plan, {}, launch);
    } catch (e) {
      setError(errorText(e));
      setPhase({ kind: "idle" });
    }
  }

  async function finish(plan: SyncPlan, resolutions: Record<string, Choice>, launch: boolean) {
    if (!pack) return;
    try {
      let result: ApplyResult | null = null;
      if (!plan.upToDate) {
        setPhase({ kind: "applying" });
        result = await api.finishSync(pack.name, resolutions);
      }
      await refreshPacks();
      const parts = [result ? `${result.written}개 설치, ${result.deleted}개 삭제` : "이미 최신 상태"];
      if (result?.backupDir) parts.push("바꾼 설정 파일은 백업해 두었어요");
      if (launch) {
        await api.launch(pack.name, plan.server);
        parts.push("게임을 실행했어요");
      }
      setNotice(parts.join(" · "));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setPhase({ kind: "idle" });
    }
  }

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" aria-hidden />
          MCLauncher
          {isMock && <span className="chip chip-warn">미리보기</span>}
        </div>
        <div className="topbar-right">
          {account ? (
            <span className="account" title="Prism Launcher에 로그인된 계정">
              <span className="avatar">{account.name.slice(0, 1).toUpperCase()}</span>
              {account.name}
            </span>
          ) : (
            <button className="btn btn-ghost" onClick={() => setShowLogin(true)}>
              로그인
            </button>
          )}
          <button className="btn btn-icon" aria-label="설정" title="설정" onClick={() => setShowSettings(true)}>
            ⚙
          </button>
        </div>
      </header>

      <div className="body">
        {packs && packs.length > 1 && (
          <nav className="sidebar" aria-label="모드팩">
            {packs.map((p) => (
              <button
                key={p.name}
                className={`pack-item ${p.name === selected ? "active" : ""}`}
                onClick={() => setSelected(p.name)}
                disabled={busy}
              >
                <span className="pack-item-title">{p.title}</span>
                <span className="pack-item-sub">
                  {p.minecraft} · {status(p).label}
                </span>
              </button>
            ))}
          </nav>
        )}

        <main className="main">
          {update && (
            <div className="banner banner-update" role="status">
              <div>
                <strong>
                  {updating ? "런처 업데이트 중… 끝나면 다시 시작돼요" : `새 런처 버전 ${update.version}이 있어요`}
                </strong>
                {update.notes && !updating && <pre className="update-notes">{update.notes}</pre>}
              </div>
              {!updating && (
                <div className="banner-actions">
                  <button className="btn btn-primary btn-sm" onClick={installUpdate} disabled={busy}>
                    지금 업데이트 ({formatBytes(update.size)})
                  </button>
                  <button className="btn btn-ghost btn-sm" onClick={() => setUpdate(null)}>
                    나중에
                  </button>
                </div>
              )}
            </div>
          )}
          {error && (
            <div className="banner banner-error" role="alert">
              <pre>{error}</pre>
              <button className="btn btn-ghost btn-sm" onClick={() => setError(null)}>
                닫기
              </button>
            </div>
          )}
          {crash && (
            <div className="banner banner-error" role="alert">
              <div>
                <strong>게임이 비정상 종료됐어요</strong>
                {crash.summary && <pre className="crash-summary">{crash.summary}</pre>}
              </div>
              <div className="banner-actions">
                <button className="btn btn-secondary btn-sm" onClick={() => api.openCrash().catch((e) => setError(errorText(e)))}>
                  크래시 리포트 열기
                </button>
                <button className="btn btn-secondary btn-sm" onClick={() => copyDiagnostics(crash.pack)}>
                  진단 정보 복사
                </button>
                <button className="btn btn-ghost btn-sm" onClick={() => setCrash(null)}>
                  닫기
                </button>
              </div>
            </div>
          )}
          {notice && !error && (
            <div className="banner banner-ok" role="status">
              {notice}
            </div>
          )}

          {!packs && !error && <div className="empty">팩 목록을 불러오는 중…</div>}
          {packs && packs.length === 0 && <div className="empty">서버에 배포된 모드팩이 없어요.</div>}

          {pack && (
            <section className="hero">
              <div className="hero-head">
                <h1>{pack.title}</h1>
                <span className={`chip ${status(pack).cls}`}>{status(pack).label}</span>
              </div>
              <div className="meta">
                <span>Minecraft {pack.minecraft}</span>
                <span>{pack.loader}</span>
                <span title="서버에 배포된 버전">버전 {pack.version}</span>
              </div>

              {phase.kind === "syncing" || phase.kind === "applying" ? (
                <SyncProgress phase={phase} />
              ) : (
                <div className="actions">
                  <button className="btn btn-play" onClick={() => start(true)} disabled={busy || !config?.prismFound}>
                    플레이
                  </button>
                  <button className="btn btn-secondary" onClick={() => start(false)} disabled={busy}>
                    동기화만
                  </button>
                  <button className="btn btn-ghost" onClick={() => api.openGameFolder(pack.name).catch((e) => setError(errorText(e)))}>
                    게임 폴더 열기
                  </button>
                </div>
              )}
              {config && !config.prismFound && (
                <p className="hint">Prism Launcher를 찾을 수 없어요: {config.prismDir}</p>
              )}
            </section>
          )}
          {pack && hasUpdate && <Changelog entries={changes} />}
        </main>
      </div>

      {phase.kind === "conflicts" && (
        <ConflictDialog
          conflicts={phase.plan.conflicts}
          onCancel={() => setPhase({ kind: "idle" })}
          onConfirm={(res) => finish(phase.plan, res, launchAfter)}
        />
      )}
      {showLogin && (
        <LoginDialog
          onOpenPrism={() => api.openPrism().catch((e) => setError(errorText(e)))}
          onClose={() => setShowLogin(false)}
        />
      )}
      {showSettings && config && (
        <SettingsDialog
          config={config}
          pack={selected}
          onClose={() => setShowSettings(false)}
          onSaved={async () => {
            setShowSettings(false);
            setError(null);
            setPacks(null);
            await refreshPacks();
          }}
        />
      )}
    </div>
  );
}

function status(p: Pack): { label: string; cls: string } {
  if (!p.installedVersion) return { label: "설치 필요", cls: "chip-warn" };
  if (p.installedVersion !== p.version) return { label: "업데이트 있음", cls: "chip-accent" };
  return { label: "최신", cls: "chip-ok" };
}

function SyncProgress({ phase }: { phase: Phase }) {
  if (phase.kind === "applying") {
    return (
      <div className="progress">
        <div className="progress-label">파일 적용 중…</div>
        <div className="bar indeterminate" />
      </div>
    );
  }
  const p = phase.kind === "syncing" ? phase.progress : null;
  const pct = p && p.bytesTotal > 0 ? (p.bytesDone / p.bytesTotal) * 100 : 0;
  return (
    <div className="progress" aria-live="polite">
      <div className="progress-label">
        {p ? (
          <>
            <span>
              받는 중 {p.done}/{p.total} · {formatBytes(p.bytesDone)} / {formatBytes(p.bytesTotal)}
            </span>
            <span className="progress-file">{p.path}</span>
          </>
        ) : (
          "변경 사항 확인 중…"
        )}
      </div>
      <div className={`bar ${p ? "" : "indeterminate"}`}>
        <div className="bar-fill" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}
