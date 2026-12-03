# HydroKZ

[![CI](https://github.com/erkevibe/hydrokz/actions/workflows/ci.yml/badge.svg)](https://github.com/erkevibe/hydrokz/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.89%2B-orange.svg)](https://www.rust-lang.org/)

**Демо:** [презентация](https://erkevibe.github.io/hydrokz/) · [релизы](https://github.com/erkevibe/hydrokz/releases) · [инструкция](docs/user-guide.md)

Сервис скрининга створов для ГЭС в Казахстане по открытым данным: DEM-гидрология,
расход, напор, инфраструктура, ООПТ и ранжирование. Rust + Datastar + PostGIS + MapLibre.

Автор проекта: DigitalEgizLab.

## Статус

MVP завершён (M0–M6): национальная гидросеть, ≈980 кандидатов, 145 ООПТ,
1 078 плотин, сценарии водохранилищ, фильтры, карточки, экспорт.
Recall@500 по шести эталонным ГЭС — 5/6. Подробности — `docs/validation-report.md`.

## Что умеет

- Находит створы по DEM: напор за 5 км, уклон, расход, Q90, мощность, выработка.
- Учитывает ЛЭП, дороги, населённые пункты, ООПТ и существующие плотины.
- Ранжирует по пресетам весов: сбалансированный, максимум мощности,
  минимум воздействия, близость к сети.
- Показывает карту, список, карточку створа и сценарии водохранилища 5/10/20/40 м.
- Экспортирует CSV и GeoJSON.

## Стек

Rust 1.89+ (axum, sqlx, tiff, shapefile, osmpbfreader, zip), Datastar 1.0,
PostGIS 16/3.4, MapLibre GL JS, Docker Compose.

## Требования

- Windows 10/11 с WSL2 или Linux/macOS.
- Rust (rustup) и линковщик: на Windows — Visual Studio Build Tools с C++.
- Docker Desktop / Docker Engine с Linux-контейнерами.
- Свободно 10–15 ГБ на диске (исходники, распаковка, GLO-30, target).
- 8 ГБ RAM минимум, 16 ГБ рекомендуется.
- Интернет: HydroSHEDS, Copernicus DEM, Geofabrik.

## Быстрый старт на новом ПК

### Windows

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Docker.DockerDesktop -e
```

Перезапустить терминал, проверить `rustc --version`, `docker --version`.
Затем из папки проекта:

```powershell
Copy-Item .env.example .env
docker compose up -d db
cargo run -p hydrokz-worker -- bootstrap --limit 500
cargo run -p hydrokz-web
```

Или одной командой:

```powershell
.\scripts\bootstrap.ps1
.\scripts\run.ps1
```

`bootstrap` скачивает и распаковывает исходники, применяет миграции, строит
гидросеть, генерирует кандидатов и считает скоры. Это занимает 15–30 минут
(без GLO-30). Для водохранилищ добавьте `-Refine` / `--refine`: +10–20 минут
и ~1,5 ГБ тайлов Copernicus.

### Linux/macOS

```bash
docker compose up -d db
cargo run -p hydrokz-worker -- bootstrap --limit 500
cargo run -p hydrokz-web
```

Или `./scripts/bootstrap.sh` и `./scripts/run.sh` (при отсутствии exec-бита:
`bash scripts/bootstrap.sh`).

Открыть http://127.0.0.1:8080.

## Что делает bootstrap

1. Применяет миграции PostGIS.
2. Скачивает HydroSHEDS DEM/DIR/ACC (EU+AS), HydroRIVERS (EU+AS+SI),
   OSM-экстракт Казахстана и распаковывает их в `data/`.
3. Собирает KZ-растр 15″ и загружает слои в PostGIS.
4. Считает напор/уклон/Q90 по сети.
5. Генерирует и дедуплицирует кандидатов, считает расстояния и скоры.
6. Пишет отчёт валидации.

`bootstrap` идемпотентен: уже скачанные файлы пропускаются, таблицы
перезаписываются. Для полного пересчёта удалите `data/` и выполните заново.

## Запуск

```powershell
docker compose up -d db
cargo run -p hydrokz-web
```

Полный стек в контейнерах (веб сам применяет миграции):

```powershell
docker compose --profile full up --build
```

## Данные и перенос

- `data/` не хранится в git: это ~4–6 ГБ исходников, распаковки и кэша GLO-30.
  Как сохранить/перенести без повторной загрузки — `docs/data-backup.md`
  и скрипты `scripts/backup-data.ps1` / `restore-data.ps1`.
- База в Docker-томе `hydrokz_pgdata`; на новом ПК её проще пересоздать
  через `bootstrap`.
- Чтобы не скачивать данные повторно, скопируйте папку `data/` рядом с репозиторием.
- Перенос БД дампом:

```powershell
docker compose exec -T db pg_dump -U hydrokz -d hydrokz > hydrokz.sql
Get-Content hydrokz.sql | docker compose exec -T db psql -U hydrokz -d hydrokz
```

## Команды пайплайна

```powershell
cargo run -p hydrokz-worker -- migrate
cargo run -p hydrokz-worker -- fetch
cargo run -p hydrokz-worker -- ingest dem
cargo run -p hydrokz-worker -- ingest rivers
cargo run -p hydrokz-worker -- ingest osm
cargo run -p hydrokz-worker -- ingest protected
cargo run -p hydrokz-worker -- hydrology
cargo run -p hydrokz-worker -- candidates --limit 500
cargo run -p hydrokz-worker -- refine --top 200
cargo run -p hydrokz-worker -- score
cargo run -p hydrokz-worker -- validate
```

## Презентация

`static/presentation.html` — 5 слайдов, автор DigitalEgizLab. Открывается
напрямую в браузере (файл самодостаточен) или по `/static/presentation.html`.
Навигация: стрелки, пробел, точки внизу, свайп; печать в PDF — через Ctrl+P.

## Документация

- `docs/user-guide.md` — инструкция пользователя: экран, фильтры, карточки,
  примеры.
- `docs/setup.md` — установка и запуск на Windows/Linux/macOS.
- `docs/architecture.md` — устройство, данные, алгоритмы, схема БД.
- `docs/api.md` — HTTP API и MVT.
- `docs/methodology.md` — гидрология и генерация створов.
- `docs/scoring.md` — веса, фильтры, пресеты.
- `docs/data-sources.md` — источники, лицензии, особенности.
- `docs/validation.md` — методика и результаты проверки.
- `docs/troubleshooting.md` — типовые ошибки.
- `CHANGELOG.md` — история версий.
- `AGENTS.md` — правила для ИИ-агентов и разработчиков.

## Ограничения

- Q90 = 0,15·Q_mean до калибровки по GRDC.
- ООПТ и плотины — из OSM, не WDPA/GRanD; ООПТ штрафуют, а не исключают.
- Низконапорный класс использует расчётный напор 10 м.
- Водохранилища — BFS-оценка, полигон по выпуклой оболочке.
- Нет авторизации: сервис рассчитан на локальный запуск.

## Лицензии данных

HydroSHEDS/HydroATLAS — CC-BY (WWF), Copernicus DEM — ESA (free),
OSM — ODbL (© OpenStreetMap contributors), WDPA/GRanD — свободные,
GRDC — по регистрации. Атрибуция обязательна при публикации.

## Лицензия кода

MIT, см. `LICENSE`.
