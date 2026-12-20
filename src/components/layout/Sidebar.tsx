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
    "group flex items-center gap-3 rounded-xl border px-3 py-2.5 text-sm font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70",
    isActive
      ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
      : "border-transparent text-frost-muted hover:bg-white/[0.03] hover:text-frost-text",
  );
}

export function Sidebar() {
  const appInfo = useResource(() => api.getAppInfo(), []);

  return (
    <aside className="flex h-full w-[232px] shrink-0 flex-col border-r border-slate-800/80 bg-frost-sidebar/85 backdrop-blur-xl">
      <div className="px-5 pb-5 pt-6">
        <Link
          to="/instances"
          className="flex items-center gap-3 rounded-xl focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
          aria-label="Frostborn — к списку сборок"
        >
          <Logo />
          <span className="min-w-0">
            <span className="block text-[17px] font-bold leading-5 tracking-tight text-frost-text">
              Frostborn
            </span>
            <span className="mt-0.5 block text-[9px] font-semibold uppercase leading-3 tracking-[0.22em] text-frost-muted/70">
              Minecraft Launcher
            </span>
          </span>
        </Link>
      </div>

      <nav className="flex-1 space-y-1 px-3" aria-label="Основная навигация">
        <div className="px-3 pb-2 pt-1 text-[10px] font-semibold uppercase tracking-[0.18em] text-frost-muted/55">
          Библиотека
        </div>
        {PRIMARY_NAV.map((item) => {
          const Icon = item.icon;
          return (
            <NavLink key={item.to} to={item.to} className={navLinkClass}>
              {({ isActive }) => (
                <>
                  <Icon
                    className={cn("h-[18px] w-[18px] shrink-0", isActive ? "text-sky-300" : "text-frost-muted group-hover:text-frost-text")}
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
                className={cn("h-[18px] w-[18px] shrink-0", isActive ? "text-sky-300" : "text-frost-muted group-hover:text-frost-text")}
                strokeWidth={1.85}
                aria-hidden="true"
              />
              <span className="truncate">Общие настройки</span>
            </>
          )}
        </NavLink>
        <div className="mt-2.5 flex items-center justify-between px-3 text-[11px] text-frost-muted/65">
          <span>Frostborn</span>
          {appInfo.data ? (
            <span
              className="rounded-md border border-slate-800/80 bg-frost-bg/40 px-1.5 py-0.5 font-mono text-[10px] leading-4"
              title={`Версия ${appInfo.data.version}`}
            >
              v{appInfo.data.version}
            </span>
          ) : null}
        </div>
      </div>
    </aside>
  );
}
