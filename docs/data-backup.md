# Как сохранить и перенести данные

Данные не хранятся в git: репозиторий остаётся лёгким (~0,4 МБ), а всё
скачанное лежит в `data/` и воспроизводится командами `fetch`/`bootstrap`.

## Что где лежит

| Папка | Что это | Объём | Нужно сохранять |
|---|---|---:|---|
| `data/raw` | скачанные архивы, OSM PBF и кэш GLO-30 | ~4,6 ГБ | да, чтобы не качать заново |
| `data/raw/glo30` | тайлы Copernicus GLO-30 (100 шт.) | ~3,6 ГБ | по желанию |
| `data/extracted` | распакованные HydroSHEDS/HydroRIVERS | ~1,7 ГБ | нет, пересоздаётся из raw |
| `data/processed` | KZ-растры DEM/DIR/ACC | ~0,4 ГБ | нет, пересчитывается |

Минимальный набор, который избавляет от повторной загрузки, — `data/raw`
без `glo30` (~1 ГБ). Если не хочется заново скачивать 3,6 ГБ тайлов GLO-30,
сохраняйте `data/raw` целиком.

## Вариант 1: скопировать на диск

```powershell
robocopy data D:\backup\hydrokz-data /E /Z /R:2
```

Восстановление:

```powershell
robocopy D:\backup\hydrokz-data data /E /Z
.\scripts\bootstrap.ps1
```

`bootstrap` увидит готовые файлы и пропустит скачивание.

## Вариант 2: архив с контрольной суммой

```powershell
# только скачанное, без GLO-30 (~1 ГБ)
.\scripts\backup-data.ps1 -WithoutGlo30

# всё скачанное, включая GLO-30 (~4,6 ГБ)
.\scripts\backup-data.ps1

# вообще всё: raw + extracted + processed (~6,7 ГБ)
.\scripts\backup-data.ps1 -Full
```

Архив и `.sha256` появятся в `backups/` (папка не коммитится).
Восстановление:

```powershell
.\scripts\restore-data.ps1 backups\hydrokz-data-YYYYMMDD-HHMM.tar
.\scripts\bootstrap.ps1
```

Скрипт проверяет SHA-256 перед распаковкой.

## Вариант 3: облако или GitHub Release

- GitHub Release asset: до 2 ГБ на файл. Для 4,6 ГБ разрежьте архив:
  `7z a -v1900m hydrokz-data.7z data` (нужен 7-Zip) и загрузите части.
  Восстановление: `7z x hydrokz-data.7z.001`.
- Git LFS: бесплатно 1 ГБ, для 4–6 ГБ невыгодно; лучше Release или внешнее
  хранилище (Яндекс Диск, Google Drive, S3/B2).
- В README репозитория можно указать ссылку на архив.

## База данных

`data/` — это не база. Результаты лежат в Docker-томе `hydrokz_pgdata`.
Чтобы сохранить их отдельно:

```powershell
docker compose exec -T db pg_dump -U hydrokz -d hydrokz > backups\hydrokz.sql
```

Восстановление:

```powershell
Get-Content backups\hydrokz.sql | docker compose exec -T db psql -U hydrokz -d hydrokz
```

Либо не сохранять БД вовсе: `bootstrap` пересоберёт её из `data/`.

## Что не нужно сохранять

- `target/` — артефакты сборки, пересобираются.
- `data/extracted` и `data/processed` — производные, пересоздаются.
- `.env` — локальные настройки; шаблон лежит в `.env.example`.
- `backups/` — сами архивы, в git не нужны.

## Проверка целостности

```powershell
Get-FileHash backups\hydrokz-data-*.tar -Algorithm SHA256
```

Сравните с содержимым соседнего `.sha256`. Для GLO-30 можно отдельно
посчитать хэши по тайлам, если нужен частичный ремонт кэша.
