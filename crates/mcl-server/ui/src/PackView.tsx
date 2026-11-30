import { useEffect, useRef, useState } from "react";
import { Modal } from "./Dialogs";
import { api, formatBytes, formatTime, type Diff, type FileEntry, type PackDetail } from "./api";

type Tab = "overview" | "versions" | "config" | "files";
const TABS: [Tab, string][] = [
  ["overview", "개요"],
  ["versions", "버전"],
  ["config", "설정"],
  ["files", "파일"],
];

interface Props {
  name: string;
  refreshKey: number;
  busy: boolean;
  curseforgeKey: boolean;
  onPublish: (force: boolean, notes: string) => void;
  onChanged: () => void;
  onError: (e: string) => void;
}

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function PackView({ name, refreshKey, busy, curseforgeKey, onPublish, onChanged, onError }: Props) {
  const [tab, setTab] = useState<Tab>("overview");
  const [detail, setDetail] = useState<PackDetail | null>(null);
  const [publishing, setPublishing] = useState(false);

  useEffect(() => {
    api.pack(name).then(setDetail).catch((e) => onError(msg(e)));
  }, [name, refreshKey, onError]);

  if (!detail) return <div className="empty">불러오는 중…</div>;

  return (
    <section className="pack">
      <div className="pack-head">
        <div>
          <h1>{detail.title ?? name}</h1>
          <div className="meta">
            <span className="mono">{name}</span>
            {detail.current ? <span>현재 버전 {detail.current}</span> : <span>아직 배포하지 않음</span>}
          </div>
        </div>
        <div className="pack-actions">
          <button className="btn btn-primary btn-lg" disabled={busy || !detail.configured || !!detail.configError} onClick={() => setPublishing(true)}>
            {busy ? "작업 중…" : "배포"}
          </button>
        </div>
      </div>

      {detail.configError && (
        <div className="banner banner-error">
          <pre>pack.toml 오류: {detail.configError}</pre>
          <button className="btn btn-sm btn-ghost" onClick={() => setTab("config")}>
            설정 열기
          </button>
        </div>
      )}

      <div className="tabs" role="tablist">
        {TABS.map(([t, label]) => (
          <button key={t} role="tab" aria-selected={tab === t} className={tab === t ? "on" : ""} onClick={() => setTab(t)}>
            {label}
          </button>
        ))}
      </div>

      {publishing && (
        <PublishDialog
          onClose={() => setPublishing(false)}
          onPublish={(force, notes) => {
            setPublishing(false);
            onPublish(force, notes);
          }}
        />
      )}
      {tab === "overview" && <Overview d={detail} />}
      {tab === "versions" && <Versions d={detail} busy={busy} onChanged={onChanged} onError={onError} />}
      {tab === "config" && <Config name={name} curseforgeKey={curseforgeKey} onChanged={onChanged} />}
      {tab === "files" && <Files name={name} onError={onError} />}
    </section>
  );
}

function Overview({ d }: { d: PackDetail }) {
  const stats: [string, string][] = [
    ["Minecraft", d.minecraft ?? "-"],
    ["로더", d.loader ?? "-"],
    ["파일", d.current ? `${d.files}개 · ${formatBytes(d.bytes)}` : "-"],
    ["배포 시각", formatTime(d.publishedAt)],
    ["접속 주소", d.server ?? "지정 안 함"],
    ["버전 기록", `${d.versions}개`],
  ];
  return (
    <div className="stats">
      {stats.map(([k, v]) => (
        <div className="stat" key={k}>
          <div className="stat-label">{k}</div>
          <div className="stat-value">{v}</div>
        </div>
      ))}
    </div>
  );
}

