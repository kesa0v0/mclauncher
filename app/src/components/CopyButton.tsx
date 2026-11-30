import { useState } from "react";
import { errorText } from "../api";

/** 누르면 텍스트를 만들어 클립보드에 복사하고, 잠깐 "복사됨"으로 바뀌는 버튼 */
export function CopyButton({ label, getText, className = "btn btn-secondary btn-sm" }: { label: string; getText: () => Promise<string>; className?: string }) {
  const [state, setState] = useState<"idle" | "done" | "fail">("idle");
  const [error, setError] = useState<string>("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(await getText());
      setState("done");
    } catch (e) {
      setError(errorText(e));
      setState("fail");
    }
    setTimeout(() => setState("idle"), 2000);
  }

  return (
    <button type="button" className={`${className} ${state === "done" ? "is-done" : state === "fail" ? "is-fail" : ""}`} onClick={copy} title={state === "fail" ? error : undefined}>
      {state === "done" ? "✓ 복사됨" : state === "fail" ? "✕ 복사 실패" : label}
    </button>
  );
}
