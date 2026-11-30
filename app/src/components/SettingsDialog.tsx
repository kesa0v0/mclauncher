import { useState } from "react";
import { api, errorText, type ConfigView } from "../api";
import { Modal } from "./Modal";

export function SettingsDialog({ config, pack, onClose, onSaved }: { config: ConfigView; pack: string | null; onClose: () => void; onSaved: () => void }) {
  const [server, setServer] = useState(config.server ?? "");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);

  async function copyDiagnostics() {
    try {
      const text = await api.diagnostics(pack);
      await navigator.clipboard.writeText(text);
      setCopied("복사했어요. 서버 관리자에게 붙여 넣어 보내 주세요.");
    } catch (err) {
      setCopied(`복사하지 못했어요: ${errorText(err)}`);
    }
  }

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
          <small>서버 관리자에게 받은 주소를 입력하세요.</small>
        </label>
        <div className="field">
          <span>Prism Launcher 위치</span>
          <code className={config.prismFound ? "" : "text-error"}>
            {config.prismDir} {config.prismFound ? "" : "(찾을 수 없음)"}
          </code>
        </div>
        <div className="field">
          <span>문제 해결</span>
          <div className="row-buttons">
            <button type="button" className="btn btn-secondary btn-sm" onClick={copyDiagnostics}>
              진단 정보 복사
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => api.openLogs().catch((e) => setError(errorText(e)))}>
              로그 폴더 열기
            </button>
          </div>
          <small>{copied ?? `런처 버전 ${config.version} · 게임이 안 켜지거나 튕기면 진단 정보를 관리자에게 보내 주세요.`}</small>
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