function Versions({ d, busy, onChanged, onError }: { d: PackDetail; busy: boolean; onChanged: () => void; onError: (e: string) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [diff, setDiff] = useState<Diff | null>(null);

  async function toggle(v: string) {
    if (open === v) return setOpen(null);
    setOpen(v);
    setDiff(null);
    try {
      setDiff((await api.diff(d.name, v)).diff);
    } catch (e) {
      onError(msg(e));
    }
  }

  async function rollback(v: string) {
    if (!confirm(`${v} 버전으로 되돌릴까요? 다음 동기화 때 유저들도 이 버전으로 바뀌어요.`)) return;
    try {
      await api.rollback(d.name, v);
      onChanged();
    } catch (e) {
      onError(msg(e));
    }
  }

  if (d.versionList.length === 0) return <div className="empty-box">아직 배포한 버전이 없어요.</div>;
  return (
    <table className="table">
      <thead>
        <tr>
          <th>버전</th>
          <th>배포 시각</th>
          <th>파일</th>
          <th>변경</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {d.versionList.map((v) => (
          <VersionRow key={v.version} pack={d.name} v={v} open={open === v.version} diff={open === v.version ? diff : null} busy={busy} onToggle={() => toggle(v.version)} onRollback={() => rollback(v.version)} onSaved={onChanged} onError={onError} />
        ))}
      </tbody>
    </table>
  );
}

function VersionRow({ pack, v, open, diff, busy, onToggle, onRollback, onSaved, onError }: { pack: string; v: PackDetail["versionList"][number]; open: boolean; diff: Diff | null; busy: boolean; onToggle: () => void; onRollback: () => void; onSaved: () => void; onError: (e: string) => void }) {
  const [notes, setNotes] = useState(v.notes ?? "");
  const [saving, setSaving] = useState(false);
  async function saveNotes() {
    setSaving(true);
    try {
      await api.setNotes(pack, v.version, notes);
      onSaved();
    } catch (e) {
      onError(msg(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <>
      <tr className={v.current ? "current" : ""}>
        <td>
          <span className="mono">{v.version}</span> {v.current && <span className="chip chip-ok">현재</span>}
          {v.notes && <div className="version-notes">{v.notes}</div>}
        </td>
        <td>{formatTime(v.publishedAt)}</td>
        <td>
          {v.files}개 · {formatBytes(v.bytes)}
        </td>
        <td className="changes">
          {v.added > 0 && <span className="add">+{v.added}</span>}
          {v.changed > 0 && <span className="chg">~{v.changed}</span>}
          {v.removed > 0 && <span className="del">-{v.removed}</span>}
          {v.added + v.changed + v.removed === 0 && <span className="muted">변경 없음</span>}
        </td>
        <td className="row-actions">
          <button className="btn btn-sm btn-ghost" onClick={onToggle} aria-expanded={open}>
            {open ? "접기" : "변경 내역"}
          </button>
          {!v.current && (
            <button className="btn btn-sm btn-ghost" disabled={busy} onClick={onRollback}>
              되돌리기
            </button>
          )}
        </td>
      </tr>
      {open && (
        <tr className="diff-row">
          <td colSpan={5}>
            {v.inChangelog && (
              <div className="notes-editor">
                <textarea rows={2} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="변경 메모 (플레이어 런처에 표시돼요)" />
                <button className="btn btn-sm btn-secondary" disabled={saving || notes === (v.notes ?? "")} onClick={saveNotes}>
                  메모 저장
                </button>
              </div>
            )}
            {diff ? (
              <ul className="diff-list">
                {diff.added.map((p) => (
                  <li key={p} className="add">+ {p}</li>
                ))}
                {diff.changed.map((p) => (
                  <li key={p} className="chg">~ {p}</li>
                ))}
                {diff.removed.map((p) => (
                  <li key={p} className="del">- {p}</li>
                ))}
              </ul>
            ) : (
              <span className="muted">불러오는 중…</span>
            )}
          </td>
        </tr>
      )}
    </>
  );
}

function Config({ name, curseforgeKey, onChanged }: { name: string; curseforgeKey: boolean; onChanged: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [saved, setSaved] = useState("");
  const [result, setResult] = useState<{ ok: boolean; lines: string[] } | null>(null);

  useEffect(() => {
    api
      .config(name)
      .then((c) => {
        setText(c.text);
        setSaved(c.text);
      })
      .catch(() => setText(""));
  }, [name]);

  async function save() {
    if (text === null) return;
    try {
      const r = await api.saveConfig(name, text);
      setSaved(text);
      setResult({ ok: true, lines: r.warnings.length ? r.warnings : ["저장했어요."] });
      onChanged();
    } catch (e) {
      setResult({ ok: false, lines: [msg(e)] });
    }
  }

  function onKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if ((e.ctrlKey || e.metaKey) && e.key === "s") {
      e.preventDefault();
      save();
    } else if (e.key === "Tab") {
      e.preventDefault();
      const t = e.currentTarget;
      const { selectionStart: s, selectionEnd: end } = t;
      const next = t.value.slice(0, s) + "  " + t.value.slice(end);
      setText(next);
      requestAnimationFrame(() => t.setSelectionRange(s + 2, s + 2));
    }
  }

  if (text === null) return <div className="empty-box">불러오는 중…</div>;
  const dirty = text !== saved;
  return (
    <div className="config">
      <div className="config-bar">
        <span className="muted small">
          pack.toml · 경로는 팩 작업 폴더 기준 · {curseforgeKey ? "CurseForge 키 설정됨" : "CurseForge 키 없음"}
        </span>
        <span className="spacer" />
        {dirty && <span className="chip chip-warn">저장 안 됨</span>}
        <button className="btn btn-primary" onClick={save} disabled={!dirty}>
          저장
        </button>
      </div>
      {result && (
        <div className={`banner ${result.ok ? (result.lines[0] === "저장했어요." ? "banner-ok" : "banner-warn") : "banner-error"}`}>
          <pre>{result.lines.join("\n")}</pre>
        </div>
      )}
      <textarea className="editor" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={onKeyDown} spellCheck={false} aria-label="pack.toml" />
    </div>
  );
}

function Files({ name, onError }: { name: string; onError: (e: string) => void }) {
  const [path, setPath] = useState("");
  const [entries, setEntries] = useState<FileEntry[] | null>(null);
  const [uploading, setUploading] = useState<string | null>(null);
  const [drag, setDrag] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  async function load(p = path) {
    try {
      setEntries(await api.files(name, p));
    } catch (e) {
      setEntries([]);
      onError(msg(e));
    }
  }
  useEffect(() => {
    load(path);
  }, [name, path]); // eslint-disable-line react-hooks/exhaustive-deps

  const join = (n: string) => (path ? `${path}/${n}` : n);

  async function upload(files: FileList | File[]) {
    for (const f of Array.from(files)) {
      setUploading(f.name);
      try {
        await api.upload(name, join(f.name), f);
      } catch (e) {
        onError(`${f.name}: ${msg(e)}`);
      }
    }
    setUploading(null);
    load();
  }

  async function remove(e: FileEntry) {
    if (!confirm(`${e.path} 을(를) 지울까요?${e.dir ? " 폴더 안의 파일도 모두 지워져요." : ""}`)) return;
    try {
      await api.remove(name, e.path);
      load();
    } catch (err) {
      onError(msg(err));
    }
  }

  async function mkdir() {
    const n = prompt("새 폴더 이름");
    if (!n) return;
    try {
      await api.mkdir(name, join(n));
      load();
    } catch (e) {
      onError(msg(e));
    }
  }

  const crumbs = path ? path.split("/") : [];
  return (
    <div
      className={`files ${drag ? "drag" : ""}`}
      onDragOver={(e) => {
        e.preventDefault();
        setDrag(true);
      }}
      onDragLeave={() => setDrag(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDrag(false);
        upload(e.dataTransfer.files);
      }}
    >
      <div className="files-bar">
        <nav className="crumbs" aria-label="경로">
          <button onClick={() => setPath("")}>{name}</button>
          {crumbs.map((c, i) => (
            <span key={i}>
              {" / "}
              <button onClick={() => setPath(crumbs.slice(0, i + 1).join("/"))}>{c}</button>
            </span>
          ))}
        </nav>
        <span className="spacer" />
        {uploading && <span className="muted small">올리는 중: {uploading}</span>}
        <button className="btn btn-sm btn-ghost" onClick={mkdir}>
          새 폴더
        </button>
        <button className="btn btn-sm btn-secondary" onClick={() => input.current?.click()}>
          파일 올리기
        </button>
        <input ref={input} type="file" multiple hidden onChange={(e) => e.target.files && upload(e.target.files)} />
      </div>
      <p className="muted small">
        팩 작업 폴더예요. <code>extras/</code> 안에 게임 폴더 구조 그대로(예: <code>extras/mods/</code>) 넣으면 배포에 포함돼요. 파일을 여기로 끌어다 놓아도 돼요.
      </p>
      {entries === null ? (
        <div className="empty-box">불러오는 중…</div>
      ) : (
        <table className="table">
          <tbody>
            {path && (
              <tr>
                <td colSpan={4}>
                  <button className="link" onClick={() => setPath(crumbs.slice(0, -1).join("/"))}>
                    ↑ 상위 폴더
                  </button>
                </td>
              </tr>
            )}
            {entries.map((e) => (
              <tr key={e.path}>
                <td>
                  {e.dir ? (
                    <button className="link" onClick={() => setPath(e.path)}>
                      📁 {e.name}
                    </button>
                  ) : (
                    <span>📄 {e.name}</span>
                  )}
                </td>
                <td className="muted">{e.dir ? "" : formatBytes(e.size)}</td>
                <td className="muted">{formatTime(e.modified)}</td>
                <td className="row-actions">
                  {e.name !== "pack.toml" && (
                    <button className="btn btn-sm btn-ghost danger" onClick={() => remove(e)}>
                      삭제
                    </button>
                  )}
                </td>
              </tr>
            ))}
            {entries.length === 0 && (
              <tr>
                <td colSpan={4} className="muted">
                  비어 있어요.
                </td>
              </tr>
            )}
          </tbody>
        </table>
      )}
    </div>
  );
}

function PublishDialog({ onClose, onPublish }: { onClose: () => void; onPublish: (force: boolean, notes: string) => void }) {
  const [notes, setNotes] = useState("");
  const [force, setForce] = useState(false);
  return (
    <Modal title="배포" onClose={onClose}>
      <label className="field">
        <span>변경 메모 (선택)</span>
        <textarea rows={4} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder={"예: JEI 업데이트, 미니맵 모드 추가"} autoFocus />
        <small>업데이트가 있는 플레이어의 런처에 추가·삭제된 모드 목록과 함께 보여요. 배포 후 버전 탭에서 고칠 수 있어요.</small>
      </label>
      <label className="check">
        <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} />
        내용이 같아도 새 버전 만들기
      </label>
      <div className="modal-actions">
        <button className="btn btn-ghost" onClick={onClose}>
          취소
        </button>
        <button className="btn btn-primary" onClick={() => onPublish(force, notes)}>
          배포
        </button>
      </div>
    </Modal>
  );
}
