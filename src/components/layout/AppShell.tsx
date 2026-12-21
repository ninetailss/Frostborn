import { Suspense } from "react";
import { Outlet } from "react-router-dom";

import { Sidebar } from "./Sidebar";

function RouteFallback() {
  return (
    <div className="flex min-h-[320px] items-center justify-center" role="status" aria-label="Загрузка">
      <div className="h-6 w-6 animate-spin rounded-full border-2 border-slate-700 border-t-sky-400" />
    </div>
  );
}

export function AppShell() {
  return (
    <div className="flex h-screen w-full overflow-hidden bg-frost-bg text-frost-text">
      <Sidebar />
      <div className="relative flex min-w-0 flex-1 flex-col overflow-hidden">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 bg-[radial-gradient(900px_circle_at_85%_-10%,rgba(56,189,248,0.07),transparent_62%)]"
        />
        <main className="relative z-10 min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-[1440px] animate-fade-in px-6 py-6 lg:px-8 lg:py-8">
            <Suspense fallback={<RouteFallback />}>
              <Outlet />
            </Suspense>
          </div>
        </main>
      </div>
    </div>
  );
}
