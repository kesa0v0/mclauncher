// 브라우저 미리보기용 가짜 백엔드. URL의 ?scenario= 로 상황을 바꿀 수 있다.
//   ?scenario=fresh     로그인 안 됨, 첫 설치
//   ?scenario=conflict  config 충돌 발생
//   ?scenario=noserver  서버 주소 미설정
//   ?scenario=update    새 런처 버전 있음
import type { Account, Backend, Choice, Pack } from "./api";

const scenario = new URLSearchParams(location.search).get("scenario") ?? "conflict";
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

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
    return { server, prismDir: "C:\\MCLauncher\\prism", prismFound: true };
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
  async launch() {
    await sleep(300);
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
