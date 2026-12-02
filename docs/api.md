# HTTP API

Базовый URL: `http://127.0.0.1:8080`. Авторизации нет; сервис локальный.
Все параметры фильтров — camelCase, как сигналы Datastar.

## Кандидаты

### `GET /api/candidates`

GeoJSON FeatureCollection.

| Параметр | Тип | Описание |
|---|---|---|
| `minPower` | number | минимальная мощность, МВт |
| `maxGrid` | number | максимальное расстояние до ЛЭП, км |
| `includeProtected` | bool | включать кандидатов в ООПТ (по умолчанию true) |
| `preset` | string | `balanced`, `maxPower`, `minImpact`, `grid` |
| `limit` | int | до 5000, по умолчанию 500 |

Пример:

```bash
curl "http://127.0.0.1:8080/api/candidates?minPower=50&maxGrid=10&preset=maxPower&limit=20"
```

Свойства: `id`, `p_inst_mw`, `p_firm_mw`, `h_net_m`, `q_design`, `q90`,
`e_gwh`, `reservoir_ha`, расстояния, `protected_overlap`, `score_total`,
`status`, `confidence`.

### `GET /api/site/{id}`

Краткая карточка кандидата.

### `GET /export.csv`, `GET /export.geojson`

Экспорт текущего среза (те же параметры, до 5000 строк).
`Content-Disposition: attachment`.

## SSE (Datastar)

### `GET /sse/results`

Читает сигналы `minPower`, `maxGrid`, `includeProtected`, `preset` и
возвращает патч списка + выполнение `window.hydrokzApplyFilters(...)`.
Без сигналов использует значения по умолчанию.

### `GET /sse/site/{id}`

Возвращает HTML-карточку и `window.hydrokzFocus(lon, lat)`.

Сигналы передаются Datastar в query-параметре `datastar` (JSON). При ручном
запросе нужен заголовок `Datastar-Request: true`, иначе сервер использует
значения по умолчанию:

```bash
curl -H "Datastar-Request: true" \
  "http://127.0.0.1:8080/sse/site/3982?datastar=%7B%22preset%22%3A%22balanced%22%7D"
```

## Служебные

| Метод | Описание |
|---|---|
| `GET /health` | статус и версия |
| `GET /api/stats` | счётчики слоёв |

## MVT

| Путь | Слой |
|---|---|
| `/tiles/streams/{z}/{x}/{y}` | реки |
| `/tiles/powerlines/{z}/{x}/{y}` | ЛЭП |
| `/tiles/roads/{z}/{x}/{y}` | дороги |
| `/tiles/settlements/{z}/{x}/{y}` | населённые пункты |
| `/tiles/candidates/{z}/{x}/{y}` | кандидаты |
| `/tiles/reservoirs/{z}/{x}/{y}` | водохранилища (10 м) |
| `/tiles/protected/{z}/{x}/{y}` | ООПТ |
| `/tiles/plants/{z}/{x}/{y}` | существующие ГЭС |

Ответ: `application/vnd.mapbox-vector-tile`.

## Ошибки

- `400` — не удалось разобрать сигналы/параметры.
- `404` — кандидат не найден.
- `500` — ошибка SQL.
- `503` — БД недоступна.
