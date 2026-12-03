const statusText = document.getElementById("status-text");
const statusDot = document.querySelector("#status .dot");
const statsLine = document.getElementById("stats-line");

window.hydrokzLastFilters = {};

async function checkHealth() {
  try {
    const response = await fetch("/health", { headers: { accept: "application/json" } });
    const data = await response.json();
    if (data.db === "up") {
      statusText.textContent = `БД на связи · v${data.version}`;
      statusDot.classList.remove("warn");
      statusDot.classList.add("ok");
    } else {
      statusText.textContent = "БД недоступна · деградированный режим";
      statusDot.classList.remove("ok");
      statusDot.classList.add("warn");
    }
  } catch {
    statusText.textContent = "бэкенд недоступен";
    statusDot.classList.remove("ok");
    statusDot.classList.add("warn");
  }
}

async function refreshStats() {
  try {
    const response = await fetch("/api/stats", { headers: { accept: "application/json" } });
    const data = await response.json();
    if (data.db === "up" && statsLine) {
      const streams = Number(data.streams || 0).toLocaleString("ru-RU");
      const candidates = Number(data.candidates || 0).toLocaleString("ru-RU");
      const powerlines = Number(data.powerlines || 0).toLocaleString("ru-RU");
      const protectedAreas = Number(data.protected_areas || 0).toLocaleString("ru-RU");
      statsLine.textContent = `${streams} рек · ${powerlines} ЛЭП · ${protectedAreas} ООПТ · ${candidates} кандидатов`;
    }
  } catch {
    /* keep placeholder */
  }
}

window.hydrokzApplyFilters = async function (filters) {
  const clean = {};
  for (const [key, value] of Object.entries(filters || {})) {
    if (value !== null && value !== undefined && value !== "") clean[key] = value;
  }
  window.hydrokzLastFilters = clean;
  const query = new URLSearchParams(clean);
  try {
    const response = await fetch("/api/candidates?" + query.toString());
    if (!response.ok) return;
    const data = await response.json();
    const map = window.hydrokzMap;
    const source = map && map.getSource("candidates");
    if (source) source.setData(data);
  } catch {
    /* ignore transient network errors */
  }
};

window.hydrokzFocus = function (lon, lat) {
  if (!window.hydrokzMap) return;
  window.hydrokzMap.flyTo({ center: [lon, lat], zoom: 10, duration: 900 });
};

window.hydrokzExport = function (format) {
  const query = new URLSearchParams(window.hydrokzLastFilters || {});
  window.open(`/export.${format}?${query.toString()}`, "_blank");
};

checkHealth();
refreshStats();
setInterval(checkHealth, 15000);
setInterval(refreshStats, 30000);

