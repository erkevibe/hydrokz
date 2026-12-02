# HydroKZ

Сервис скрининга створов для ГЭС в Казахстане по открытым данным: гидрология по DEM,
инфраструктура, ограничения, ранжирование. Rust + Datastar + PostGIS + MapLibre.

## Статус

M0 завершён и проверен: workspace, схема PostGIS, миграции, веб-оболочка с картой,
рабочий Datastar SSE-цикл, `/health` с состоянием БД.

M2 завершён: 107 479 сегментов обогащены DEM-напором на 5-км окне,
Q90 и удельным стоком. Напор >30 м и Q≥1 м³/с — 1 951 сегмент;
>50 м и Q≥5 м³/с — 309; >100 м и Q≥10 м³/с — 21.
M3 — генерация и дедупликация кандидатов.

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

Смоук-проверка стека:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```

Полный стек в контейнерах:

```powershell
docker compose --profile full up --build
```

## Команды пайплайна

```powershell
cargo run -p hydrokz-worker -- ingest dem
cargo run -p hydrokz-worker -- ingest rivers
cargo run -p hydrokz-worker -- ingest osm
cargo run -p hydrokz-worker -- hydrology
cargo run -p hydrokz-worker -- candidates --limit 500
cargo run -p hydrokz-worker -- refine --top 200
cargo run -p hydrokz-worker -- score
cargo run -p hydrokz-worker -- validate
```

`ingest dem` собирает KZ-окно из тайлов EU+AS HydroSHEDS и пишет
`data/processed/kz_{dem,dir,acc}_15s.{f32,json}`. `ingest rivers` загружает
HydroRIVERS в `hydro.streams`. Ингест идемпотентен: таблица рек очищается,
растры перезаписываются.

## Данные и лицензии

HydroSHEDS/HydroATLAS (CC-BY), Copernicus DEM (free), OSM (ODbL), WDPA, GRanD, GRDC.
Атрибуция обязательна при публикации. Подробнее — `docs/data-sources.md`.

## Документация

- `docs/methodology.md` — гидрологический пайплайн и формулы.
- `docs/scoring.md` — критерии, веса, пресеты.
- `docs/data-sources.md` — источники, лицензии, объёмы.
- `docs/validation.md` — проверка на существующих ГЭС.
