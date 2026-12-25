// Runs before the first paint, so a saved theme never flashes the other one.
try {
  const theme = localStorage.getItem("veilgate-theme");
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
} catch {}

const parsed = new Promise((resolve) => {
  if (document.readyState === "loading") addEventListener("DOMContentLoaded", resolve, { once: true });
  else resolve();
});

Promise.all([import("./veilgate.js"), parsed])
  .then(([{ default: init }]) => init())
  .catch((error) => {
    console.error("Veilgate dashboard failed to start", error);
    const main = document.getElementById("main");
    main.className = "boot-failed";
    main.textContent = "The dashboard could not load. ";
    const retry = document.createElement("button");
    retry.textContent = "Reload";
    retry.className = "button";
    retry.addEventListener("click", () => location.reload());
    main.append(retry);
  });
