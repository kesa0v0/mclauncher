import { useCallback, useEffect, useState } from "react";
import { api, type Job, type PackSummary } from "./api";
import { GcDialog, LauncherDialog, NewPackDialog } from "./Dialogs";
import { JobPanel } from "./JobPanel";
import { PackView } from "./PackView";

export default function App() {
  const [me, setMe] = useState<{ user: string; curseforgeKey: boolean } | null>(null);
  const [packs, setPacks] = useState<PackSummary[] | null>(null);
  const [selected, setSelected] = useState<string | null>(() => new URLSearchParams(location.hash.slice(1)).get("pack"));
  const [job, setJob] = useState<Job | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<"new" | "gc" | "launcher" | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);

  const refresh = useCallback(async () => {
    try {
      const list = await api.packs();
      setPacks(list);
      setSelected((cur) => (cur && list.some((p) => p.name === cur) ? cur : list[0]?.name ?? null));
      setRefreshKey((k) => k + 1);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    api.me().then(setMe).catch((e) => setError(String(e)));
    refresh();
    // 새로고침해도 진행 중인 작업을 이어서 보여준다
    api.jobs().then((jobs) => {
      const running = jobs.find((j) => j.status === "running");
      if (running) track(running.id);
    });
  }, [refresh]);

  useEffect(() => {
    if (selected) history.replaceState(null, "", `#pack=${selected}`);
  }, [selected]);

  async function track(id: number) {
    for (;;) {
      const j = await api.job(id);
      setJob(j);
      if (j.status !== "running") break;
      await new Promise((r) => setTimeout(r, 700));
    }
    refresh();
  }

  async function startJob(start: () => Promise<{ id: number }>) {
    setError(null);
    try {
      const { id } = await start();
      track(id);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  const running = job?.status === "running";

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" aria-hidden /> MCLauncher 관리
        </div>
        <div className="topbar-right">
          <button className="btn btn-ghost" onClick={() => setDialog("launcher")}>
            런처 배포
          </button>
          <button className="btn btn-ghost" onClick={() => setDialog("gc")} disabled={running}>
            저장 공간 정리
          </button>
          {me && <span className="user">{me.user}</span>}
        </div>
      </header>

      <div className="body">
        <nav className="sidebar" aria-label="모드팩">
          <div className="sidebar-head">
            <span>모드팩</span>
            <button className="btn btn-sm btn-ghost" onClick={() => setDialog("new")}>
              + 새 팩
            </button>
          </div>
          {packs?.map((p) => (
            <button key={p.name} className={`pack-item ${p.name === selected ? "active" : ""}`} onClick={() => setSelected(p.name)}>
              <span className="pack-item-title">{p.title ?? p.name}</span>
              <span className="pack-item-sub">
                {p.configError ? "설정 오류" : p.current ? `버전 ${p.current}` : "배포 전"}
              </span>
            </button>
          ))}
        </nav>

        <main className="main">
          {error && (
            <div className="banner banner-error" role="alert">
              <pre>{error}</pre>
              <button className="btn btn-sm btn-ghost" onClick={() => setError(null)}>
                닫기
              </button>
            </div>
          )}
          {selected ? (
            <PackView
              key={selected}
              name={selected}
              refreshKey={refreshKey}
              busy={running}
              curseforgeKey={me?.curseforgeKey ?? false}
              onPublish={(force, notes) => startJob(() => api.publish(selected, force, notes))}
              onChanged={refresh}
              onError={setError}
            />
          ) : (
            packs && (
              <div className="empty">
                <button className="btn btn-primary btn-lg" onClick={() => setDialog("new")}>
                  + 새 팩
                </button>
              </div>
            )
          )}
          {job && <JobPanel job={job} onClose={() => setJob(null)} />}
        </main>
      </div>

      {dialog === "new" && (
        <NewPackDialog
          onClose={() => setDialog(null)}
          onCreated={async (name) => {
            setDialog(null);
            await refresh();
            setSelected(name);
          }}
        />
      )}
      {dialog === "launcher" && <LauncherDialog onClose={() => setDialog(null)} />}
      {dialog === "gc" && (
        <GcDialog
          onClose={() => setDialog(null)}
          onStart={(keep, dryRun) => {
            setDialog(null);
            startJob(() => api.gc(keep, dryRun));
          }}
        />
      )}
    </div>
  );
}
