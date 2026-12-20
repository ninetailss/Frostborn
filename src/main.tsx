import React from "react";
import ReactDOM from "react-dom/client";

import "./styles/fonts.css";
import "./styles/index.css";
import App from "./App";

const container = document.getElementById("root");
if (!container) {
  throw new Error("Не найден корневой элемент #root");
}

ReactDOM.createRoot(container).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
