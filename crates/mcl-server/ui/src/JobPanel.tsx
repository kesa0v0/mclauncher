import { useEffect, useRef } from "react";
import type { Job } from "./api";

const KIND: Record<Job["kind"], string> = { publish: "배포", gc: "정리" };
const STATUS: Record<Job["status"], string> = { running: "진행 중", succeeded: "완료", failed: "실패" };

export function JobPanel({ job, onClose }: { job: Job; onClose: () => void }) {
  const logRef = useRef<HTMLPreElement>(null);
  useEffect(() => {
    logRef.current?.scrollTo({ top: logRef.current.scrollHeight });
  }, [job.log.length]);

  return (
    <section className={`job job-${job.status}`} aria-live="polite">
      <div className="job-head">
        <span className="job-title">
          {job.status === "running" && <span className="spinner" aria-hidden />}
          {KIND[job.kind]}
          {job.pack ? ` · ${job.pack}` : ""} — {STATUS[job.status]}
        </span>
        <span className="muted small">{job.user}</span>
        <span className="spacer" />
        {job.status !== "running" && (
          <button className="btn btn-sm btn-ghost" onClick={onClose}>
            닫기
          </button>
        )}
      </div>
      <pre className="log" ref={logRef}>
        {job.log.join("\n")}
        {job.error && `\n${job.error}`}
      </pre>
    </section>
  );
}
