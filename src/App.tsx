import { HashRouter, Navigate, Route, Routes } from "react-router-dom";

import { AppShell } from "./components/layout/AppShell";
import { ToastProvider } from "./components/ui/Toast";
import { TaskProgressProvider } from "./context/TaskProgressContext";
import { AccountsPage } from "./features/accounts/AccountsPage";
import { CatalogPage } from "./features/catalog/CatalogPage";
import { InstancePage } from "./features/instances/InstancePage";
import { InstancesPage } from "./features/instances/InstancesPage";
import { P2pPage } from "./features/p2p/P2pPage";
import { SettingsPage } from "./features/settings/SettingsPage";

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
