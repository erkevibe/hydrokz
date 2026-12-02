const statusText = document.getElementById("status-text");
const statusDot = document.querySelector("#status .dot");
const statsLine = document.getElementById("stats-line");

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
      statsLine.textContent = `В БД: ${streams} рек · ${candidates} кандидатов`;
    }
  } catch {
    /* keep the placeholder */
  }
}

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

    map.on("click", "streams", (event) => {
      const feature = event.features && event.features[0];
      if (!feature) return;
      const props = feature.properties || {};
      const q = props.q_mean != null ? Number(props.q_mean).toFixed(1) : "—";
      const area = props.area_km2 != null ? Math.round(Number(props.area_km2)).toLocaleString("ru-RU") : "—";
      new maplibregl.Popup({ closeButton: true })
        .setLngLat(event.lngLat)
        .setHTML(
          `<strong>Гидросеть</strong><br>` +
            `Расход: ${q} м³/с<br>` +
            `Водосбор: ${area} км²<br>` +
            `Порядок: ${props.strahler ?? "—"}`
        )
        .addTo(map);
    });

    map.on("mouseenter", "streams", () => {
      map.getCanvas().style.cursor = "pointer";
    });
    map.on("mouseleave", "streams", () => {
      map.getCanvas().style.cursor = "";
    });
  });

  window.hydrokzMap = map;
} catch (error) {
  console.error("MapLibre failed to start", error);
  statusText.textContent = "карта не загрузилась";
}
