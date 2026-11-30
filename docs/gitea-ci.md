# Gitea CI/CD로 옮기기 (계획)

> 상태: **계획만 있음, 아직 실행해 보지 않음.**
> 현재 CI는 `.github/workflows/build.yml`(GitHub Actions, Windows 러너)로 돌아간다.
> 이 문서는 GitHub 대신 자체 호스팅 Gitea에서만 CI가 돌게 하려고 정리한 내용이다.

## 목표

- CI/CD는 홈서버의 Gitea Actions에서만 돌린다.
- GitHub에는 코드만 미러링한다 (CI 실행 안 함).
- Gitea 러너는 Ubuntu 이미지이므로, Windows용 빌드는 **Linux에서 교차 컴파일**한다.

## 1. 워크플로 위치 옮기기

`.github/workflows/build.yml` → `.gitea/workflows/build.yml`

- Gitea는 `.gitea/workflows/`를 먼저 읽는다.
- GitHub는 `.gitea/`를 무시하므로, 미러된 GitHub 저장소에서는 CI가 돌지 않는다.
- 옮긴 뒤 `.github/workflows/`는 삭제한다.

## 2. 원격 두 개 운영

### A. Gitea 푸시 미러 (추천)

- 평소에는 Gitea에만 push한다.
- Gitea 저장소 설정의 미러 설정에서 GitHub 주소와 토큰(`repo` 권한)을 등록하면 자동으로 동기화된다.
- 로컬 git 설정은 원격 하나로 유지된다.

### B. 로컬에서 한 번에 두 곳으로 push

```bash
git remote set-url --add --push origin https://gitea.example.com/kesa0v0/mclauncher.git
git remote set-url --add --push origin https://github.com/kesa0v0/mclauncher.git
```

`git push` 한 번에 두 곳으로 올라간다. 대신 PC마다 같은 설정이 필요하다.

## 3. Gitea 러너 준비

- `act_runner`를 설치하고 저장소나 조직에 등록한다.
- 러너 이미지: Ubuntu (`ubuntu-latest` 라벨이 이 이미지를 가리키게 설정)
- 러너에 필요한 것:
  - 인터넷 접속: github.com(액션, Prism 다운로드), crates.io, npm, Microsoft 다운로드 서버(cargo-xwin)
  - 캐시 서버 (act_runner 내장 캐시)

## 4. Linux에서 Windows용 교차 컴파일

Tauri 공식 문서의 **cargo-xwin** 방식을 쓴다. Linux에서 `x86_64-pc-windows-msvc` 타깃으로 빌드한다.

- 필요한 패키지: `clang`, `lld`, `llvm` (NSIS 설치 파일까지 만들 경우 `nsis` 추가)
- 우리는 포터블 zip으로 배포하므로 `tauri build --no-bundle`로 `.exe`만 만들면 된다.
- Tauri v2는 WebView2 로더를 실행 파일에 넣기 때문에 별도 DLL이 필요 없다.
- `mcl-pack`, `mcl-sync` CLI도 같은 방식으로 빌드한다.

### 워크플로 초안 (`.gitea/workflows/build.yml`)

