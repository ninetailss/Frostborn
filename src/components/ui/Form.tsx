import {
  createContext,
  forwardRef,
  useContext,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from "react";
import { ChevronDown } from "lucide-react";

import { cn } from "../../lib/format";

const CONTROL_BASE =
  "w-full rounded-xl border bg-frost-bg/60 text-sm text-frost-text placeholder:text-frost-muted/90 transition-colors focus:outline-none focus:ring-2 disabled:cursor-not-allowed disabled:opacity-50";
const CONTROL_NORMAL = "border-slate-800/80 focus:border-sky-400/70 focus:ring-sky-400/20";
const CONTROL_INVALID = "border-frost-danger/60 focus:border-frost-danger/70 focus:ring-frost-danger/15";

interface FieldA11y {
  describedBy?: string;
  invalid?: boolean;
}

const FieldContext = createContext<FieldA11y>({});

function mergeDescribedBy(field: string | undefined, own: unknown): string | undefined {
  const value = [field, typeof own === "string" ? own : undefined]
    .filter((part): part is string => Boolean(part && part.trim()))
    .join(" ");
  return value || undefined;
}

export interface FieldProps {
  label: ReactNode;
  htmlFor?: string;
  hint?: ReactNode;
  error?: string | null;
  children: ReactNode;
  className?: string;
}

export function Field({ label, htmlFor, hint, error, children, className }: FieldProps) {
  const errorId = htmlFor && error ? `${htmlFor}-error` : undefined;
  const hintId = htmlFor && !error && hint ? `${htmlFor}-hint` : undefined;
  return (
    <div className={cn("space-y-2", className)}>
      <label
        htmlFor={htmlFor}
        className="block text-sm font-medium leading-5 text-frost-muted"
      >
        {label}
      </label>
      <FieldContext.Provider value={{ describedBy: errorId ?? hintId, invalid: Boolean(error) }}>
        {children}
      </FieldContext.Provider>
      {error ? (
        <p id={errorId} className="text-xs leading-relaxed text-frost-danger" role="alert">
          {error}
        </p>
      ) : hint ? (
        <p id={hintId} className="text-xs leading-relaxed text-frost-muted">
          {hint}
        </p>
      ) : null}
    </div>
  );
}

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { invalid = false, className, ...rest },
  ref,
) {
  const field = useContext(FieldContext);
  const isInvalid = invalid || Boolean(field.invalid);
  return (
    <input
      ref={ref}
      {...rest}
      aria-invalid={isInvalid || undefined}
      aria-describedby={mergeDescribedBy(field.describedBy, rest["aria-describedby"])}
      className={cn(
        CONTROL_BASE,
        "h-10 px-3",
        isInvalid ? CONTROL_INVALID : CONTROL_NORMAL,
        className,
      )}
    />
  );
});

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
}

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaProps>(function Textarea(
  { invalid = false, className, ...rest },
  ref,
) {
  const field = useContext(FieldContext);
  const isInvalid = invalid || Boolean(field.invalid);
  return (
    <textarea
      ref={ref}
      {...rest}
      aria-invalid={isInvalid || undefined}
      aria-describedby={mergeDescribedBy(field.describedBy, rest["aria-describedby"])}
      className={cn(
        CONTROL_BASE,
        "min-h-[96px] resize-y px-3 py-3 font-mono text-sm leading-relaxed",
        isInvalid ? CONTROL_INVALID : CONTROL_NORMAL,
        className,
      )}
    />
  );
});

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  invalid?: boolean;
}

export const Select = forwardRef<HTMLSelectElement, SelectProps>(function Select(
  { invalid = false, className, children, ...rest },
  ref,
) {
  const field = useContext(FieldContext);
  const isInvalid = invalid || Boolean(field.invalid);
  return (
    <div className={cn("relative", className)}>
      <select
        ref={ref}
        {...rest}
        aria-invalid={isInvalid || undefined}
        aria-describedby={mergeDescribedBy(field.describedBy, rest["aria-describedby"])}
        className={cn(
          CONTROL_BASE,
          "h-10 appearance-none px-3 pr-9",
          isInvalid ? CONTROL_INVALID : CONTROL_NORMAL,
        )}
      >
        {children}
      </select>
      <ChevronDown
        className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-frost-muted"
        strokeWidth={1.9}
        aria-hidden="true"
      />
    </div>
  );
});

export interface SwitchProps {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: ReactNode;
  description?: ReactNode;
  disabled?: boolean;
  className?: string;
}

export function Switch({ checked, onChange, label, description, disabled = false, className }: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "flex w-full items-start justify-between gap-4 rounded-xl border border-transparent px-1 py-1.5 text-left transition-colors hover:bg-white/[0.02] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-50",
        className,
      )}
    >
      <span className="min-w-0">
        <span className="block text-sm font-medium leading-5 text-frost-text">{label}</span>
        {description ? (
          <span className="mt-0.5 block text-xs leading-relaxed text-frost-muted">{description}</span>
        ) : null}
      </span>
      <span
        aria-hidden="true"
        className={cn(
          "relative mt-0.5 inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors duration-150",
          disabled
            ? "border-slate-700/80 bg-slate-800/80"
            : checked
              ? "border-sky-400/50 bg-frost-accent"
              : "border-slate-700 bg-slate-800",
        )}
      >
        <span
          className={cn(
            "inline-block h-4 w-4 rounded-full shadow-sm transition-transform duration-150",
            disabled
              ? checked
                ? "translate-x-[18px] bg-slate-500"
                : "translate-x-[3px] bg-slate-600"
              : checked
                ? "translate-x-[18px] bg-frost-bg"
                : "translate-x-[3px] bg-slate-300",
          )}
        />
      </span>
    </button>
  );
}

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string> {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (value: T) => void;
  ariaLabel: string;
  disabled?: boolean;
  className?: string;
}

export function SegmentedControl<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  disabled = false,
  className,
}: SegmentedControlProps<T>) {
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={cn(
        "inline-flex rounded-xl border border-slate-800/80 bg-frost-bg/50 p-1",
        disabled && "opacity-50",
        className,
      )}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={active}
            disabled={disabled || option.disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              "rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed",
              active
                ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
                : "border-transparent text-frost-muted hover:text-frost-text",
            )}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
