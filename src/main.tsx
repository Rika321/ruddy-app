import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource/baloo-2/latin-600.css";
import "@fontsource/baloo-2/latin-700.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-700.css";
import "./styles.css";
import "./picker.css";
import "./composer.css";
import { loadKept } from "./lib/prefs";

// What the window kept (~/.ruddy) is read first, and only then is the rest of the app loaded: its
// modules read it as they start. The theme and widths go on before the first paint, so the
// window never flashes the wrong theme or layout.
void loadKept().then(async () => {
  const [{ default: App }, { setUpWindowChrome }, { restoreWidths }, { applyTheme, storedTheme }] = await Promise.all([
    import("./App"),
    import("./lib/chrome"),
    import("./lib/panels"),
    import("./lib/theme"),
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
