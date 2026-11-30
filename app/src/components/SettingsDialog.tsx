import { useState } from "react";
import { api, errorText, type ConfigView } from "../api";
import { CopyButton } from "./CopyButton";
import { Modal } from "./Modal";

export function SettingsDialog({ config, pack, onClose, onSaved }: { config: ConfigView; pack: string | null; onClose: () => void; onSaved: () => void }) {
  const [server, setServer] = useState(config.server ?? "");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  async function save(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await api.setServer(server);
      onSaved();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal title="설정" onClose={config.server ? onClose : undefined}>
      <form onSubmit={save}>
        <label className="field">
          <span>배포 서버 주소</span>
          <input
            value={server}
            onChange={(e) => setServer(e.target.value)}
            placeholder="https://mc.example.com/mcl"
            autoFocus
            spellCheck={false}
          />
        </label>
        <div className="field">
          <span>Prism Launcher 위치</span>
          <code className={config.prismFound ? "" : "text-error"}>
            {config.prismFound ? "✓ " : "✕ "}
            {config.prismDir}
          </code>
        </div>
        <div className="field">
          <span>런처 버전</span>
          <code>{config.version}</code>
        </div>
        <div className="field">
          <span>문제 해결</span>
          <div className="row-buttons">
            <CopyButton label="진단 정보 복사" getText={() => api.diagnostics(pack)} />
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => api.openLogs().catch((e) => setError(errorText(e)))}>
              로그 폴더 열기
            </button>
          </div>
        </div>
        {error && <p className="text-error">{error}</p>}
        <div className="modal-actions">
          {config.server && (
            <button type="button" className="btn btn-ghost" onClick={onClose}>
              취소
            </button>
          )}
          <button className="btn btn-primary" disabled={saving || !server.trim()}>
            저장
          </button>
        </div>
      </form>
    </Modal>
  );
}
