# 운영 배포 (Docker Compose)

api·봇·PostgreSQL을 `compose.yml` 하나로 관리한다. 이미지는 main에 머지될 때 GHCR(`ghcr.io/azit-hq/azit-api`, `azit-bot`)에 올라간다(linux/arm64).

## 처음 한 번

```sh
cd deploy
cp postgres.env.example postgres.env
cp api.env.example api.env
cp bot.env.example bot.env
chmod 600 *.env
```

- `<db_password>`, `<service_key>`는 각각 `openssl rand -hex 32`로 만든다. 같은 이름의 자리표시자는 같은 값으로 채운다.
- 서비스마다 env 파일이 따로라서 봇은 DB 비밀번호를 모른다.

## 실행·업데이트

```sh
docker compose pull
docker compose up -d --wait
docker compose logs -f api bot
```

- 특정 버전으로 고정·롤백: `AZIT_TAG=sha-<커밋7자리> docker compose up -d`
- 마이그레이션은 api가 시작할 때 적용한다.
- 로컬에서 이미지를 직접 빌드: `docker compose up -d --build`

## 네트워크

- `db`: postgres ↔ api만. 외부로 나가지 않는다.
- `internal`: api ↔ 봇. api의 8081 포트는 이 네트워크 안에서만 열리고 호스트에 공개하지 않는다.
- `egress`: 봇이 Discord에 접속하는 용도.

## 백업

```sh
docker compose exec -T postgres pg_dump -U azit -Fc azit > azit-$(date +%F).dump
```
