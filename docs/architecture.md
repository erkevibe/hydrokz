# Архитектура

## Компоненты

```
worker (Rust CLI)                         web (Rust, axum + Datastar)
  fetch -> ingest -> hydrology              HTML/SSE, GeoJSON, MVT
  -> candidates -> score -> refine          |
  -> validate                               |
        |                                   |
        +------------> PostGIS <-------------+
                         |
                 MapLibre (браузер)
```

- `crates/common` — конфиг, подключение к PostGIS, встроенные миграции.
- `crates/worker` — офлайн-пайплайн, CLI.
- `crates/web` — сервер, Datastar SSE, API, MVT, статика.
- `migrations/` — схема PostGIS.
- `static/`, `templates/` — интерфейс.

## Пайплайн

1. `fetch` — скачивание и распаковка HydroSHEDS (DEM/DIR/ACC EU+AS),
   HydroRIVERS (EU+AS+SI), OSM PBF.
2. `ingest dem` — мозаика KZ-окна 15″ в `data/processed/kz_{dem,dir,acc}_15s`.
3. `ingest rivers` — HydroRIVERS в `hydro.streams` с топологией.
4. `ingest osm` — ЛЭП, дороги, населённые пункты.
5. `ingest protected` — ООПТ, плотины, ГЭС (второй проход OSM).
6. `hydrology` — напор 5 км, уклон, Q90, удельный сток.
7. `candidates` — створы, дедупликация, расстояния, скоры.
8. `refine` — GLO-30, точный напор, BFS-водохранилища.
9. `score` — ограничения и финальный скор.
10. `validate` — recall по эталонным ГЭС.

## Схема БД (основное)

- `hydro.streams` — русла, расход, напор, уклон, топология.
- `sites.candidates` — створы и метрики.
- `sites.reservoirs` — сценарии 5/10/20/40 м.
- `ref.powerlines/roads/settlements/protected_areas/dams_existing/hydro_plants`.
- `etl.runs` — журнал запусков.

## Алгоритмы

- DEM: мозаика тайлов, маски nodata (`-32768/32767`, `255`, `2³²`).
- Напор: сэмплирование DEM по концам русла и downstream-обход до 5 км
  с интерполяцией по длине.
- Q90: `0.15·Q_mean` (допущение).
- Кандидаты: фильтр `H≥30`, `Q≥1`, площадь ≥50 км²; низконапорный класс
  для крупных рек (`Q≥50`, площадь ≥1000, расчётный H=10 м) с отбором
  по ячейкам 0,25°.
- Дедупликация: `ST_ClusterDBSCAN` eps 0,02°.
- Скор: технический, экономический, экологический, социальный; пресеты.
- GLO-30: нативные пиксели (включая 1,5″×1″ выше 50°), BFS-заливка,
  выпуклая оболочка, площадь/объём.
- ООПТ: отношения OSM полигонизуются через `ST_Polygonize`.

## Веб

- `/` — серверный HTML со стартовым списком.
- `/sse/results`, `/sse/site/{id}` — Datastar SSE.
- `/api/candidates`, `/api/site/{id}`, `/export.csv`, `/export.geojson`.
- `/tiles/*` — MVT из PostGIS (`ST_AsMVT`).
- Авторизации нет, сервис локальный.

## Конфигурация

Переменные: `DATABASE_URL`, `BIND_ADDR`, `DATA_DIR`, `STATIC_DIR`, `RUST_LOG`.
Секретов в коде нет. Пароль БД задан в `docker-compose.yml` и `.env.example`.

## Масштабирование

- Тайлы уже генерируются на лету; при росте нагрузки — PMTiles/кэш.
- Пайплайн можно распараллелить по регионам/бассейнам.
- Для продакшена: reverse proxy, TLS, авторизация, отдельный read-only API.
