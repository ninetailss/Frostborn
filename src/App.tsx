import { lazy } from "react";
import { HashRouter, Navigate, Route, Routes } from "react-router-dom";

import { AppShell } from "./components/layout/AppShell";
import { ToastProvider } from "./components/ui/Toast";
import { TaskProgressProvider } from "./context/TaskProgressContext";

const InstancesPage = lazy(() =>
  import("./features/instances/InstancesPage").then((module) => ({ default: module.InstancesPage })),
);
const InstancePage = lazy(() =>
  import("./features/instances/InstancePage").then((module) => ({ default: module.InstancePage })),
);
const CatalogPage = lazy(() =>
  import("./features/catalog/CatalogPage").then((module) => ({ default: module.CatalogPage })),
);
const P2pPage = lazy(() =>
  import("./features/p2p/P2pPage").then((module) => ({ default: module.P2pPage })),
);
const AccountsPage = lazy(() =>
  import("./features/accounts/AccountsPage").then((module) => ({ default: module.AccountsPage })),
);
const SettingsPage = lazy(() =>
  import("./features/settings/SettingsPage").then((module) => ({ default: module.SettingsPage })),
);

export default function App() {
  return (
    <HashRouter>
      <ToastProvider>
        <TaskProgressProvider>
          <Routes>
          <Route path="/" element={<AppShell />}>
            <Route index element={<Navigate to="/instances" replace />} />
            <Route path="instances" element={<InstancesPage />} />
            <Route path="instances/:instanceId" element={<InstancePage />} />
            <Route path="catalog" element={<CatalogPage />} />
            <Route path="p2p" element={<P2pPage />} />
            <Route path="accounts" element={<AccountsPage />} />
            <Route path="settings" element={<SettingsPage />} />
          </Route>
          <Route path="*" element={<Navigate to="/instances" replace />} />
          </Routes>
        </TaskProgressProvider>
      </ToastProvider>
    </HashRouter>
  );
}
