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
