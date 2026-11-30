import { Modal } from "./Modal";

export function LoginDialog({ onOpenPrism, onClose }: { onOpenPrism: () => void; onClose: () => void }) {
  return (
    <Modal title="Microsoft 계정 로그인" onClose={onClose}>
      <p>로그인은 함께 설치된 Prism Launcher에서 처음 한 번만 하면 돼요.</p>
      <ol className="steps">
        <li>아래 버튼으로 Prism Launcher를 열어요.</li>
        <li>
          오른쪽 위 <b>계정(Accounts)</b> → <b>계정 관리(Manage Accounts)</b> → <b>Microsoft 추가(Add Microsoft)</b>를 눌러요.
        </li>
        <li>브라우저에서 로그인을 마치면 Prism 창을 닫아도 돼요.</li>
      </ol>
      <div className="waiting">
        <span className="spinner" aria-hidden /> 로그인을 기다리는 중… 완료되면 자동으로 감지해요.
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
