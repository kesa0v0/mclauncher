import type { ChangelogEntry } from "../api";

/** "jei-1.21.1-neoforge-19.22.0.jar" → "jei". 버전 숫자가 나오기 전까지를 모드 이름으로 본다. */
function modKey(file: string): string {
  const name = file.replace(/\.jar$/i, "");
  const m = name.match(/^(.*?)[-_+ ]v?\d/);
  return (m ? m[1] : name).toLowerCase();
}

function fileName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

interface Summary {
  added: string[];
  removed: string[];
  updated: { name: string; to: string }[];
  other: number;
}

/** 모드는 추가 / 삭제 / 업데이트(같은 이름의 파일이 바뀜)로, 나머지 파일은 개수로 요약한다. */
export function summarize(e: ChangelogEntry): Summary {
  const isMod = (p: string) => /^mods\/[^/]+\.jar$/i.test(p);
  const addedMods = e.added.filter(isMod).map(fileName);
  const removedMods = e.removed.filter(isMod).map(fileName);
  const removedByKey = new Map(removedMods.map((f) => [modKey(f), f]));
  const updated: Summary["updated"] = [];
  const added: string[] = [];
  for (const f of addedMods) {
    const k = modKey(f);
    if (removedByKey.has(k)) {
      updated.push({ name: k, to: f });
      removedByKey.delete(k);
    } else {
      added.push(f);
    }
  }
  for (const p of e.changed.filter(isMod)) updated.push({ name: modKey(fileName(p)), to: fileName(p) });
  const other = [...e.added, ...e.removed, ...e.changed].filter((p) => !isMod(p)).length;
  return { added, removed: [...removedByKey.values()], updated, other };
}

const LIMIT = 8;

function List({ items, cls, sign }: { items: string[]; cls: string; sign: string }) {
  if (items.length === 0) return null;
  const shown = items.slice(0, LIMIT);
  return (
    <ul className="cl-list">
      {shown.map((x) => (
        <li key={x} className={cls}>
          {sign} {x}
        </li>
      ))}
      {items.length > LIMIT && <li className="muted">외 {items.length - LIMIT}개</li>}
    </ul>
  );
}

export function Changelog({ entries }: { entries: ChangelogEntry[] }) {
  if (entries.length === 0) return null;
  return (
    <section className="changelog" aria-label="업데이트 내용">
      <h2>업데이트 내용</h2>
      {entries.map((e) => {
        const s = summarize(e);
        const date = new Date(e.publishedAt).toLocaleDateString("ko-KR", { month: "long", day: "numeric" });
        const empty = s.added.length + s.removed.length + s.updated.length + s.other === 0;
        return (
          <article key={e.version} className="cl-entry">
            <div className="cl-head">
              <strong>{date}</strong>
              <span className="muted">{e.version}</span>
            </div>
            {e.notes && <p className="cl-notes">{e.notes}</p>}
            <List items={s.added} cls="add" sign="+" />
            <List items={s.updated.map((u) => `${u.to}`)} cls="chg" sign="↑" />
            <List items={s.removed} cls="del" sign="−" />
            {s.other > 0 && <p className="muted cl-other">설정 등 다른 파일 {s.other}개 변경</p>}
            {empty && !e.notes && <p className="muted cl-other">파일 변경 없음</p>}
          </article>
        );
      })}
    </section>
  );
}
