// Shows the latest release's version; the HTML carries the one current at deploy.
fetch("https://api.github.com/repos/Rika321/ruddy-app/releases/latest")
  .then((r) => (r.ok ? r.json() : null))
  .then((r) => {
    if (!r || !/^v\d+\.\d+\.\d+$/.test(r.tag_name)) return;
    document.querySelectorAll("[data-version]").forEach((el) => { el.textContent = r.tag_name; });
  })
  .catch(() => {});
