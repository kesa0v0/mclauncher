import { useState } from "react";
import type { Choice, Conflict } from "../api";
import { Modal } from "./Modal";

export function ConflictDialog({
  conflicts,
  onCancel,
  onConfirm,
}: {
  conflicts: Conflict[];
  onCancel: () => void;
  onConfirm: (resolutions: Record<string, Choice>) => void;
}) {
  // 기본값: 내 설정 유지 (실수로 덮어쓰지 않도록)
  const [choices, setChoices] = useState<Record<string, Choice>>(() =>
    Object.fromEntries(conflicts.map((c) => [c.path, "local" as Choice])),
  );
  const [current, setCurrent] = useState(conflicts[0].path);
  const conflict = conflicts.find((c) => c.path === current)!;
  const setAll = (c: Choice) => setChoices(Object.fromEntries(conflicts.map((x) => [x.path, c])));

  return (
    <Modal title="설정 파일 충돌" wide>
      <p>
        직접 바꾼 설정 파일이 서버에서도 바뀌었어요. 파일마다 어느 쪽을 쓸지 골라주세요. 서버 버전을 고르면 내 파일은
        백업해 둬요.
      </p>
      <div className="conflicts">
        <ul className="conflict-list">
          {conflicts.map((c) => (
            <li key={c.path}>
              <button className={`conflict-item ${c.path === current ? "active" : ""}`} onClick={() => setCurrent(c.path)}>
                <span className="conflict-path">{c.path}</span>
                <span className={`chip ${choices[c.path] === "remote" ? "chip-accent" : "chip-muted"}`}>
                  {choices[c.path] === "remote" ? "서버" : "내 것"}
                </span>
              </button>
            </li>
          ))}
        </ul>
        <div className="conflict-detail">
          <div className="segmented" role="radiogroup" aria-label={`${conflict.path} 선택`}>
            {(["local", "remote"] as Choice[]).map((c) => (
              <button
                key={c}
                role="radio"
                aria-checked={choices[current] === c}
                className={choices[current] === c ? "on" : ""}
                onClick={() => setChoices({ ...choices, [current]: c })}
              >
                {c === "local" ? "내 설정 유지" : "서버 버전 사용"}
              </button>
            ))}
          </div>
          {conflict.diff ? <Diff text={conflict.diff} /> : <div className="diff diff-empty">바이너리 파일이라 비교할 수 없어요.</div>}
        </div>
      </div>
      <div className="modal-actions">
        <button className="btn btn-ghost" onClick={onCancel}>
          취소
        </button>
        <span className="spacer" />
        <button className="btn btn-ghost" onClick={() => setAll("local")}>
          모두 내 것
        </button>
        <button className="btn btn-ghost" onClick={() => setAll("remote")}>
          모두 서버
        </button>
        <button className="btn btn-primary" onClick={() => onConfirm(choices)}>
          적용
        </button>
      </div>
    </Modal>
  );
}

function Diff({ text }: { text: string }) {
  return (
    <pre className="diff">
      {text.split("\n").map((line, i) => {
        const cls = line.startsWith("+++") || line.startsWith("---") ? "d-head" : line.startsWith("@@") ? "d-hunk" : line.startsWith("+") ? "d-add" : line.startsWith("-") ? "d-del" : "";
        return (
          <div key={i} className={cls}>
            {line || " "}
          </div>
        );
      })}
    </pre>
  );
}
