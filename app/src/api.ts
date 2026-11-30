// 백엔드(Tauri 명령) 호출. Tauri 밖(일반 브라우저)에서 열면 가짜 백엔드를 써서 UI만 미리 볼 수 있다.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { mockBackend } from "./mock";

export interface ConfigView {
  server: string | null;
  prismDir: string;
  prismFound: boolean;
}

export interface Pack {
  name: string;
  title: string;
  version: string;
  minecraft: string;
  loader: string;
  installedVersion: string | null;
}

export interface Account {
  name: string;
  active: boolean;
  /** Microsoft 계정 여부. 오프라인 계정은 로그인으로 치지 않는다. */
  msa: boolean;
}

/** 표시할 계정: 기본 Microsoft 계정, 없으면 첫 Microsoft 계정 */
export function primaryAccount(accounts: Account[]): Account | null {
  return accounts.find((a) => a.msa && a.active) ?? accounts.find((a) => a.msa) ?? null;
}

export interface Progress {
  done: number;
  total: number;
  bytesDone: number;
  bytesTotal: number;
  path: string;
}

export interface Conflict {
  path: string;
  diff: string | null;
}

export interface SyncPlan {
  upToDate: boolean;
  version: string;
  server: string | null;
  download: number;
  downloadBytes: number;
  delete: number;
  conflicts: Conflict[];
}

export interface ApplyResult {
  written: number;
  deleted: number;
  backupDir: string | null;
  released: string[];
}

export interface UpdateInfo {
  version: string;
  notes: string | null;
  size: number;
}

export type Choice = "remote" | "local";

export interface Backend {
  getConfig(): Promise<ConfigView>;
  setServer(server: string): Promise<void>;
  listPacks(): Promise<Pack[]>;
  accounts(): Promise<Account[]>;
  openPrism(): Promise<void>;
  openGameFolder(pack: string): Promise<void>;
  startSync(pack: string, onProgress: (p: Progress) => void): Promise<SyncPlan>;
  finishSync(pack: string, resolutions: Record<string, Choice>): Promise<ApplyResult>;
  launch(pack: string, server: string | null): Promise<void>;
  /** 서버에 다른 런처가 있으면 그 정보 */
  checkUpdate(): Promise<UpdateInfo | null>;
  /** 새 런처로 교체하고 다시 시작한다 (성공하면 돌아오지 않음) */
  installUpdate(): Promise<void>;
}

const tauriBackend: Backend = {
  getConfig: () => invoke("get_config"),
  setServer: (server) => invoke("set_server", { server }),
  listPacks: () => invoke("list_packs"),
  accounts: () => invoke("accounts"),
  openPrism: () => invoke("open_prism"),
  openGameFolder: (pack) => invoke("open_game_folder", { pack }),
  async startSync(pack, onProgress) {
    const unlisten = await listen<Progress>("sync-progress", (e) => onProgress(e.payload));
    try {
      return await invoke<SyncPlan>("start_sync", { pack });
    } finally {
      unlisten();
    }
  },
  finishSync: (pack, resolutions) => invoke("finish_sync", { pack, resolutions }),
  launch: (pack, server) => invoke("launch", { pack, server }),
  checkUpdate: () => invoke("check_update"),
  installUpdate: () => invoke("install_update"),
};

const inTauri = "__TAURI_INTERNALS__" in window;
export const api: Backend = inTauri ? tauriBackend : mockBackend;
export const isMock = !inTauri;

export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 ** 2) return `${(n / 1024).toFixed(0)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}
