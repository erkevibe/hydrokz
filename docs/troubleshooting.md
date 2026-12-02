# Troubleshooting

## `link.exe not found`

Установите Visual Studio Build Tools с workload C++:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Перезапустите терминал. Проверьте, что `rustc -vV` показывает
`host: x86_64-pc-windows-msvc`.

## Docker: `open //./pipe/dockerDesktopLinuxEngine`

Docker Desktop не запущен. Запустите его и дождитесь статуса Running.
На Linux: `sudo systemctl start docker`.

## `database is unavailable` / connection refused

```powershell
docker compose ps
docker compose logs db
docker compose exec -T db pg_isready -U hydrokz -d hydrokz
```

Проверьте `DATABASE_URL` в `.env`. Порт 5432 не должен быть занят другим
PostgreSQL.

## Миграции не применились после изменения SQL

`sqlx::migrate!` встраивает файлы при компиляции. После добавления миграции:

```powershell
cargo clean -p hydrokz-common
cargo build -p hydrokz-worker -p hydrokz-web
```

Веб применяет миграции при старте, но только те, что попали в бинарник.

## Медленно качаются HydroSHEDS

CDN периодически отдаёт 50–100 КБ/с. `fetch` можно прервать и запустить снова:
скачанные файлы пропускаются. Если файл повреждён, удалите его из `data/raw`
и повторите.

## GLO-30: `paint ...` или отсутствующие тайлы

- Над Каспием и некоторыми равнинными квадратами тайлы могут отсутствовать.
  Это не фатально: кандидат остаётся с оценкой 15″.
- Выше 50° GLO-30 использует пиксель 1,5″×1″; код это учитывает.
- Удалите повреждённый тайл из `data/raw/glo30/<tile>` и повторите `refine`.

## Нет рек западнее 57°E или в Иртышском бассейне

Нужны регионы HydroRIVERS `eu` и `si`, а не только `as`. Проверьте
`data/extracted/HydroRIVERS_v10_{eu,as,si}_shp`. `fetch` скачивает все три.

## Recall низкий / крупные ГЭС не находятся

Крупные ГЭС стоят на водохранилищах, где естественный напор за 5 км близок
к нулю. Для них работает низконапорный класс с расчётным H=10 м.
Смотрите `docs/validation.md`.

## Порт 8080 занят

```powershell
Get-NetTCPConnection -LocalPort 8080
```

Остановите процесс или задайте `BIND_ADDR=127.0.0.1:8081` в `.env`.

## Кириллица в консоли Windows

Вывод логов может выглядеть как `D?D...` — это кодировка консоли, не данных.
В браузере и файлах UTF-8 корректен. Для консоли:

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
```

## Полный сброс

```powershell
docker compose down -v
Remove-Item data -Recurse -Force
cargo run -p hydrokz-worker -- bootstrap --limit 500
```

`down -v` удаляет том БД. `data/` пересоздастся через `fetch`.

## Проверка после изменений

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```
