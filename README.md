# MCLauncher

홈서버에서 운영하는 마인크래프트 서버의 클라이언트 모드팩을 동기화하는 런처입니다.

- 관리자는 `pack.toml`을 작성하고 `mcl-pack publish` 한 번으로 새 버전을 배포합니다.
- 유저는 런처에서 플레이 버튼만 누르면 됩니다. 모드와 설정이 동기화된 뒤 게임이 실행됩니다.
- 로그인, Java, 로더 설치, 실행은 함께 번들된 [Prism Launcher](https://prismlauncher.org)가 담당합니다.

## 구조

```
crates/
├─ mcl-core   manifest 스펙, 경로 검증, 해시, 3-way 동기화 계획 (서버·클라이언트 공용)
└─ mcl-pack   관리자 CLI: pack.toml → 정적 배포 디렉토리
(예정)
├─ mcl-sync   클라이언트 동기화 엔진 + Prism 인스턴스 관리
└─ app/       Tauri 2 + React UI (Windows)
```

### 배포 디렉토리

API 서버 없이 웹 서버(nginx, Caddy 등)가 이 폴더를 정적으로 서빙하면 됩니다.

```
public/
├─ packs/index.json                  배포 중인 팩 목록
├─ packs/<pack>/latest.json          현재 버전 manifest
├─ packs/<pack>/versions/<ver>.json  과거 버전 (롤백용)
└─ objects/<sha256 앞 2자>/<sha256>   파일 본문 (내용 주소, 불변 → 영구 캐시 가능)
```

`.mcl-pack/` 폴더(외부 파일 해시 캐시)는 서빙하지 않아도 됩니다.

## 관리자: 배포하기

```bash
cargo build --release -p mcl-pack

# 배포 (내용이 바뀌지 않았으면 새 버전을 만들지 않음)
mcl-pack --out /srv/mcl-public publish pack.toml

# 버전 목록과 롤백
mcl-pack --out /srv/mcl-public versions main
mcl-pack --out /srv/mcl-public rollback main 20261130-120000
```

`--out` 대신 `MCL_PUBLIC_DIR` 환경변수를 써도 됩니다. 설정 방법은 [`examples/pack.toml`](examples/pack.toml)을 참고하세요.

### 레이어

여러 소스를 위에서부터 겹쳐 최종 파일 목록을 만듭니다. 뒤 레이어가 앞 레이어를 덮어씁니다.

| 레이어 | 설명 |
|---|---|
| `dir = "..."` | 게임 폴더 구조 그대로인 로컬 폴더 (마크 서버 폴더, 클라이언트 전용 추가 파일 등) |
| `mrpack = "..."` | Modrinth 모드팩. 모드는 Modrinth CDN URL과 함께 manifest에 기록되고, 서버 전용 파일은 제외됩니다 |

각 레이어에 `include` / `exclude` glob을 지정할 수 있습니다.

### 파일 정책

| 정책 | 클라이언트 동작 |
|---|---|
| `overwrite` (기본) | 항상 서버와 동일하게 유지합니다. 서버에서 빠지면 삭제합니다 |
| `ask` | 유저가 손대지 않았으면 조용히 갱신하고, 유저 수정과 서버 변경이 겹치면 diff를 보여주고 묻습니다 |
| `once` | 로컬에 없을 때만 한 번 설치합니다 (`options.txt`, `servers.dat` 등) |
| `keep-local` | 배포하지 않습니다 |

유저가 `mods/`에 직접 넣은 파일은 런처가 설치한 적이 없으므로 건드리지 않습니다.

## 개발

```bash
cargo test
cargo clippy --all-targets
```

## 로드맵

- [x] manifest 스펙, 3-way 동기화 계획
- [x] `mcl-pack publish`: 로컬 폴더 / `.mrpack` 레이어, 정책, 버전 관리, 롤백
- [ ] `mcl-pack`: Modrinth 프로젝트 ID로 모드팩 받기, CurseForge 모드팩 레이어
- [ ] `mcl-sync`: 다운로드, 백업, 상태 저장, Prism 인스턴스 생성 및 실행
- [ ] Tauri UI: 팩 선택, 진행 상황, config diff, 로그인 안내
- [ ] Prism 번들 배포 (Windows)
