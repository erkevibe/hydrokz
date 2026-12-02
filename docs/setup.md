# Установка и запуск

Проверено на Windows 11 и Linux. Проект рассчитан на локальный запуск:
PostGIS в Docker, приложение — `cargo run`.

## 1. Windows

### 1.1 Rust и линковщик

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Закройте и откройте терминал. Проверка:

```powershell
rustc --version
cargo --version
```

Если `cargo build` падает с `link.exe not found`, значит Build Tools
установлены без C++ — переустановите с workload `VCTools`.

### 1.2 Docker

```powershell
winget install --id Docker.DockerDesktop -e
```

Запустите Docker Desktop, дождитесь статуса Running. Нужны Linux-контейнеры
(WSL2). Проверка:

```powershell
docker version
docker compose version
```

### 1.3 Проект

```powershell
cd C:\путь\к\geo
Copy-Item .env.example .env
docker compose up -d db
```

Дождитесь готовности БД:

```powershell
docker compose exec -T db pg_isready -U hydrokz -d hydrokz
```

### 1.4 Данные и пайплайн

```powershell
cargo run -p hydrokz-worker -- bootstrap --limit 500
```

С `--refine` дополнительно скачиваются тайлы Copernicus GLO-30 для топ-200
и считаются водохранилища:

```powershell
cargo run -p hydrokz-worker -- bootstrap --limit 500 --refine
```

Либо скриптом:

```powershell
.\scripts\bootstrap.ps1
.\scripts\bootstrap.ps1 -Refine
```

### 1.5 Запуск

```powershell
cargo run -p hydrokz-web
```

Откройте http://127.0.0.1:8080.

## 2. Linux

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"

# системные зависимости для линковки
sudo apt update
sudo apt install -y build-essential pkg-config curl

# Docker Engine + compose plugin (инструкция для вашего дистрибутива)
docker compose version
```

Далее:

```bash
cp .env.example .env
docker compose up -d db
until docker compose exec -T db pg_isready -U hydrokz -d hydrokz; do sleep 2; done
cargo run -p hydrokz-worker -- bootstrap --limit 500
cargo run -p hydrokz-web
```

Или `./scripts/bootstrap.sh` и `./scripts/run.sh`.

На Unix при переносе через ZIP/git без exec-бита используйте
`bash scripts/bootstrap.sh` или выполните `chmod +x scripts/*.sh`.

## 3. macOS

```bash
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
brew install --cask docker
```

Запустите Docker Desktop, затем команды из раздела Linux.

## 4. Проверка

```powershell
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```

Или вручную:

```powershell
curl http://127.0.0.1:8080/health
curl http://127.0.0.1:8080/api/stats
```

Ожидаемо: `db: up`, десятки тысяч рек, сотни кандидатов.

## 5. Перенос на другой ПК

Переносится только код и `Cargo.lock` (репозиторий). Данные и БД — нет.

Вариант А (рекомендуется): на новом ПК выполнить `bootstrap`.

Вариант Б: скопировать папку `data/` (3–4 ГБ), чтобы не скачивать исходники,
и выполнить `bootstrap` — он пропустит существующие файлы.

Вариант В: перенести дамп БД:

```powershell
# на старом ПК
docker compose exec -T db pg_dump -U hydrokz -d hydrokz > hydrokz.sql

# на новом
Get-Content hydrokz.sql | docker compose exec -T db psql -U hydrokz -d hydrokz
```

После восстановления дампа `bootstrap` не обязателен, но `cargo run -p hydrokz-web`
применит миграции автоматически.

## 6. Ресурсы и время

| Этап | Диск | Время |
|---|---:|---:|
| Сборка Rust | 2–3 ГБ target | 2–5 мин |
| fetch (архивы) | ~1,1 ГБ | 5–30 мин |
| распаковка | ~2 ГБ | 2–5 мин |
| bootstrap без refine | +БД ~1 ГБ | 15–30 мин |
| refine GLO-30 | +1–2 ГБ | 10–20 мин |

RAM: 8 ГБ минимум, 16 ГБ рекомендуется (OSM PBF и DEM в памяти).

## 7. Без Docker

Нужен локальный PostgreSQL 16 + PostGIS 3.4. Создайте БД и пользователя,
пропишите `DATABASE_URL` в `.env`, затем `cargo run -p hydrokz-worker -- migrate`
и пайплайн. Остальные шаги те же.

## 8. Порты и доступы

- Веб: `127.0.0.1:8080` (`BIND_ADDR`).
- PostGIS: `localhost:5432`, пользователь/пароль/БД `hydrokz` (только локально).
- Смените пароль в `docker-compose.yml` и `.env` перед публикацией.
