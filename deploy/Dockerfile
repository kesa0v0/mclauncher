# mcl-server 이미지: 배포 파일 서빙 + 관리자 웹 화면 (+ mcl-pack CLI 포함)
# 빌드: 저장소 루트에서  docker build -f deploy/Dockerfile -t mclauncher-server .

FROM node:22-bookworm-slim AS ui
WORKDIR /ui
COPY crates/mcl-server/ui/package.json crates/mcl-server/ui/package-lock.json ./
RUN npm ci
COPY crates/mcl-server/ui/ ./
RUN npm run build

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release -p mcl-server -p mcl-pack

# ureq(rustls)가 webpki-roots 인증서를 내장하므로 ca-certificates 설치가 필요 없다
FROM debian:bookworm-slim
COPY --from=build /src/target/release/mcl-server /src/target/release/mcl-pack /usr/local/bin/
COPY --from=ui /ui/dist /app/ui
ENV MCL_PUBLIC_DIR=/srv/public \
    MCL_PACKS_DIR=/srv/packs \
    MCL_UI_DIR=/app/ui \
    MCL_LISTEN=0.0.0.0:8080
EXPOSE 8080
CMD ["mcl-server"]
