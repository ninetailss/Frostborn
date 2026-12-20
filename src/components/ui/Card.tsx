import type { HTMLAttributes, ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";

export function Card({ className, children, ...rest }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "rounded-2xl border border-slate-800/80 bg-frost-card/80 backdrop-blur-xl",
        className,
      )}
      {...rest}
    >
      {children}
    </div>
  );
}

export interface CardHeaderProps {
  icon?: LucideIcon;
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
  iconClassName?: string;
}

export function CardHeader({
  icon: Icon,
  title,
  description,
  action,
  className,
  iconClassName,
}: CardHeaderProps) {
  return (
    <div className={cn("flex items-start gap-3.5", className)}>
      {Icon ? (
        <span
          className={cn(
            "flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-sky-300",
            iconClassName,
          )}
        >
          <Icon className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
        </span>
      ) : null}
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2.5">
          <h2 className="text-base font-semibold leading-6 tracking-tight text-frost-text">{title}</h2>
          {action ? <div className="flex flex-wrap items-center gap-2">{action}</div> : null}
        </div>
        {description ? (
          <p className="mt-1 text-[13px] leading-relaxed text-frost-muted">{description}</p>
        ) : null}
      </div>
    </div>
  );
}
