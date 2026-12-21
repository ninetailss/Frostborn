import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { Loader2, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "dangerGhost" | "dangerSolid";
export type ButtonSize = "sm" | "md" | "lg" | "icon" | "iconSm";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
  loading?: boolean;
  children?: ReactNode;
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    "bg-frost-accent font-semibold text-frost-bg shadow-lg shadow-sky-500/20 hover:bg-frost-accent-hover active:bg-frost-accent/85",
  secondary:
    "border border-slate-800/80 bg-frost-card/80 font-medium text-frost-text hover:border-sky-400/40 hover:bg-frost-card",
  ghost: "font-medium text-frost-muted hover:bg-white/[0.04] hover:text-frost-text",
  danger:
    "border border-frost-danger/30 bg-frost-danger/5 font-medium text-frost-danger hover:border-frost-danger/50 hover:bg-frost-danger/10",
  dangerGhost: "font-medium text-frost-danger hover:bg-frost-danger/10",
  dangerSolid: "bg-frost-danger font-semibold text-frost-bg hover:bg-frost-danger/90 active:bg-frost-danger/80",
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: "h-8 gap-1.5 rounded-lg px-3 text-xs",
  md: "h-10 gap-2 rounded-xl px-4 text-sm",
  lg: "h-11 gap-2 rounded-xl px-5 text-sm",
  icon: "h-9 w-9 rounded-xl p-0",
  iconSm: "h-8 w-8 rounded-lg p-0",
};

const ICON_SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: "h-4 w-4",
  md: "h-4 w-4",
  lg: "h-[18px] w-[18px]",
  icon: "h-4 w-4",
  iconSm: "h-4 w-4",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = "secondary",
    size = "md",
    icon: Icon,
    loading = false,
    disabled,
    className,
    children,
    type = "button",
    ...rest
  },
  ref,
) {
  const iconClass = ICON_SIZE_CLASSES[size];
  return (
    <button
      ref={ref}
      type={type}
      disabled={disabled || loading}
      className={cn(
        "inline-flex select-none items-center justify-center whitespace-nowrap transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300 focus-visible:ring-offset-2 focus-visible:ring-offset-frost-bg disabled:cursor-not-allowed disabled:opacity-50 disabled:shadow-none",
        VARIANT_CLASSES[variant],
        SIZE_CLASSES[size],
        className,
      )}
      {...rest}
    >
      {loading ? (
        <Loader2 className={cn(iconClass, "animate-spin")} strokeWidth={1.9} aria-hidden="true" />
      ) : Icon ? (
        <Icon className={iconClass} strokeWidth={1.9} aria-hidden="true" />
      ) : null}
      {children}
    </button>
  );
});
