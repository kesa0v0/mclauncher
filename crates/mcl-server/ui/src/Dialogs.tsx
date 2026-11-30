import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, formatBytes, formatTime, type LauncherRelease } from "./api";

export function Modal({ title, children, onClose }: { title: string; children: ReactNode; onClose: () => void }) {
  useEffect(() => {
    const h = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [onClose]);
  return (
    <div className="backdrop" onClick={onClose}>
      <div className="modal" role="dialog" aria-modal aria-label={title} onClick={(e) => e.stopPropagation()}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

export function NewPackDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (name: string) => void }) {
  const [name, setName] = useState("");
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const valid = /^[A-Za-z0-9_-][A-Za-z0-9._-]{0,63}$/.test(name);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    try {
      await api.createPack(name, title || name);
      onCreated(name);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <Modal title="새 모드팩" onClose={onClose}>
      <form onSubmit={submit}>
        <label className="field">
          <span>ID</span>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="main" autoFocus spellCheck={false} aria-invalid={name !== "" && !valid} pattern="[A-Za-z0-9_\-][A-Za-z0-9._\-]*" />
        </label>
        <label className="field">
          <span>표시 이름</span>
          <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="메인 서버" />
        </label>
        {error && <p className="text-error">{error}</p>}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose}>
            취소
          </button>
          <button className="btn btn-primary" disabled={!valid}>
            만들기
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function GcDialog({ onClose, onStart }: { onClose: () => void; onStart: (keep: number | null, dryRun: boolean) => void }) {
  const [limit, setLimit] = useState(true);
  const [keep, setKeep] = useState(5);
  const k = limit ? keep : null;
  return (
    <Modal title="저장 공간 정리" onClose={onClose}>
      <label className="check">
        <input type="checkbox" checked={limit} onChange={(e) => setLimit(e.target.checked)} />
        팩마다 최근
        <input type="number" min={1} value={keep} disabled={!limit} onChange={(e) => setKeep(Math.max(1, Number(e.target.value)))} />
        개 버전만 남기기
      </label>
      <div className="modal-actions">
        <button className="btn btn-ghost" onClick={onClose}>
          취소
        </button>
        <button className="btn btn-secondary" onClick={() => onStart(k, true)}>
          미리보기
        </button>
        <button className="btn btn-danger" onClick={() => onStart(k, false)}>
          정리하기
        </button>
      </div>
    </Modal>
  );
}

export function LauncherDialog({ onClose }: { onClose: () => void }) {
  const [current, setCurrent] = useState<LauncherRelease | null | undefined>(undefined);
  const [file, setFile] = useState<File | null>(null);
  const [version, setVersion] = useState("");
  const [notes, setNotes] = useState("");
  const [state, setState] = useState<"idle" | "uploading" | "done">("idle");
  const [error, setError] = useState<string | null>(null);
  const [drag, setDrag] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api.launcher().then(setCurrent).catch((e) => setError(String(e)));
  }, []);

  const versionOk = /^[A-Za-z0-9_-][A-Za-z0-9._-]{0,63}$/.test(version);
  const fileOk = !!file && file.name.toLowerCase().endsWith(".exe");

  function pick(f: File | undefined) {
    if (!f) return;
    setFile(f);
    setState("idle");
    setError(null);
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!file) return;
    setState("uploading");
    setError(null);
    try {
      setCurrent(await api.publishLauncher(file, version, notes));
      setState("done");
      setFile(null);
      setVersion("");
      setNotes("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setState("idle");
    }
  }

  return (
    <Modal title="런처 배포" onClose={onClose}>
      <div className={`launcher-current ${state === "done" ? "is-new" : ""}`}>
        {current === undefined ? (
          <span className="muted">…</span>
        ) : current ? (
          <>
            <div className="launcher-current-head">
              <span className="chip chip-ok">배포 중</span>
              <strong className="mono">{current.version}</strong>
              <span className="muted small">
                {formatBytes(current.size)} · {formatTime(current.publishedAt)}
              </span>
            </div>
            {current.notes && <pre className="small">{current.notes}</pre>}
          </>
        ) : (
          <span className="chip chip-muted">배포 없음</span>
        )}
      </div>
      <form onSubmit={submit}>
        <button
          type="button"
          className={`dropzone ${drag ? "drag" : ""} ${file ? (fileOk ? "has-file" : "bad-file") : ""}`}
          onClick={() => input.current?.click()}
          onDragOver={(e) => {
            e.preventDefault();
            setDrag(true);
          }}
          onDragLeave={() => setDrag(false)}
          onDrop={(e) => {
            e.preventDefault();
            setDrag(false);
            pick(e.dataTransfer.files[0]);
          }}
        >
          {file ? (
            <>
              <span className="dz-icon">{fileOk ? "✓" : "✕"}</span>
              <span className="mono">{file.name}</span>
              <span className="muted small">{formatBytes(file.size)}</span>
            </>
          ) : (
            <>
              <span className="dz-icon">⬆</span>
              <span className="mono">mclauncher.exe</span>
            </>
          )}
        </button>
        <input ref={input} type="file" accept=".exe" hidden onChange={(e) => pick(e.target.files?.[0])} />
        <label className="field">
          <span>버전</span>
          <input value={version} onChange={(e) => setVersion(e.target.value)} placeholder={current ? current.version : "0.1.0"} spellCheck={false} aria-invalid={version !== "" && !versionOk} />
        </label>
        <label className="field">
          <span>업데이트 내용</span>
          <textarea rows={3} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </label>
        {error && <p className="text-error">{error}</p>}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose}>
            닫기
          </button>
          <button className={`btn btn-primary ${state === "done" ? "is-done" : ""}`} disabled={!fileOk || !versionOk || state === "uploading"}>
            {state === "uploading" ? "올리는 중…" : state === "done" ? "✓ 배포됨" : "배포"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
