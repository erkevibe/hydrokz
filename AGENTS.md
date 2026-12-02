# AGENTS.md

Правила и контекст для ИИ-агентов и разработчиков, работающих с HydroKZ.

## Что это

HydroKZ — локальный сервис скрининга створов ГЭС в Казахстане. Офлайн-пайплайн
на Rust строит гидросеть по DEM, генерирует и ранжирует створы, считает
водохранилища. Веб-слой на axum + Datastar + MapLibre показывает карту, список,
карточки и экспорт.

Статус: MVP M0–M6 завершён. Данные и БД воспроизводятся командами
`fetch`/`bootstrap`, в git их нет.

## Золотые правила

1. Не коммитить `data/`, `target/`, `.env`, дампы БД.
2. Не менять порядок пайплайна без обновления документации:
   `migrate → fetch → ingest → hydrology → candidates → score → refine → score → validate`.
3. Любая новая миграция требует пересборки `hydrokz-common`
   (`cargo clean -p hydrokz-common`), иначе `sqlx::migrate!` её не увидит.
4. Не хардкодить пути вне `Config` (`DATA_DIR`, `STATIC_DIR`, `DATABASE_URL`).
5. Не ломать переносимость: всё, что нужно для запуска, должно быть в
   `fetch`/`bootstrap` и документации.
6. Перед коммитом: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
   smoke-тест.
7. Не добавлять секреты в репозиторий.

## Быстрые команды

```powershell
docker compose up -d db
cargo run -p hydrokz-worker -- bootstrap --limit 500
cargo run -p hydrokz-worker -- bootstrap --limit 500 --refine
cargo run -p hydrokz-web
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```

```bash
./scripts/bootstrap.sh
./scripts/run.sh
```

## Карта репозитория

- `crates/common` — конфиг, PostGIS, миграции (`db.rs`).
- `crates/worker/src/fetch.rs` — скачивание и распаковка источников.
- `crates/worker/src/ingest/` — DEM, HydroRIVERS, OSM, ООПТ/плотины.
- `crates/worker/src/hydrology.rs` — напор, уклон, Q90.
- `crates/worker/src/candidates.rs` — створы, дедупликация, скоры.
- `crates/worker/src/refine.rs` — GLO-30, водохранилища.
- `crates/worker/src/score.rs` — ограничения и финальный скор.
- `crates/worker/src/validate.rs` — recall, отчёт.
- `crates/web/src/main.rs` — HTTP API, SSE, MVT.
- `templates/`, `static/` — UI.
- `migrations/` — схема; не редактировать применённые файлы, добавлять новые.
- `docs/` — документация; `AGENTS.md` — этот файл.
- `data/` — генерируемые данные (в git только `data/README.md`).

## Инварианты данных

- HydroSHEDS DEM/DIR/ACC: регионы EU+AS. Nodata: `-32768/32767`, DIR `255`,
  ACC `4294967295`. Часть LZW-тайлов EU не декодируется `tiff` 0.11 —
  пропускается с логом, в KZ-окно не попадает.
- HydroRIVERS: регионы `eu`, `as`, `si`. `ar` — североамериканская Арктика,
  для KZ не нужен. Дедупликация по `HYRIV_ID`.
- GLO-30: выше 50° пиксель 1,5″×1″, ниже — 1″. Сетка строится по нативному
  шагу; тайлы над Каспием могут отсутствовать.
- Q90 = `0.15·Q_mean` — допущение, не калибровка. Не выдавать за точное.
- Крупные реки: низконапорный класс с расчётным H=10 м; не заменять на 0.
- Refine не должен затирать существующий H кандидата нулём: fallback —
  `candidates.h_net_m`, затем `streams.head_5km_m`.
- ООПТ/плотины — OSM, не WDPA/GRanD. ООПТ штрафуют (эко-скор 25), а не
  исключают; плотины в 1 км дают `status='excluded'`.

## Скоринг

Веса по умолчанию: tech 0.35, econ 0.30, eco 0.20, social 0.15.
Пресеты: `balanced`, `maxPower`, `minImpact`, `grid`.
Компоненты 0–100, итог — взвешенная сумма без деления на 100.
Экономика: `0.5·exp(-d_grid/20)+0.3·exp(-d_road/30)+0.2·exp(-d_town/30)`.
Не менять формулы без обновления `docs/scoring.md` и пересчёта.

## Веб и Datastar

- Сигналы и параметры — camelCase (`minPower`, `maxGrid`, `includeProtected`,
  `preset`).
- `ReadSignals` брать как `Option<...>`, чтобы обычный GET не падал.
- `@get('/sse/results')` отправляет сигналы; сервер возвращает
  `PatchElements` + выполняет `window.hydrokzApplyFilters(...)`.
- Карта кандидатов — GeoJSON-источник; фильтрация идёт через
  `/api/candidates`. MVT остаётся для остальных слоёв.
- Не добавлять секреты/ключи карт: подложка OpenFreeMap без ключа.
- Миграции при старте веба — обязательная функция для переносимости.

## Подводные камни

- `sqlx::migrate!` встраивает файлы в бинарник: после новой миграции
  `cargo clean -p hydrokz-common`.
- Windows: `link.exe` требует VS Build Tools; PATH к cargo может не обновиться
  до перезапуска терминала.
- CDN HydroSHEDS нестабилен; `fetch` идемпотентен, повторный запуск безопасен.
- OSM PBF 227 МБ: парсинг требует 1–2 ГБ RAM.
- `ST_ClusterDBSCAN` и `ST_AsMVT` требуют PostGIS; не заменять на обычный
  PostgreSQL.
- Не запускать `candidates`/`bootstrap` параллельно: таблицы очищаются.
- Не коммитить исправления в `data/processed/*.f32` — они пересоздаются.

## Проверка перед сдачей

1. `cargo fmt --all`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `docker compose up -d db` + `cargo run -p hydrokz-worker -- migrate`
4. `scripts/smoke.ps1` (health, index, SSE)
5. `curl "http://127.0.0.1:8080/api/candidates?minPower=50&limit=5"` — есть фичи
6. `curl "http://127.0.0.1:8080/sse/site/<id>"` — карточка
7. `curl -I "http://127.0.0.1:8080/export.csv"` — 200, `text/csv`
8. `cargo run -p hydrokz-worker -- validate` — отчёт и recall

## Куда расширять

- Калибровка Q90 по GRDC — `hydrology.rs` + `docs/methodology.md`.
- WDPA/GRanD вместо OSM — `ingest/protected.rs` + `data-sources.md`.
- Новые пресеты/факторы — `score.rs`, `crates/web/src/main.rs`, `docs/scoring.md`.
- PMTiles/кэш тайлов — `crates/web`, `docs/architecture.md`.
- Авторизация/деплой — `crates/web`, `docker-compose.yml`.

## Лицензии

Код — MIT. Данные: HydroSHEDS CC-BY, Copernicus free, OSM ODbL, WDPA/GRanD free.
При публикации обязательна атрибуция.
