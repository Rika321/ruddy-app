import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource/baloo-2/latin-600.css";
import "@fontsource/baloo-2/latin-700.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-700.css";
import "./styles.css";
import "./picker.css";
import "./composer.css";
import App from "./App";
import { setUpWindowChrome } from "./lib/chrome";
import { restoreWidths } from "./lib/panels";
import { applyTheme, storedTheme } from "./lib/theme";

// All before the first paint, so the window never flashes the wrong theme or layout.
applyTheme(storedTheme());
setUpWindowChrome();
restoreWidths();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
