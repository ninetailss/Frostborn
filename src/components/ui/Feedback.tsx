import type { ReactNode } from "react";
import { AlertTriangle, RefreshCw, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";
import type { AppError } from "../../lib/types";
import { Button } from "./Button";

export type Tone = "neutral" | "accent" | "success" | "warning" | "danger";

const BADGE_TONES: Record<Tone, string> = {
  neutral: "border-slate-700/70 bg-slate-800/40 text-slate-300",
  accent: "border-sky-400/20 bg-sky-400/10 text-sky-300",
  success: "border-frost-success/25 bg-frost-success/10 text-frost-success",
  warning: "border-frost-warning/25 bg-frost-warning/10 text-frost-warning",
  danger: "border-frost-danger/25 bg-frost-danger/10 text-frost-danger",
};

export interface BadgeProps {
  tone?: Tone;
  icon?: LucideIcon;
  children: ReactNode;
  className?: string;
}

export function Badge({ tone = "neutral", icon: Icon, children, className }: BadgeProps) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium leading-5",
        BADGE_TONES[tone],
        className,
      )}
    >
      {Icon ? <Icon className="h-3 w-3" strokeWidth={2} aria-hidden="true" /> : null}
      {children}
    </span>
  );
}

const STATUS_DOT: Record<Tone, string> = {
  neutral: "bg-slate-400",
  accent: "bg-frost-accent",
  success: "bg-frost-success",
  warning: "bg-frost-warning",
  danger: "bg-frost-danger",
};

const STATUS_TEXT: Record<Tone, string> = {
  neutral: "text-frost-muted",
  accent: "text-sky-300",
  success: "text-frost-success",
  warning: "text-frost-warning",
  danger: "text-frost-danger",
};

export function StatusPill({
  tone = "neutral",
  children,
  pulse = false,
  className,
}: {
  tone?: Tone;
  children: ReactNode;
  pulse?: boolean;
  className?: string;
}) {
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-xs font-medium", STATUS_TEXT[tone], className)}>
      <span
        className={cn("h-1.5 w-1.5 rounded-full", STATUS_DOT[tone], pulse && "animate-pulse")}
        aria-hidden="true"
      />
      {children}
    </span>
  );
}

export interface ProgressBarProps {
  value?: number;
  indeterminate?: boolean;
  className?: string;
  label?: string;
}

export function ProgressBar({ value = 0, indeterminate = false, className, label }: ProgressBarProps) {
  const percent = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));
  return (
    <div
      className={cn("h-1.5 w-full overflow-hidden rounded-full bg-slate-800/80", className)}
      role="progressbar"
      aria-label={label}
      aria-valuemin={indeterminate ? undefined : 0}
      aria-valuemax={indeterminate ? undefined : 100}
      aria-valuenow={indeterminate ? undefined : Math.round(percent)}
    >
      {indeterminate ? (
        <div className="progress-indeterminate h-full w-1/3 rounded-full bg-frost-accent shadow-progress-glow" />
      ) : (
        <div
          className="h-full rounded-full bg-frost-accent shadow-progress-glow transition-[width] duration-200 ease-out"
          style={{ width: `${percent}%` }}
        />
      )}
    </div>
  );
}

export interface EmptyStateProps {
  icon: LucideIcon;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
  compact?: boolean;
}

export function EmptyState({ icon: Icon, title, description, action, className, compact = false }: EmptyStateProps) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-800/80 bg-frost-bg/25 px-6 text-center",
        compact ? "py-8" : "py-12",
        className,
      )}
    >
      <span className="flex h-12 w-12 items-center justify-center rounded-2xl border border-slate-800/80 bg-frost-card text-sky-300">
        <Icon className="h-5 w-5" strokeWidth={1.8} aria-hidden="true" />
      </span>
      <h3 className="mt-4 text-base font-semibold tracking-tight text-frost-text">{title}</h3>
      {description ? (
        <p className="mt-1.5 max-w-lg text-sm leading-relaxed text-frost-muted">{description}</p>
      ) : null}
      {action ? <div className="mt-5">{action}</div> : null}
    </div>
  );
}

export function Skeleton({ className }: { className?: string }) {
  return <div className={cn("animate-pulse rounded-lg bg-slate-800/60", className)} aria-hidden="true" />;
}

export interface ErrorStateProps {
  error: AppError;
  onRetry?: () => void;
  title?: string;
  className?: string;
}

export function ErrorState({
  error,
  onRetry,
  title = "Не удалось загрузить данные",
  className,
}: ErrorStateProps) {
  return (
    <div
      role="alert"
      className={cn(
        "flex items-start gap-3.5 rounded-2xl border border-frost-danger/25 bg-frost-danger/[0.05] px-5 py-4",
        className,
      )}
    >
      <span className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-frost-danger/25 bg-frost-bg/40 text-frost-danger">
        <AlertTriangle className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
      </span>
      <div className="min-w-0 flex-1">
        <h3 className="text-sm font-semibold text-frost-text">{title}</h3>
        <p className="mt-0.5 break-words text-sm leading-relaxed text-frost-muted">{error.message}</p>
        {error.details ? (
          <p className="mt-1 break-words font-mono text-[11px] leading-relaxed text-frost-muted/70">
            {error.details}
          </p>
        ) : null}
        <p className="mt-1 font-mono text-[10px] uppercase tracking-wider text-frost-muted/50">{error.code}</p>
        {onRetry ? (
          <Button size="sm" variant="secondary" icon={RefreshCw} className="mt-3" onClick={onRetry}>
            Повторить
          </Button>
        ) : null}
      </div>
    </div>
  );
}
