// 관리자 API 호출. 페이지가 .../admin/ 에 있으므로 "api/..." 상대 경로를 쓴다.

export interface VersionSummary {
  version: string;
  publishedAt: string;
  files: number;
  bytes: number;
  added: number;
  changed: number;
  removed: number;
  current: boolean;
  notes: string | null;
  inChangelog: boolean;
}

export interface PackSummary {
  name: string;
  title: string | null;
  configured: boolean;
  configError: string | null;
  current: string | null;
  publishedAt: string | null;
  minecraft: string | null;
  loader: string | null;
  files: number;
  bytes: number;
  versions: number;
}

export interface PackDetail extends PackSummary {
  server: string | null;
  versionList: VersionSummary[];
}

export interface Job {
  id: number;
  kind: "publish" | "gc";
  pack: string | null;
  user: string;
  status: "running" | "succeeded" | "failed";
  startedAt: string;
  finishedAt: string | null;
  log: string[];
  result: any;
  error: string | null;
}

export interface LauncherRelease {
  version: string;
  sha256: string;
  size: number;
  publishedAt: string;
  notes?: string | null;
}

export interface FileEntry {
  name: string;
  path: string;
  dir: boolean;
  size: number;
  modified: string | null;
}

export interface Diff {
  added: string[];
  changed: string[];
  removed: string[];
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`api/${path}`, {
    method,
    headers: { "Content-Type": "application/json", "X-MCL-Request": "1" },
    body: body === undefined ? undefined : body instanceof Blob ? body : JSON.stringify(body),
  });
  const text = await res.text();
  const data = text ? JSON.parse(text) : null;
  if (!res.ok) throw new Error(data?.error ?? `HTTP ${res.status}`);
  return data as T;
}

const enc = (p: string) => p.split("/").map(encodeURIComponent).join("/");

export const api = {
  me: () => call<{ user: string; curseforgeKey: boolean }>("GET", "me"),
  packs: () => call<PackSummary[]>("GET", "packs"),
  createPack: (name: string, title: string) => call("POST", "packs", { name, title }),
  pack: (name: string) => call<PackDetail>("GET", `packs/${name}`),
  diff: (name: string, version: string) => call<{ previous: string | null; diff: Diff }>("GET", `packs/${name}/versions/${enc(version)}/diff`),
  config: (name: string) => call<{ text: string }>("GET", `packs/${name}/config`),
  saveConfig: (name: string, text: string) => call<{ warnings: string[] }>("PUT", `packs/${name}/config`, { text }),
  publish: (name: string, force: boolean, notes: string) => call<{ id: number }>("POST", `packs/${name}/publish`, { force, notes }),
  setNotes: (name: string, version: string, notes: string) => call("PUT", `packs/${name}/versions/${enc(version)}/notes`, { notes }),
  rollback: (name: string, version: string) => call("POST", `packs/${name}/rollback`, { version }),
  gc: (keepVersions: number | null, dryRun: boolean) => call<{ id: number }>("POST", "gc", { keepVersions, dryRun }),
  jobs: () => call<Job[]>("GET", "jobs"),
  job: (id: number) => call<Job>("GET", `jobs/${id}`),
  files: (name: string, path: string) => call<FileEntry[]>("GET", `packs/${name}/files?path=${encodeURIComponent(path)}`),
  upload: (name: string, path: string, file: Blob) => call("PUT", `packs/${name}/files/${enc(path)}`, file),
  remove: (name: string, path: string) => call("DELETE", `packs/${name}/files/${enc(path)}`),
  mkdir: (name: string, path: string) => call("POST", `packs/${name}/mkdir`, { path }),
  launcher: () => call<LauncherRelease | null>("GET", "launcher"),
  publishLauncher: (exe: Blob, version: string, notes: string) =>
    call<LauncherRelease>("PUT", `launcher?version=${encodeURIComponent(version)}&notes=${encodeURIComponent(notes)}`, exe),
};

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 ** 2) return `${(n / 1024).toFixed(0)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

export function formatTime(iso: string | null): string {
  if (!iso) return "-";
  const d = new Date(iso);
  return d.toLocaleString("ko-KR", { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}
