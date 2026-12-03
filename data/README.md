# data/

Рабочая папка с исходными и производными данными. В git не попадает
(кроме этого файла).

```
data/
  raw/        скачанные архивы и OSM PBF
  extracted/  распакованные HydroSHEDS и HydroRIVERS
  processed/  kz_dem_15s, kz_dir_15s, kz_acc_15s (сырые f32 + json)
  raw/glo30/  кэш тайлов Copernicus GLO-30 после refine
```

Всё создаётся командами:

```powershell
cargo run -p hydrokz-worker -- fetch
cargo run -p hydrokz-worker -- bootstrap --limit 500
cargo run -p hydrokz-worker -- refine --top 200
```

Удалить и пересоздать можно в любой момент: `Remove-Item data -Recurse`.

## Как сохранить

`data/raw` — это скачанное; `data/extracted` и `data/processed` — производные,
их можно пересоздать. Для архива с контрольной суммой:

```powershell
.\scripts\backup-data.ps1
.\scripts\backup-data.ps1 -WithoutGlo30
```

Подробно — `docs/data-backup.md`.
