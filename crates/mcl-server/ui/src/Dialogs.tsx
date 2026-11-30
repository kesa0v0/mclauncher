import { useEffect, useState, type ReactNode } from "react";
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
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="main" autoFocus spellCheck={false} />
          <small>주소와 폴더 이름에 쓰여요. 영문, 숫자, -, _ 만 쓸 수 있어요.</small>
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
      <p className="muted">어떤 버전에서도 쓰지 않는 파일을 지워요. 현재 배포 중인 버전은 항상 남겨요.</p>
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
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const [inputKey, setInputKey] = useState(0);

  useEffect(() => {
    api.launcher().then(setCurrent).catch((e) => setError(String(e)));
  }, []);

  const valid = file && /^[A-Za-z0-9_-][A-Za-z0-9._-]{0,63}$/.test(version);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!file) return;
    setUploading(true);
    setError(null);
    try {
      setCurrent(await api.publishLauncher(file, version, notes));
      setDone(true);
      setFile(null);
      setInputKey((k) => k + 1);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setUploading(false);
    }
  }

  return (
    <Modal title="런처 배포" onClose={onClose}>
      <p className="muted">
        올린 mclauncher.exe 는 플레이어 런처가 다음에 켜질 때 자동으로 받아 교체해요. 예전 exe 를 다시 올리면 그 버전으로 되돌아가요.
      </p>
      <div className="launcher-current">
        {current === undefined ? (
          "불러오는 중…"
        ) : current ? (
          <>
            <strong>현재 배포 중: {current.version}</strong>
            <span className="muted small">
              {formatBytes(current.size)} · {formatTime(current.publishedAt)}
            </span>
            {current.notes && <pre className="small">{current.notes}</pre>}
          </>
        ) : (
          <span className="muted">아직 배포한 런처가 없어요.</span>
        )}
      </div>
      <form onSubmit={submit}>
        <label className="field">
          <span>mclauncher.exe</span>
          <input key={inputKey} type="file" accept=".exe" onChange={(e) => { setFile(e.target.files?.[0] ?? null); setDone(false); }} />
          <small>CI 결과물(MCLauncher-windows) 안의 mclauncher.exe 하나만 올리세요. zip 은 안 돼요.</small>
        </label>
        <label className="field">
          <span>버전</span>
          <input value={version} onChange={(e) => setVersion(e.target.value)} placeholder="0.2.0" spellCheck={false} />
        </label>
        <label className="field">
          <span>업데이트 내용 (선택)</span>
          <textarea rows={3} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="플레이어 런처에 표시돼요" />
        </label>
        {error && <p className="text-error">{error}</p>}
        {done && <p className="text-ok">배포했어요.</p>}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose}>
            닫기
          </button>
          <button className="btn btn-primary" disabled={!valid || uploading}>
            {uploading ? "올리는 중…" : "배포"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
