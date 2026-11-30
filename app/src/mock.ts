// 브라우저 미리보기용 가짜 백엔드. URL의 ?scenario= 로 상황을 바꿀 수 있다.
//   ?scenario=fresh     로그인 안 됨, 첫 설치
//   ?scenario=conflict  config 충돌 발생
//   ?scenario=noserver  서버 주소 미설정
//   ?scenario=update    새 런처 버전 있음
//   ?scenario=crash     플레이 후 게임 크래시
import type { Account, Backend, Choice, Pack } from "./api";

const scenario = new URLSearchParams(location.search).get("scenario") ?? "conflict";
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

let crashListener: ((c: { pack: string; summary: string | null }) => void) | null = null;
let loggedIn = scenario !== "fresh";
let server: string | null = scenario === "noserver" ? null : "https://mc.example.com/mcl";

const packs: Pack[] = [
  {
    name: "main",
    title: "메인 서버",
    version: "20261130-120000",
    minecraft: "1.21.1",
    loader: "NeoForge 21.1.80",
    installedVersion: scenario === "fresh" ? null : "20261120-090000",
  },
  {
    name: "creative",
    title: "크리에이티브",
    version: "20261101-100000",
    minecraft: "1.21.1",
    loader: "NeoForge 21.1.77",
    installedVersion: "20261101-100000",
  },
];

const DIFF = `--- 로컬
+++ 서버
@@ -1,6 +1,6 @@
 [client]
-\tshowFps = true
+\tshowFps = false
 \tguiScale = 3
 [performance]
-\tchunkThreads = 8
+\tchunkThreads = 4
 \tentityCulling = true
`;

export const mockBackend: Backend = {
  async getConfig() {
    return { server, prismDir: "C:\\MCLauncher\\prism", prismFound: true, version: "0.1.0", logDir: "C:\\MCLauncher\\logs" };
  },
  async setServer(s) {
    await sleep(200);
    server = s;
  },
  async listPacks() {
    await sleep(300);
    if (!server) throw "배포 서버 주소가 설정되지 않았습니다";
    return packs;
  },
  async accounts(): Promise<Account[]> {
    return loggedIn ? [{ name: "Steve", active: true, msa: true }] : [];
  },
  async openPrism() {
    setTimeout(() => (loggedIn = true), 4000);
  },
  async openGameFolder() {},
  async startSync(pack, onProgress) {
    const p = packs.find((x) => x.name === pack)!;
    if (p.installedVersion === p.version) {
      await sleep(300);
      return { upToDate: true, version: p.version, server: "mc.example.com", download: 0, downloadBytes: 0, delete: 0, conflicts: [] };
    }
    const total = scenario === "fresh" ? 214 : 12;
    const bytesTotal = total * 2_400_000;
    for (let i = 1; i <= total; i++) {
      await sleep(scenario === "fresh" ? 15 : 120);
      onProgress({ done: i, total, bytesDone: i * 2_400_000, bytesTotal, path: `mods/example-mod-${i}.jar` });
    }
    return {
      upToDate: false,
      version: p.version,
      server: "mc.example.com",
      download: total,
      downloadBytes: bytesTotal,
      delete: 2,
      conflicts:
        scenario === "conflict"
          ? [
              { path: "config/client.toml", diff: DIFF },
              { path: "config/jei/jei-client.ini", diff: DIFF.replace(/showFps/g, "showHidden") },
              { path: "config/waystones.dat", diff: null },
            ]
          : [],
    };
  },
  async finishSync(pack, resolutions: Record<string, Choice>) {
    await sleep(400);
    const p = packs.find((x) => x.name === pack)!;
    p.installedVersion = p.version;
    const backedUp = Object.values(resolutions).some((c) => c === "remote");
    return { written: 12, deleted: 2, backupDir: backedUp ? "C:\\MCLauncher\\prism\\instances\\main\\.mcl\\backups\\20261130-120501" : null, released: [] };
  },
  async launch(pack) {
    await sleep(300);
    if (scenario === "crash") setTimeout(() => crashListener?.({ pack, summary: "Rendering overlay" }), 1500);
  },
  async changelog(pack) {
    await sleep(200);
    if (pack !== "main") return [];
    return [
      {
        version: "20261130-120000",
        publishedAt: "2026-11-30T12:00:00Z",
        notes: "JEI 업데이트, 미니맵 모드 추가\n렉 원인이던 모드 삭제",
        added: ["mods/jei-1.21.1-neoforge-19.22.0.jar", "mods/xaerominimap-25.1.0.jar", "config/xaerominimap.txt"],
        removed: ["mods/jei-1.21.1-neoforge-19.21.0.jar", "mods/laggy-mod-1.0.jar"],
        changed: ["config/client.toml", "config/jei/jei-client.ini"],
      },
      {
        version: "20261125-200000",
        publishedAt: "2026-11-25T20:00:00Z",
        notes: null,
        added: [],
        removed: [],
        changed: ["config/server-pack.toml"],
      },
    ];
  },
  async openLogs() {},
  async openCrash() {},
  async diagnostics() {
    await sleep(100);
    return "MCLauncher 0.1.0 (windows x86_64)\n서버: " + server + "\n--- 런처 로그 ---\n(미리보기)";
  },
  async onCrash(cb) {
    crashListener = cb;
    return () => (crashListener = null);
  },
  async checkUpdate() {
    await sleep(500);
    return scenario === "update"
      ? { version: "0.2.0", notes: "충돌 화면 개선\n서버 상태 표시 추가", size: 11_800_000 }
      : null;
  },
  async installUpdate() {
    await sleep(2000);
    location.reload();
  },
};
