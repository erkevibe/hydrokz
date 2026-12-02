const statusText = document.getElementById("status-text");
const statusDot = document.querySelector("#status .dot");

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

checkHealth();
setInterval(checkHealth, 15000);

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
  });

  window.hydrokzMap = map;
} catch (error) {
  console.error("MapLibre failed to start", error);
  statusText.textContent = "карта не загрузилась";
}