try {
  const map = new maplibregl.Map({
    container: "map",
    style: "https://tiles.openfreemap.org/styles/liberty",
    center: [68.0, 48.0],
    zoom: 4,
    attributionControl: { compact: true },
  });

  map.addControl(new maplibregl.NavigationControl({ visualizePitch: true }), "top-right");
  map.addControl(new maplibregl.ScaleControl({ unit: "metric" }), "bottom-right");

  map.on("load", () => {
    map.fitBounds(
      [
        [46.4, 40.5],
        [87.4, 55.5],
      ],
      { padding: 24, duration: 0 }
    );

    map.addSource("streams", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/streams/{z}/{x}/{y}`],
      minzoom: 4,
      maxzoom: 12,
    });

    map.addLayer({
      id: "streams",
      type: "line",
      source: "streams",
      "source-layer": "streams",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": [
          "interpolate",
          ["linear"],
          ["coalesce", ["get", "q_mean"], 0],
          0,
          "#2a4a60",
          5,
          "#2f7391",
          50,
          "#37a6c4",
          500,
          "#7fe3d5",
        ],
        "line-width": [
          "interpolate",
          ["linear"],
          ["zoom"],
          4,
          0.5,
          7,
          1.0,
          10,
          1.8,
          12,
          2.6,
        ],
        "line-opacity": 0.9,
      },
    });

    map.addSource("protected", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/protected/{z}/{x}/{y}`],
      minzoom: 4,
      maxzoom: 12,
    });

    map.addLayer({
      id: "protected",
      type: "fill",
      source: "protected",
      "source-layer": "protected",
      paint: {
        "fill-color": "#d9534f",
        "fill-opacity": 0.08,
        "fill-outline-color": "#d9534f",
      },
    });

    map.addSource("reservoirs", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/reservoirs/{z}/{x}/{y}`],
      minzoom: 5,
      maxzoom: 14,
    });

    map.addLayer({
      id: "reservoirs",
      type: "fill",
      source: "reservoirs",
      "source-layer": "reservoirs",
      paint: {
        "fill-color": "#3a9bd1",
        "fill-opacity": 0.35,
        "fill-outline-color": "#7fd1e8",
      },
    });

    map.addSource("powerlines", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/powerlines/{z}/{x}/{y}`],
      minzoom: 4,
      maxzoom: 12,
    });

    map.addLayer({
      id: "powerlines",
      type: "line",
      source: "powerlines",
      "source-layer": "powerlines",
      layout: { "line-cap": "round", "line-join": "round" },
      paint: {
        "line-color": "#e0a458",
        "line-width": [
          "interpolate",
          ["linear"],
          ["zoom"],
          4,
          0.4,
          8,
          0.9,
          12,
          1.6,
        ],
        "line-opacity": 0.8,
      },
    });

    map.addSource("settlements", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/settlements/{z}/{x}/{y}`],
      minzoom: 5,
      maxzoom: 12,
    });

    map.addLayer({
      id: "settlements",
      type: "circle",
      source: "settlements",
      "source-layer": "settlements",
      minzoom: 5,
      paint: {
        "circle-radius": [
          "interpolate",
          ["linear"],
          ["zoom"],
          5,
          2,
          10,
          4.5,
        ],
        "circle-color": "#cfe0ee",
        "circle-opacity": 0.45,
        "circle-stroke-width": 1,
        "circle-stroke-color": "#0b1117",
      },
    });

    map.addLayer({
      id: "settlement-labels",
      type: "symbol",
      source: "settlements",
      "source-layer": "settlements",
      minzoom: 7,
      layout: {
        "text-field": ["coalesce", ["get", "name"], ""],
        "text-size": [
          "interpolate",
          ["linear"],
          ["zoom"],
          7,
          10,
          12,
          13,
        ],
        "text-offset": [0, 0.8],
        "text-anchor": "top",
      },
      paint: {
        "text-color": "#dbe6ef",
        "text-halo-color": "#0b1117",
        "text-halo-width": 1.2,
      },
    });

    map.addSource("plants", {
      type: "vector",
      tiles: [`${window.location.origin}/tiles/plants/{z}/{x}/{y}`],
      minzoom: 4,
      maxzoom: 12,
    });

    map.addLayer({
      id: "plants",
      type: "circle",
      source: "plants",
      "source-layer": "plants",
      paint: {
        "circle-radius": 5,
        "circle-color": "#ff6b6b",
        "circle-stroke-width": 1.5,
        "circle-stroke-color": "#0b1117",
        "circle-opacity": 0.9,
      },
    });

    map.addSource("candidates", {
      type: "geojson",
      data: { type: "FeatureCollection", features: [] },
    });

    map.addLayer({
      id: "candidates",
      type: "circle",
      source: "candidates",
      paint: {
        "circle-radius": [
          "interpolate",
          ["linear"],
          ["get", "p_inst_mw"],
          0,
          4,
          10,
          7,
          50,
          11,
          500,
          16,
        ],
        "circle-color": [
          "interpolate",
          ["linear"],
          ["get", "score_total"],
          0,
          "#d9534f",
          50,
          "#e0a458",
          70,
          "#8fd6b0",
          90,
          "#35c2a2",
        ],
        "circle-opacity": 0.88,
        "circle-stroke-width": 1.5,
        "circle-stroke-color": "#0b1117",
      },
    });

    map.on("click", "streams", (event) => {
      const feature = event.features && event.features[0];
      if (!feature) return;
      const props = feature.properties || {};
      const q = props.q_mean != null ? Number(props.q_mean).toFixed(1) : "—";
      const area = props.area_km2 != null ? Math.round(Number(props.area_km2)).toLocaleString("ru-RU") : "—";
      new maplibregl.Popup({ closeButton: true, className: "hydrokz-popup" })
        .setLngLat(event.lngLat)
        .setHTML(
          `<strong>Гидросеть</strong><br>` +
            `Расход: ${q} м³/с<br>` +
            `Водосбор: ${area} км²<br>` +
            `Порядок: ${props.strahler ?? "—"}`
        )
        .addTo(map);
    });

    map.on("click", "powerlines", (event) => {
      const feature = event.features && event.features[0];
      if (!feature) return;
      const voltage = feature.properties && feature.properties.voltage_kv;
      new maplibregl.Popup({ closeButton: true, className: "hydrokz-popup" })
        .setLngLat(event.lngLat)
        .setHTML(`<strong>ЛЭП</strong><br>Напряжение: ${voltage ? voltage + " кВ" : "—"}`)
        .addTo(map);
    });

    map.on("click", "plants", (event) => {
      const feature = event.features && event.features[0];
      if (!feature) return;
      const props = feature.properties || {};
      const capacity =
        props.capacity_mw != null ? Number(props.capacity_mw).toFixed(0) + " МВт" : "—";
      new maplibregl.Popup({ closeButton: true, className: "hydrokz-popup" })
        .setLngLat(event.lngLat)
        .setHTML(`<strong>${props.name || "ГЭС"}</strong><br>Мощность: ${capacity}`)
        .addTo(map);
    });

    map.on("click", "candidates", (event) => {
      const feature = event.features && event.features[0];
      if (!feature) return;
      const props = feature.properties || {};
      const p = props.p_inst_mw != null ? Number(props.p_inst_mw).toFixed(1) : "—";
      const head = props.h_net_m != null ? Math.round(Number(props.h_net_m)) : "—";
      const q = props.q_design != null ? Number(props.q_design).toFixed(1) : "—";
      const score = props.score_total != null ? Math.round(Number(props.score_total)) : "—";
      const grid = props.dist_grid_km != null ? Number(props.dist_grid_km).toFixed(1) : "—";
      const reservoir =
        props.reservoir_ha != null ? Number(props.reservoir_ha).toFixed(1) + " га" : "—";
      const protectedKm =
        props.dist_protected_km != null ? Number(props.dist_protected_km).toFixed(1) : "—";
      const inProtected = props.protected_overlap ? "да" : "нет";
      new maplibregl.Popup({ closeButton: true, className: "hydrokz-popup" })
        .setLngLat(event.lngLat)
        .setHTML(
          `<strong>Кандидат ГЭС</strong><br>` +
            `Мощность: ${p} МВт<br>` +
            `Напор: ${head} м · Расход: ${q} м³/с<br>` +
            `До ЛЭП: ${grid} км<br>` +
            `Водохранилище (10 м): ${reservoir}<br>` +
            `ООПТ: ${inProtected} · ${protectedKm} км<br>` +
            `Скор: ${score}`
        )
        .addTo(map);
    });

    map.on("mouseenter", "candidates", () => {
      map.getCanvas().style.cursor = "pointer";
    });
    map.on("mouseleave", "candidates", () => {
      map.getCanvas().style.cursor = "";
    });

    window.hydrokzApplyFilters({});
  });

  window.hydrokzMap = map;
} catch (error) {
  console.error("MapLibre failed to start", error);
  statusText.textContent = "карта не загрузилась";
}