```yaml
name: build

on:
  push:
    branches: [main]
    tags: ["v*"]
  pull_request:
  workflow_dispatch:

env:
  # 함께 배포할 Prism Launcher 버전. 릴리스 페이지에서 포터블 zip 이름을 확인할 것.
  PRISM_VERSION: "11.1.1"

jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - run: cargo test --workspace
      - run: cargo clippy --workspace --all-targets -- -D warnings

  windows:
    needs: test
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          targets: x86_64-pc-windows-msvc
      - uses: actions/setup-node@v4
        with:
          node-version: 22

      - name: 교차 컴파일 도구 설치
        run: |
          sudo apt-get update
          sudo apt-get install -y clang lld llvm unzip
          cargo install --locked cargo-xwin

      - name: xwin 캐시 (Windows SDK / MSVC CRT)
        uses: actions/cache@v4
        with:
          path: ~/.cache/cargo-xwin
          key: cargo-xwin-v1

      - name: 앱 빌드
        working-directory: app
        run: |
          npm ci
          npx tauri build --no-bundle --runner cargo-xwin --target x86_64-pc-windows-msvc

      - name: CLI 빌드
        run: cargo xwin build --release --target x86_64-pc-windows-msvc -p mcl-pack -p mcl-sync

      - name: 포터블 패키지 구성
        env:
          MCL_SERVER_URL: ${{ vars.MCL_SERVER_URL }}
        run: |
          set -euo pipefail
          out=dist/MCLauncher
          mkdir -p "$out" dist/tools
          cp app/src-tauri/target/x86_64-pc-windows-msvc/release/mclauncher.exe "$out/"

          curl -fL -o prism.zip \
            "https://github.com/PrismLauncher/PrismLauncher/releases/download/$PRISM_VERSION/PrismLauncher-Windows-MSVC-Portable-$PRISM_VERSION.zip"
          unzip -q prism.zip -d prism-tmp
          # zip 안에 폴더가 한 겹 더 있으면 펼친다
          if [ "$(ls prism-tmp | wc -l)" = 1 ] && [ -d "prism-tmp/$(ls prism-tmp)" ]; then
            mv "prism-tmp/$(ls prism-tmp)" "$out/prism"
          else
            mv prism-tmp "$out/prism"
          fi
          test -f "$out/prism/prismlauncher.exe"
          touch "$out/prism/portable.txt"

          if [ -n "${MCL_SERVER_URL:-}" ]; then
            printf '{ "server": "%s" }\n' "$MCL_SERVER_URL" > "$out/mclauncher.json"
          fi

          cp target/x86_64-pc-windows-msvc/release/mcl-pack.exe \
             target/x86_64-pc-windows-msvc/release/mcl-sync.exe dist/tools/

      # Gitea 버전에 따라 upload-artifact@v4 를 지원하지 않으면 v3 사용
      - uses: actions/upload-artifact@v3
        with:
          name: MCLauncher-windows
          path: dist/MCLauncher
      - uses: actions/upload-artifact@v3
        with:
          name: tools-windows
          path: dist/tools
```

## 주의할 점

- **cargo-xwin은 처음 빌드할 때 Windows SDK와 MSVC CRT를 Microsoft 서버에서 받는다.** 몇백 MB이므로 `~/.cache/cargo-xwin`을 캐시한다. 라이선스 동의는 cargo-xwin이 자동으로 처리한다.
- **`cargo install cargo-xwin`은 오래 걸린다.** 러너 이미지에 미리 설치해 두거나 `~/.cargo/bin`을 캐시한다.
- **`uses:` 액션은 Gitea 기본 설정으로 github.com에서 받는다.** 러너가 github.com에 접속할 수 있어야 한다.
- **upload-artifact v4**: Gitea 버전에 따라 지원하지 않을 수 있다. 실패하면 v3로 바꾼다.
- **`sudo` 동작 여부**: 러너 이미지에 따라 `sudo`가 없을 수 있다. 컨테이너가 root로 실행되면 `sudo`를 빼고 실행한다.
- **빌드 결과물은 Windows에서 꼭 실행해 본다.** 교차 컴파일이 성공해도 실행 확인은 별도로 필요하다.

## 작업 체크리스트

- [ ] Gitea 버전 확인 (Actions 활성화, upload-artifact 지원 버전)
- [ ] act_runner 등록, Ubuntu 이미지 라벨 설정
- [ ] `.github/workflows/build.yml` → `.gitea/workflows/build.yml` 로 위 초안 적용
- [ ] 저장소 변수 `MCL_SERVER_URL` 설정 (선택)
- [ ] 첫 빌드 실행, 실패한 단계 수정
- [ ] 결과 zip을 Windows에서 실행 확인
- [ ] GitHub 푸시 미러 설정
- [ ] `.github/workflows/` 삭제
