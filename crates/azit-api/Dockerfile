# syntax=docker/dockerfile:1
# 빌드 컨텍스트는 레포 루트입니다: docker build -f crates/azit-api/Dockerfile .

FROM rust:1-slim-trixie AS build
WORKDIR /src
# 쿼리 검사는 .sqlx/ 오프라인 데이터로 하므로 빌드에 DB가 필요 없습니다.
ENV SQLX_OFFLINE=true
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p azit-api \
    && cp target/release/azit-api /azit-api

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /azit-api /usr/local/bin/azit-api
# 운영 설정 기본값입니다. 바꾸려면 이 경로에 파일을 마운트합니다.
COPY crates/azit-api/defaults.toml /etc/azit/defaults.toml
ENV AZIT_INTERNAL_ADDR=0.0.0.0:8081
ENV AZIT_SETTINGS_DEFAULTS=/etc/azit/defaults.toml
EXPOSE 8081
ENTRYPOINT ["/usr/local/bin/azit-api"]
