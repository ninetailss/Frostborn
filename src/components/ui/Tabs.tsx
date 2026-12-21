import type { KeyboardEvent, ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";

export interface TabItem<T extends string> {
  value: T;
  label: string;
  icon?: LucideIcon;
  disabled?: boolean;
  badge?: ReactNode;
}

export interface TabsProps<T extends string> {
  tabs: TabItem<T>[];
  value: T;
  onChange: (value: T) => void;
  ariaLabel: string;
  /** Базовый префикс id для связки вкладок и панелей (`tabIds`/`tabPanelProps`). */
  idBase?: string;
  className?: string;
}

/** Возвращает id вкладки и её панели для `aria-controls` / `aria-labelledby`. */
export function tabIds(base: string, value: string): { tab: string; panel: string } {
  return { tab: `${base}-tab-${value}`, panel: `${base}-panel-${value}` };
}

/** ARIA-атрибуты панели, связанной с активной вкладкой. */
export function tabPanelProps(base: string, value: string) {
  const ids = tabIds(base, value);
  return {
    role: "tabpanel" as const,
    id: ids.panel,
    "aria-labelledby": ids.tab,
    tabIndex: 0,
  };
}

export function Tabs<T extends string>({
  tabs,
  value,
  onChange,
  ariaLabel,
  idBase,
  className,
}: TabsProps<T>) {
  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft" && event.key !== "Home" && event.key !== "End") {
      return;
    }
    const container = event.currentTarget;
    const buttons = Array.from(container.querySelectorAll<HTMLButtonElement>('[role="tab"]:not([disabled])'));
    if (buttons.length === 0) return;
    const currentIndex = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const current = currentIndex >= 0 ? currentIndex : buttons.findIndex((button) => button.getAttribute("aria-selected") === "true");
    let nextIndex = current;
    if (event.key === "ArrowRight") nextIndex = (current + 1) % buttons.length;
    if (event.key === "ArrowLeft") nextIndex = (current - 1 + buttons.length) % buttons.length;
    if (event.key === "Home") nextIndex = 0;
    if (event.key === "End") nextIndex = buttons.length - 1;
    event.preventDefault();
    const nextButton = buttons[nextIndex];
    nextButton.focus();
    const nextValue = nextButton.dataset.value as T | undefined;
    if (nextValue !== undefined) onChange(nextValue);
  };

  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      onKeyDown={handleKeyDown}
      className={cn(
        "frost-scrollbar-none flex items-center gap-1 overflow-x-auto border-b border-slate-800/80",
        className,
      )}
    >
      {tabs.map((tab) => {
        const active = tab.value === value;
        const Icon = tab.icon;
        const ids = idBase ? tabIds(idBase, tab.value) : undefined;
        return (
          <button
            key={tab.value}
            type="button"
            role="tab"
            id={ids?.tab}
            aria-controls={ids?.panel}
            data-value={tab.value}
            aria-selected={active}
            disabled={tab.disabled}
            tabIndex={active ? 0 : -1}
            onClick={() => onChange(tab.value)}
            className={cn(
              "relative inline-flex shrink-0 items-center gap-2 whitespace-nowrap rounded-t-lg px-4 pb-3 pt-2 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-40",
              active ? "text-sky-300" : "text-frost-muted hover:text-frost-text",
            )}
          >
            {Icon ? <Icon className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" /> : null}
            <span>{tab.label}</span>
            {tab.badge}
            {active ? (
              <span
                className="absolute inset-x-2 -bottom-px h-0.5 rounded-full bg-frost-accent shadow-progress-glow"
                aria-hidden="true"
              />
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
