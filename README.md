# HydroKZ

Сервис скрининга створов для ГЭС в Казахстане по открытым данным: гидрология по DEM,
инфраструктура, ограничения, ранжирование. Rust + Datastar + PostGIS + MapLibre.

## Статус

M0 завершён: workspace, схема БД, веб-оболочка с картой и проверкой Datastar SSE.
M1–M6 — в работе (см. `docs/methodology.md`).

## Структура

```
crates/common   конфиг, подключение к PostGIS, миграции
crates/worker   офлайн-пайплайн: ingest, hydrology, candidates, refine, score, validate
crates/web      axum + Datastar, SSE, статика, карта
migrations/     схема PostGIS
templates/      HTML-оболочка
static/         JS/CSS
docs/           методика, данные, скоринг, валидация
```

## Быстрый старт

Требования: Docker, Rust 1.89+ (в проекте `rust-toolchain.toml`), MSVC Build Tools на Windows.

```powershell
Copy-Item .env.example .env
docker compose up -d db
cargo run -p hydrokz-worker -- migrate
cargo run -p hydrokz-web
```

Открыть http://127.0.0.1:8080. Кнопка «Проверить бэкенд» прогоняет Datastar SSE-цикл,
индикатор внизу показывает состояние БД.

Полный стек в контейнерах:

```powershell
docker compose --profile full up --build
```

## Команды пайплайна

```powershell
cargo run -p hydrokz-worker -- ingest all
cargo run -p hydrokz-worker -- hydrology
cargo run -p hydrokz-worker -- candidates --limit 500
cargo run -p hydrokz-worker -- refine --top 200
cargo run -p hydrokz-worker -- score
cargo run -p hydrokz-worker -- validate
```

## Данные и лицензии

HydroSHEDS/HydroATLAS (CC-BY), Copernicus DEM (free), OSM (ODbL), WDPA, GRanD, GRDC.
Атрибуция обязательна при публикации. Подробнее — `docs/data-sources.md`.

## Документация

- `docs/methodology.md` — гидрологический пайплайн и формулы.
- `docs/scoring.md` — критерии, веса, пресеты.
- `docs/data-sources.md` — источники, лицензии, объёмы.
- `docs/validation.md` — проверка на существующих ГЭС.
