import type { KeyboardEvent } from "react";
import { AlertTriangle, Cpu, Gauge, MemoryStick, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";
import type { JvmPreset, MemorySettings } from "../../lib/types";
import { SegmentedControl } from "./Form";
import { Slider } from "./Slider";

export const MIN_MEMORY_MB = 512;
export const MAX_SLIDER_MEMORY_MB = 32768;
export const MEMORY_STEP_MB = 256;
export const RECOMMENDED_MEMORY_MB = 4096;
export const MEMORY_PRESETS_MB = [4096, 6144, 8192] as const;

export function formatMemoryGb(mb: number): string {
  const gb = mb / 1024;
  if (Number.isInteger(gb)) return `${gb} ГБ`;
  return `${gb.toFixed(1)} ГБ`;
}

export interface JvmPresetOption {
  value: JvmPreset;
  label: string;
  description: string;
  icon: LucideIcon;
}

export const JVM_PRESET_OPTIONS: JvmPresetOption[] = [
  {
    value: "standard",
    label: "Стандартные",
    description: "Базовые параметры Java.",
    icon: Gauge,
  },
  {
    value: "g1gc",
    label: "G1GC",
    description: "Сборщик мусора G1 — универсальный выбор.",
    icon: Cpu,
  },
  {
    value: "zgc",
    label: "ZGC",
    description: "Мало пауз. Только для Java 21+.",
    icon: MemoryStick,
  },
];

export interface MemoryFieldProps {
  value: MemorySettings;
  onChange: (next: MemorySettings) => void;
  disabled?: boolean;
  autoHint?: string;
  manualHint?: string;
}

export function MemoryField({ value, onChange, disabled = false, autoHint, manualHint }: MemoryFieldProps) {
  const sliderMax = Math.max(MAX_SLIDER_MEMORY_MB, value.maxMb);
  const currentMax = Math.max(MIN_MEMORY_MB, value.maxMb);
  const tooLow = value.mode === "manual" && currentMax < 2048;

  return (
    <div className="space-y-3">
      <SegmentedControl
        value={value.mode}
        ariaLabel="Режим распределения памяти"
        disabled={disabled}
        options={[
          { value: "auto", label: "Авто (4 ГБ — рекомендуется)" },
          { value: "manual", label: "Вручную" },
        ]}
        onChange={(mode) =>
          onChange({
            ...value,
            mode,
            maxMb: Math.max(MIN_MEMORY_MB, value.maxMb),
          })
        }
      />

      {value.mode === "manual" ? (
        <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <div className="text-sm font-medium text-frost-text">Объём памяти для игры</div>
              <div className="mt-0.5 text-xs text-frost-muted">
                Если игра тормозит — попробуйте 6 или 8 ГБ.
              </div>
            </div>
            <div className="shrink-0 font-mono text-sm font-semibold tabular-nums text-sky-300">
              {formatMemoryGb(currentMax)}
            </div>
          </div>

          <div className="mt-3 flex flex-wrap gap-2" role="group" aria-label="Быстрый выбор памяти">
            {MEMORY_PRESETS_MB.map((preset) => {
              const active = currentMax === preset;
              return (
                <button
                  key={preset}
                  type="button"
                  aria-pressed={active}
                  disabled={disabled}
                  onClick={() => onChange({ ...value, maxMb: preset })}
                  className={cn(
                    "rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-50",
                    active
                      ? "border-sky-400/40 bg-sky-400/10 text-sky-300"
                      : "border-slate-800/80 bg-frost-bg/50 text-frost-muted hover:border-sky-400/30 hover:text-frost-text",
                  )}
                >
                  {formatMemoryGb(preset)}
                  {preset === RECOMMENDED_MEMORY_MB ? " (рекомендуется)" : ""}
                </button>
              );
            })}
          </div>

          <Slider
            min={MIN_MEMORY_MB}
            max={sliderMax}
            step={MEMORY_STEP_MB}
            value={currentMax}
            disabled={disabled}
            onChange={(event) => onChange({ ...value, maxMb: Number(event.target.value) })}
            className="mt-4"
            aria-label="Объём памяти для игры"
          />
          <div className="mt-2 flex justify-between font-mono text-xs tabular-nums text-frost-muted">
            <span>1 ГБ</span>
            <span>{formatMemoryGb(sliderMax)}</span>
          </div>
          {tooLow ? (
            <p className="mt-3 flex items-start gap-2 text-xs leading-relaxed text-frost-warning">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
              <span>Мало памяти — игра может не запуститься или зависнуть. Рекомендуем 4 ГБ.</span>
            </p>
          ) : manualHint ? (
            <p className="mt-2 text-xs leading-relaxed text-frost-muted">{manualHint}</p>
          ) : null}
        </div>
      ) : (
        <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-xs leading-relaxed text-frost-muted">
          {autoHint ?? "Frostborn сам выделит память с запасом для системы — обычно 4 ГБ."}
        </div>
      )}
    </div>
  );
}

export interface JvmPresetFieldProps {
  value: JvmPreset;
  onChange: (next: JvmPreset) => void;
  disabled?: boolean;
}

export function JvmPresetField({ value, onChange, disabled = false }: JvmPresetFieldProps) {
  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return;
    if (!["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    const currentIndex = Math.max(
      0,
      JVM_PRESET_OPTIONS.findIndex((option) => option.value === value),
    );
    const delta = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
    const next = JVM_PRESET_OPTIONS[(currentIndex + delta + JVM_PRESET_OPTIONS.length) % JVM_PRESET_OPTIONS.length];
    onChange(next.value);
    const container = event.currentTarget;
    window.requestAnimationFrame(() => {
      container.querySelector<HTMLButtonElement>(`[data-value="${next.value}"]`)?.focus();
    });
  };

  return (
    <div
      role="radiogroup"
      aria-label="Пресет JVM"
      onKeyDown={handleKeyDown}
      className="grid items-stretch gap-2 md:grid-cols-3"
    >
      {JVM_PRESET_OPTIONS.map((option) => {
        const active = option.value === value;
        const Icon = option.icon;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            data-value={option.value}
            aria-checked={active}
            tabIndex={active ? 0 : -1}
            disabled={disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              "h-full rounded-xl border px-4 py-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-50",
              active
                ? "border-sky-400/50 bg-sky-400/[0.08]"
                : "border-slate-800/80 bg-frost-bg/40 hover:border-slate-700 hover:bg-frost-bg/55",
            )}
          >
            <span className="flex items-center gap-2">
              <Icon
                className={cn("h-4 w-4 shrink-0", active ? "text-sky-300" : "text-frost-muted")}
                strokeWidth={1.9}
                aria-hidden="true"
              />
              <span className="text-sm font-medium text-frost-text">{option.label}</span>
            </span>
            <span className="mt-1 block text-xs leading-relaxed text-frost-muted">
              {option.description}
            </span>
          </button>
        );
      })}
    </div>
  );
}
