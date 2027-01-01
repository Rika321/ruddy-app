import React from "react";
import ReactDOM from "react-dom/client";
import "./tokens.css";
import "./ui.css";
import "@fontsource/baloo-2/latin-600.css";
import "@fontsource/baloo-2/latin-700.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-700.css";
import "./styles.css";
import "./picker.css";
import "./composer.css";
import { loadKept } from "./lib/prefs";
import { applyTheme, paintTheme, storedTheme, systemTheme } from "./lib/theme";

// Until what was kept is read, the page wears the system's theme.
paintTheme(systemTheme());

// What the window kept (~/.ruddy) is read first, and only then is the rest of the app loaded: its
// modules read it as they start. The theme and widths go on before the first paint, so the
// window never flashes the wrong theme or layout.
void loadKept().then(async () => {
  const [{ default: App }, { setUpWindowChrome }, { restoreWidths }] = await Promise.all([
    import("./App"),
    import("./lib/chrome"),
    import("./lib/panels"),
  ]);
  applyTheme(storedTheme());
  setUpWindowChrome();
  restoreWidths();

  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
});
