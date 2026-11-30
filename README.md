# MCLauncher

홈서버에서 운영하는 마인크래프트 서버의 클라이언트 모드팩을 동기화하는 런처입니다.

- 관리자는 `pack.toml`을 작성하고 `mcl-pack publish` 한 번으로 새 버전을 배포합니다.
- 유저는 런처에서 플레이 버튼만 누르면 됩니다. 모드와 설정이 동기화된 뒤 게임이 실행됩니다.
- 로그인, Java, 로더 설치, 실행은 함께 번들된 [Prism Launcher](https://prismlauncher.org)가 담당합니다.

## 구조

```
crates/
├─ mcl-core   manifest 스펙, 경로 검증, 해시, 3-way 동기화 계획 (서버·클라이언트 공용)
├─ mcl-pack   pack.toml → 정적 배포 디렉토리 (라이브러리 + 관리자 CLI)
├─ mcl-server 배포 서버: 파일 서빙 + 관리자 웹 화면 (ui/)
└─ mcl-sync   클라이언트 동기화 엔진 + Prism 인스턴스 관리 (+ 테스트용 CLI)
app/          데스크톱 앱 (Tauri 2 + React)
```

### 배포 디렉토리

`mcl-server`가 이 폴더를 서빙합니다. 정적 파일뿐이라 다른 웹 서버(nginx 등)로 서빙해도 됩니다.

```
public/
├─ packs/index.json                  배포 중인 팩 목록
├─ packs/<pack>/latest.json          현재 버전 manifest
├─ packs/<pack>/versions/<ver>.json  과거 버전 (롤백용)
├─ packs/<pack>/changelog.json       변경 로그 (버전별 메모, 추가/삭제/변경 파일)
├─ launcher/latest.json              런처 자동 업데이트 정보
└─ objects/<sha256 앞 2자>/<sha256>   파일 본문 (내용 주소, 불변 → 영구 캐시 가능)
```

`.mcl-pack/` 폴더(외부 파일 해시 캐시)는 서빙하지 않아도 됩니다.

## 서버: 배포 서버와 관리자 화면

`mcl-server`(Docker 이미지 하나)가 배포 파일 서빙과 관리자 웹 화면을 함께 맡습니다. nginx나 Caddy는 필요 없습니다.

```
https://mcl.example.com/          배포 파일 (런처가 받아 감, 인증 없음)
https://mcl.example.com/admin/    관리자 화면 (Traefik + Authentik forward auth)
```

관리자 화면에서 할 수 있는 일:
- 팩 만들기, `pack.toml` 편집 (저장 전 검증, 없는 경로 경고)
- 배포(진행 로그 실시간 표시, 변경 메모), 강제 배포, 버전 기록과 변경 내역, 메모 수정, 되돌리기
- 팩 작업 폴더 파일 관리: `extras/`에 클라이언트 전용 파일 업로드 (끌어다 놓기 가능)
- 런처 배포: `mclauncher.exe`를 올리면 플레이어 런처가 자동으로 업데이트
- 저장 공간 정리 (미리보기 → 실행)

### 설치

[`deploy/docker-compose.yml`](deploy/docker-compose.yml)을 환경에 맞게 고쳐서 띄웁니다.

```bash
cd deploy
docker compose up -d --build
```

- 마크 서버(itzg/minecraft-server)의 `/data` 볼륨을 `/mc/<팩>`에 읽기 전용으로 마운트하고,
  pack.toml에서 `dir = "/mc/<팩>"`으로 가져옵니다. 새 팩을 만들면 이 형태의 템플릿이 생깁니다.
- 기반 모드팩을 쓴다면 itzg 이미지의 `MODRINTH_PROJECT`/`CF_SLUG` 기능으로 서버에도 같은 팩을 설치하고,
  pack.toml에는 같은 모드팩 레이어 + 서버 폴더 레이어를 두면 됩니다.

| 환경변수 | 기본값 | 설명 |
|---|---|---|
| `MCL_ADMIN_USER_HEADER` | (필수) | 프록시가 붙이는 사용자 헤더. Authentik은 `X-authentik-username` |
| `MCL_ADMIN_NO_AUTH` | | `1`이면 인증 없이 관리자 화면 허용 (로컬 개발용) |
| `MCL_CURSEFORGE_KEY` | | CurseForge API 키 |
| `MCL_PUBLIC_DIR` | `/srv/public` | 배포 디렉토리 |
| `MCL_PACKS_DIR` | `/srv/packs` | 팩 작업 폴더 (`<팩>/pack.toml`, `<팩>/extras/`) |
| `MCL_LISTEN` | `0.0.0.0:8080` | 수신 주소 |

**보안**: 관리자 인증은 프록시가 붙이는 사용자 헤더를 믿습니다. 컨테이너 포트를 외부에 열지 말고
Traefik을 통해서만 접근하게 하세요. 데이터를 바꾸는 요청에는 CSRF 방지용 `X-MCL-Request` 헤더가 필요합니다.

### 관리자 화면 개발

```bash
MCL_ADMIN_NO_AUTH=1 MCL_PUBLIC_DIR=./public MCL_PACKS_DIR=./packs cargo run -p mcl-server &
cd crates/mcl-server/ui && npm install && npm run dev     # /api 는 로컬 서버로 프록시
```

## 관리자 CLI: mcl-pack

관리자 화면과 같은 기능을 CLI로도 쓸 수 있습니다 (Docker 이미지에도 들어 있음).

```bash
cargo build --release -p mcl-pack

# 배포 (내용이 바뀌지 않았으면 새 버전을 만들지 않음)
mcl-pack --out /srv/mcl-public publish pack.toml --notes "JEI 업데이트, 미니맵 추가"

# 배포한 버전의 메모 고치기
mcl-pack --out /srv/mcl-public notes main 20261130-120000 "JEI 업데이트"

# 버전 목록과 롤백
mcl-pack --out /srv/mcl-public versions main
mcl-pack --out /srv/mcl-public rollback main 20261130-120000

# 쓰지 않는 파일 정리 (최근 5개 버전만 남기기, 현재 버전은 항상 유지)
mcl-pack --out /srv/mcl-public gc --keep-versions 5 --dry-run   # 미리보기
mcl-pack --out /srv/mcl-public gc --keep-versions 5

# 런처 배포 (플레이어 런처가 다음 실행 때 자동 업데이트)
mcl-pack --out /srv/mcl-public launcher mclauncher.exe --version 0.2.0 --notes "충돌 화면 개선"
mcl-pack --out /srv/mcl-public launcher          # 현재 배포 정보
```

publish / rollback / gc / launcher 는 동시에 실행되지 않도록 `.mcl-pack/lock` 으로 잠급니다.

`--out` 대신 `MCL_PUBLIC_DIR` 환경변수를 써도 됩니다. 설정 방법은 [`examples/pack.toml`](examples/pack.toml)을 참고하세요.

### 레이어

여러 소스를 위에서부터 겹쳐 최종 파일 목록을 만듭니다. 뒤 레이어가 앞 레이어를 덮어씁니다.

| 레이어 | 설명 |
|---|---|
| `dir = "..."` | 게임 폴더 구조 그대로인 로컬 폴더 (마크 서버 폴더, 클라이언트 전용 추가 파일 등) |
| `modrinth = "slug"` (+ `version`) | Modrinth 모드팩 프로젝트. `version`을 생략하면 최신 버전 |
| `mrpack = "..."` | 로컬 Modrinth 모드팩 파일 |
| `curseforge = "slug"` 또는 숫자 ID (+ `file`) | CurseForge 모드팩. `file`은 파일 ID나 파일 이름이며, 생략하면 메인 파일. API 키 필요 |
| `curseforge-zip = "..."` | 로컬 CurseForge 모드팩 zip. 모드 정보를 조회하므로 API 키 필요 |

각 레이어에 `include` / `exclude` glob을 지정할 수 있습니다.

모드팩 레이어의 모드는 원래 CDN URL(Modrinth, forgecdn)과 함께 manifest에 기록됩니다.
클라이언트는 먼저 CDN에서 받고, 실패하면 홈서버에서 받습니다. 모드팩에서 서버 전용으로 표시된 파일은 제외됩니다.

#### CurseForge
- API 키는 `--curseforge-key` 또는 `MCL_CURSEFORGE_KEY` 환경변수로 넘깁니다. 키에 `$`가 들어 있으면 셸에서 작은따옴표로 감싸세요.
- 키는 publish할 때만 쓰이고 manifest에는 들어가지 않습니다.
- 제작자가 외부 배포를 막아 둔 모드는 API로 받을 수 없습니다. publish가 해당 파일 목록과 다운로드 페이지를 알려주면,
  직접 받아서 뒤쪽 `dir` 레이어의 같은 경로(예: `extras/mods/xxx.jar`)에 넣고 다시 publish하세요.
- 모드, 리소스팩, 셰이더 외의 종류는 건너뜁니다 (경고 출력).

### 클라이언트 / 서버 전용 모드

배포 파일은 플레이어가 받아 가는 것이라 서버 전용 모드는 빼야 합니다.

- `dir` 레이어의 `mods/*.jar`는 publish 때 파일 해시로 Modrinth에 물어서, "클라이언트 미지원"으로 등록된 모드를
  자동으로 뺍니다 (`auto-side = false`로 끌 수 있음). Modrinth에 없는 모드와 조회 실패 시에는 그대로 배포합니다.
- 모드팩 레이어는 모드팩에 적힌 값(mrpack의 `env.client`)을 따릅니다.
- `[side]` 표로 직접 지정할 수 있고, 자동 판정보다 우선합니다.

```toml
[side]
"mods/spark-*.jar" = "server"     # 배포하지 않음
"mods/some-mod.jar" = "both"      # 자동 판정이 틀렸을 때 강제로 배포
```

빠진 파일은 publish 로그에 이유와 함께 표시됩니다. 클라이언트 전용 모드(미니맵, 셰이더 로더 등)는 서버에 넣지 말고
`extras/` 같은 별도 `dir` 레이어에 두면 됩니다.

### 파일 정책

| 정책 | 클라이언트 동작 |
|---|---|
| `overwrite` (기본) | 항상 서버와 동일하게 유지합니다. 서버에서 빠지면 삭제합니다 |
| `ask` | 유저가 손대지 않았으면 조용히 갱신하고, 유저 수정과 서버 변경이 겹치면 diff를 보여주고 묻습니다 |
| `once` | 로컬에 없을 때만 한 번 설치합니다 (`options.txt`, `servers.dat` 등) |
| `keep-local` | 배포하지 않습니다 |

유저가 `mods/`에 직접 넣은 파일은 런처가 설치한 적이 없으므로 건드리지 않습니다.

### 실행 설정 (`[instance]`)

```toml
[instance]
memory = 8192              # 최대 메모리 (MB)
min-memory = 2048          # 최소 메모리 (MB)
jvm-args = "-XX:+UseZGC"
```

메모리는 "최소 보장" 값입니다. 유저가 Prism에서 더 크게 잡아 둔 값은 줄이지 않습니다.
`jvm-args`는 지정하면 항상 이 값으로 맞춥니다.

## 유저용 앱

### 배포 형태 (포터블 zip)

```
MCLauncher/
├─ mclauncher.exe
├─ mclauncher.json     { "server": "https://mc.example.com/mcl" }
└─ prism/              포터블 Prism Launcher (portable.txt 포함)
```

GitHub Actions(`.github/workflows/build.yml`)가 Windows에서 앱을 빌드하고 Prism 포터블 버전을 받아 이 형태로 묶어
`MCLauncher-windows` 아티팩트로 올립니다.
자체 Gitea로 CI를 옮기는 계획은 [`docs/gitea-ci.md`](docs/gitea-ci.md)에 정리해 두었습니다. 저장소 변수 `MCL_SERVER_URL`을 설정해 두면 `mclauncher.json`에 서버 주소가 미리 들어갑니다.
설정하지 않으면 유저가 처음 실행할 때 주소를 입력합니다.

### 앱 개발

```bash
cd app
npm install
npm run dev          # 브라우저에서 http://localhost:1420 → 가짜 백엔드로 UI 미리보기
npx tauri dev        # 실제 앱 (Linux는 webkit2gtk-4.1 개발 패키지 필요)
```

브라우저 미리보기에서는 `?scenario=fresh|conflict|noserver|update|crash`로 상황을 바꿔 볼 수 있습니다.
실제 앱은 개발 중에 `MCL_HOME`(설정 파일 폴더), `MCL_SERVER`, `MCL_PRISM_DIR` 환경변수로 경로를 바꿀 수 있습니다.

### 변경 로그

팩에 업데이트가 있으면 런처가 설치된 버전 이후의 변경 내용을 버전별로 보여 줍니다.
배포할 때 적은 메모와 함께, 모드는 추가 / 업데이트 / 삭제로 나눠 보여 주고 그 밖의 파일은 개수만 표시합니다.
모드 업데이트는 파일 이름에서 버전 숫자 앞부분이 같은 파일이 바뀐 것으로 판단합니다 (`jei-1.21.1-...-19.21.jar` → `jei`).

### 문제 해결

- 런처 동작(시작, 동기화, 실행, 오류)은 `logs/mclauncher.log`에 남습니다 (1MB를 넘으면 `mclauncher.1.log`로 넘김).
- 게임이 끝난 뒤 실행 이후에 생긴 크래시 리포트(`crash-reports/*.txt`, JVM `hs_err_pid*.log`)가 있으면
  "게임이 비정상 종료됐어요" 배너와 함께 리포트 열기 버튼을 보여 줍니다.
- 설정 → "진단 정보 복사"는 런처 버전, 서버 주소, Prism 상태, 계정 수(이름 제외), 팩별 설치 버전,
  런처 로그 끝부분, 게임 로그(`latest.log`) 끝부분을 클립보드에 복사합니다. 플레이어가 관리자에게 붙여 넣어 보내면 됩니다.

### 자동 업데이트

런처는 시작할 때 `<서버>/launcher/latest.json`을 확인해 자기 exe와 sha256이 다르면 업데이트 배너를 띄웁니다.
"지금 업데이트"를 누르면 새 exe를 받아 검증한 뒤 교체하고 다시 시작합니다 (실행 중인 exe는 `.old`로 옮겼다가 다음 실행 때 지움).
버전 비교를 하지 않으므로 예전 exe를 다시 올리면 그대로 되돌아갑니다.

- 관리자 화면의 "런처 배포" 또는 `mcl-pack launcher`로 CI 결과물 안의 `mclauncher.exe`를 올립니다.
- Prism은 업데이트 대상이 아닙니다. Prism을 바꾸려면 zip을 다시 나눠 주세요.
- 개발 빌드는 확인하지 않습니다. `mclauncher.json`에 `"autoUpdate": false`를 넣으면 끌 수 있습니다.

## 클라이언트 CLI: 동기화와 실행

UI가 나오기 전까지는 `mcl-sync` CLI로 같은 기능을 쓸 수 있습니다.

```bash
cargo build --release -p mcl-sync

# 포터블 Prism 폴더(prismlauncher.exe 가 있는 곳)와 배포 서버 지정
set MCL_PRISM_DIR=C:\MCLauncher\prism
set MCL_SERVER=https://mc.example.com/mcl

mcl-sync packs                       # 서버의 팩 목록
mcl-sync open                        # Prism 창 열기 (처음 한 번 MS 로그인)
mcl-sync accounts                    # 로그인된 계정 확인
mcl-sync sync main                   # 동기화만
mcl-sync play main --join mc.example.com   # 동기화 후 실행, 서버 바로 접속
```

`--on-conflict remote|local`로 충돌을 일괄 처리할 수 있고, 기본값은 diff를 보여주며 묻는 방식입니다.

### Prism 연동 방식

Prism Launcher 11.1.1 소스 기준으로 확인한 동작입니다.

- **실행**: `prismlauncher --dir <prism> --launch <팩> [--server <주소>] [--profile <계정>]`
  - `--launch`로 실행하면 Prism 메인 창 없이 바로 게임이 실행되고, 게임이 끝나면 Prism도 종료됩니다.
  - 기본 계정이 오프라인 계정이면 Microsoft 계정을 `--profile`로 지정합니다.
- **첫 실행**: `prismlauncher.cfg`가 없으면 언어(한국어), Java 자동 설치/선택, 테마를 미리 채웁니다.
  Prism의 첫 실행 마법사에는 Microsoft 로그인 페이지만 남습니다. 앱의 로그인 버튼이 이 창을 엽니다.
- **Prism 자동 업데이트**: `prismlauncher_update.cfg`의 `auto_check=false`로 끕니다. 버전은 이 런처의 배포 패키지가 관리합니다.
- **설정 파일 형식**: `instance.cfg`, `prismlauncher.cfg`는 Qt INI 형식(`[General]`, `ConfigVersion=1.3`)입니다.
  런처는 필요한 키만 바꾸고, 유저나 Prism이 쓴 다른 설정은 그대로 둡니다.
- **게임 실행 감지**: 이 인스턴스 경로로 실행된 Java 프로세스가 있으면 동기화하지 않습니다.
  Windows에서는 실행 중인 게임이 jar 파일을 잡고 있어서 교체가 실패하기 때문입니다.

### 인스턴스 구조

```
<Prism>/instances/<pack>/
├─ instance.cfg, mmc-pack.json   MC/로더 버전 (manifest에 맞춰 갱신, 다른 설정은 유지)
├─ minecraft/                    게임 폴더
└─ .mcl/
   ├─ state.json                 마지막으로 본 서버 상태 (3-way의 base) + 해시 캐시
   ├─ staging/                   받아서 검증한 파일 (적용 후 삭제)
   └─ backups/<시각>/             덮어쓰거나 지운 유저 수정 파일 (최근 5개 유지)
```

동기화는 세 단계로 진행됩니다.
1. **prepare**: 로컬을 스캔해 계획을 세웁니다.
2. **download**: 필요한 파일을 병렬로 받아 sha256과 크기를 검증합니다. 외부 CDN을 먼저 시도하고, 실패하면 홈서버에서 받습니다.
3. **apply**: 백업 후 교체합니다.

다운로드가 하나라도 실패하거나 충돌이 남아 있으면 게임 폴더는 전혀 바뀌지 않습니다.

## 개발

```bash
cargo test
cargo clippy --all-targets
```

## 로드맵

- [x] manifest 스펙, 3-way 동기화 계획
- [x] `mcl-pack publish`: 로컬 폴더 / `.mrpack` 레이어, 정책, 버전 관리, 롤백
- [x] `mcl-pack`: Modrinth 프로젝트, CurseForge 모드팩(API, zip) 레이어
- [x] `mcl-sync`: 다운로드, 백업, 상태 저장, Prism 인스턴스 생성 및 실행
- [x] Prism 연동을 Prism 11.1.1 소스 기준으로 확인 (instance.cfg 형식, `--launch`/`--server`/`--profile`, accounts.json, mmc-pack.json)
- [ ] 실제 Windows + Prism에서 실행 확인
- [x] Tauri UI: 팩 선택, 진행 상황, config diff, 로그인 안내
- [x] Windows 포터블 패키지 빌드 (GitHub Actions)
- [x] 배포 서버 `mcl-server`와 관리자 웹 화면 (Docker, Traefik + Authentik)
- [x] `mcl-pack gc`: 오래된 버전과 쓰지 않는 오브젝트 정리
- [x] Prism 첫 실행 설정 미리 채우기 (언어, Java 자동, 테마, 자동 업데이트 끄기)
- [x] 게임 실행 중 동기화 막기
- [x] 팩별 메모리 / JVM 인자
- [x] 런처 자동 업데이트
- [x] 서버 전용 모드 자동 제외 (Modrinth 조회, `[side]` 규칙)
- [x] 변경 로그 (배포 메모, 업데이트 내용 표시)
- [x] 문제 해결: 런처 로그, 크래시 감지, 진단 정보 복사
