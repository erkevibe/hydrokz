# HydroKZ v0.1.0

Первый публичный релиз: скрининг створов ГЭС в Казахстане по открытым данным.
Автор — DigitalEgizLab.

## Что внутри

- Гидросеть Казахстана: 259 053 русла HydroRIVERS (EU+AS+SI).
- 979 кандидатов после дедупликации, 145 ООПТ, 1 078 плотин.
- DEM 15″ и уточнение топ-200 на Copernicus GLO-30.
- Сценарии водохранилищ 5/10/20/40 м.
- Карта, фильтры, пресеты весов, карточки створов, экспорт CSV/GeoJSON.
- Пайплайн, воспроизводимый командами `fetch` и `bootstrap`.

## Быстрый старт

```powershell
git clone https://github.com/erkevibe/hydrokz.git
cd hydrokz
.\scripts\bootstrap.ps1
.\scripts\run.ps1
```

Linux/macOS:

```bash
git clone https://github.com/erkevibe/hydrokz.git
cd hydrokz
./scripts/bootstrap.sh
./scripts/run.sh
```

Приложение: http://127.0.0.1:8080
Презентация: https://erkevibe.github.io/hydrokz/
Инструкция: [docs/user-guide.md](docs/user-guide.md)

## Валидация

- Recall@50 — 4/6, @200 — 5/6, @500 — 5/6 по шести эталонным ГЭС.
- В топ-50 нет кандидатов внутри ООПТ.
- Полный отчёт: [docs/validation-report.md](docs/validation-report.md).

## Ограничения

- Q90 = 0,15·Q_mean до калибровки по GRDC.
- ООПТ и плотины — OSM, не WDPA/GRanD.
- Низконапорный класс: расчётный напор 10 м.
- Водохранилище — BFS-оценка, полигон по выпуклой оболочке.
- Нет авторизации; сервис локальный.

## Лицензия

Код — MIT. Данные: HydroSHEDS CC-BY, Copernicus free, OSM ODbL.
