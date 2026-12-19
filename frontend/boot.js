try {
  const { default: init } = await import("./veilgate.js");
  await init();
} catch (error) {
  console.error("Veilgate dashboard failed to start", error);
  const main = document.getElementById("main");
  main.textContent = "The dashboard could not load. ";
  const retry = document.createElement("button");
  retry.textContent = "Reload";
  retry.addEventListener("click", () => location.reload());
  main.append(retry);
}
