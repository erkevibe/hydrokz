# Источники данных

| Слой | Источник | Лицензия | Использование |
|---|---|---|---|
| DEM 15″ | HydroSHEDS | CC-BY | flow direction, accumulation |
| DEM 30 м | Copernicus GLO-30 | free | уточнение створов |
| Реки и атрибуты | HydroRIVERS, HydroATLAS | CC-BY | расход, равнины |
| Гидропосты | GRDC | регистрация | валидация |
| ЛЭП, дороги, НП | OSM / Geofabrik | ODbL | экономика |
| ООПТ | WDPA | free | ограничения |
| Плотины | GRanD | free | валидация |
| Сейсмика | GSHAP / ESRM20 | free | риск |

## Правила

- Атрибуция OSM: «© OpenStreetMap contributors».
- HydroSHEDS/HydroATLAS: указывать WWF и версию набора.
- Copernicus DEM: указывать ESA и версию.
- Скачанные слои складывать в `data/` (не коммитится), с манифестом версий
  в `data/manifest.json`.

## Фактические URL (проверены 2026-12-02)

```
https://data.hydrosheds.org/file/hydrosheds-v1-dem/hyd_eu_dem_15s.zip
https://data.hydrosheds.org/file/hydrosheds-v1-dem/hyd_as_dem_15s.zip
https://data.hydrosheds.org/file/hydrosheds-v1-dir/hyd_eu_dir_15s.zip
https://data.hydrosheds.org/file/hydrosheds-v1-dir/hyd_as_dir_15s.zip
https://data.hydrosheds.org/file/hydrosheds-v1-acc/hyd_eu_acc_15s.zip
https://data.hydrosheds.org/file/hydrosheds-v1-acc/hyd_as_acc_15s.zip
https://data.hydrosheds.org/file/HydroRIVERS/HydroRIVERS_v10_as_shp.zip
https://data.hydrosheds.org/file/hydrobasins/standard/hybas_as_lev12_v1c.zip
https://download.geofabrik.de/asia/kazakhstan-latest.osm.pbf
```

## Особенности HydroSHEDS

- Команда `cargo run -p hydrokz-worker -- fetch` скачивает и распаковывает
  перечисленные ниже наборы; повторный запуск пропускает готовые файлы.
- Регион `as` покрывает 57–152°E, 0–57°N; западный Казахстан (46–57°E)
  берётся из тайла `eu` (25°W–70°E, 12–84°N). KZ-растр собирается мозаикой EU+AS.
- Для HydroRIVERS Казахстан покрывают три региона: `eu` (запад, Урал),
  `as` (центр и восток) и `si` (Иртыш/Обь). Регион `ar` — североамериканская
  Арктика, для KZ не нужен.
- Первичная загрузка только `as` дала пробел западнее 57,6°E и в Иртышском
  бассейне; это выявила валидация по существующим ГЭС, после чего ингест
  переведён на EU+AS+SI с дедупликацией по `HYRIV_ID`.
- Значения «нет данных»: DEM `-32768` и `32767`, DIR `255`, ACC `4294967295`.
  При ингесте они маскируются.
- Часть LZW-тайлов EU не декодируется библиотекой `tiff` 0.11
  («no lzw end code found»). Недостающие тайлы считаются и логируются;
  в окно Казахстана они не попадали (31 тайл на продукт, вне пересечения).

