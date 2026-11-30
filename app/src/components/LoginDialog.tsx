import { Modal } from "./Modal";

const STEPS = ["Prism 열기", "Microsoft 계정 추가", "브라우저 로그인"];

export function LoginDialog({ onOpenPrism, onClose }: { onOpenPrism: () => void; onClose: () => void }) {
  return (
    <Modal title="Microsoft 계정 로그인" onClose={onClose}>
      <ol className="stepper">
        {STEPS.map((s, i) => (
          <li key={s}>
            <span className="step-num">{i + 1}</span>
            <span className="step-label">{s}</span>
          </li>
        ))}
      </ol>
      <div className="waiting">
        <span className="spinner" aria-hidden /> 로그인 기다리는 중
      </div>
      <div className="modal-actions">
        <button className="btn btn-ghost" onClick={onClose}>
          닫기
        </button>
        <button className="btn btn-primary" onClick={onOpenPrism}>
          Prism Launcher 열기
        </button>
      </div>
    </Modal>
  );
}
