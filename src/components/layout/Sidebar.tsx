import { NavLink, Link } from "react-router-dom";
import {
  Boxes,
  Compass,
  RadioTower,
  Settings2,
  Users,
  type LucideIcon,
} from "lucide-react";

import { useResource } from "../../hooks/useResource";
import { api } from "../../lib/ipc";
import { cn } from "../../lib/format";
import { Logo } from "./Logo";

interface NavItem {
  to: string;
  label: string;
  icon: LucideIcon;
}

const PRIMARY_NAV: NavItem[] = [
  { to: "/instances", label: "Сборки", icon: Boxes },
  { to: "/catalog", label: "Каталог", icon: Compass },
  { to: "/p2p", label: "Раздача сборки", icon: RadioTower },
  { to: "/accounts", label: "Аккаунты", icon: Users },
];

function navLinkClass({ isActive }: { isActive: boolean }): string {
  return cn(
    "group flex items-center gap-3 rounded-lg border px-3 py-2 text-sm font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70",
    isActive
      ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
      : "border-transparent text-frost-muted hover:bg-white/[0.03] hover:text-frost-text",
  );
}

export function Sidebar() {
  const appInfo = useResource(() => api.getAppInfo(), []);

  return (
    <aside className="flex h-full w-[232px] shrink-0 flex-col border-r border-slate-800/80 bg-frost-sidebar/85 backdrop-blur-xl">
      <div className="px-4 pb-5 pt-6">
        <Link
          to="/instances"
          className="flex items-center gap-3 rounded-lg px-1 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
          aria-label="Frostborn — к списку сборок"
        >
          <Logo />
          <span className="text-lg font-semibold leading-6 tracking-tight text-frost-text">Frostborn</span>
        </Link>
      </div>

      <nav className="flex-1 space-y-1 px-3" aria-label="Основная навигация">
        {PRIMARY_NAV.map((item) => {
          const Icon = item.icon;
          return (
            <NavLink key={item.to} to={item.to} className={navLinkClass}>
              {({ isActive }) => (
                <>
                  <Icon
                    className={cn(
                      "h-[18px] w-[18px] shrink-0",
                      isActive ? "text-sky-300" : "text-frost-muted group-hover:text-frost-text",
                    )}
                    strokeWidth={1.85}
                    aria-hidden="true"
                  />
                  <span className="truncate">{item.label}</span>
                </>
              )}
            </NavLink>
          );
        })}
      </nav>

      <div className="border-t border-slate-800/80 p-3">
        <NavLink to="/settings" className={navLinkClass}>
          {({ isActive }) => (
            <>
              <Settings2
                className={cn(
                  "h-[18px] w-[18px] shrink-0",
                  isActive ? "text-sky-300" : "text-frost-muted group-hover:text-frost-text",
                )}
                strokeWidth={1.85}
                aria-hidden="true"
              />
              <span className="truncate">Общие настройки</span>
            </>
          )}
        </NavLink>
        <div className="mt-3 flex items-center justify-between px-3 text-xs text-frost-muted">
          <span>Версия</span>
          <span className="font-mono tabular-nums" title={appInfo.data ? `Frostborn ${appInfo.data.version}` : undefined}>
            {appInfo.data ? appInfo.data.version : "—"}
          </span>
        </div>
      </div>
    </aside>
  );
}
