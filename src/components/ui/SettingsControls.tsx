import { Cpu, Gauge, MemoryStick, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";
import type { JvmPreset, MemorySettings } from "../../lib/types";
import { SegmentedControl } from "./Form";
import { Slider } from "./Slider";

export const MIN_MEMORY_MB = 512;
export const MAX_SLIDER_MEMORY_MB = 32768;
export const MEMORY_STEP_MB = 256;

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
    description: "Стандартные параметры Java.",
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
    label: "ZGC (Java 21)",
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

  return (
    <div className="space-y-3">
      <SegmentedControl
        value={value.mode}
        ariaLabel="Режим распределения памяти"
        disabled={disabled}
        options={[
          { value: "auto", label: "Авто" },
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
        <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3.5">
          <div className="flex items-center justify-between gap-4">
            <div>
              <div className="text-sm font-medium text-frost-text">Максимум (-Xmx)</div>
              <div className="mt-0.5 text-xs text-frost-muted">
                Минимум (-Xms): {value.minMb} МиБ
              </div>
            </div>
            <div className="shrink-0 font-mono text-sm font-semibold text-sky-300">
              {currentMax}{" "}
              <span className="text-xs font-normal text-frost-muted">МиБ</span>
            </div>
          </div>
          <Slider
            min={MIN_MEMORY_MB}
            max={sliderMax}
            step={MEMORY_STEP_MB}
            value={currentMax}
            disabled={disabled}
            onChange={(event) => onChange({ ...value, maxMb: Number(event.target.value) })}
            className="mt-3"
            aria-label="Максимальный объём памяти"
          />
          <div className="mt-1.5 flex justify-between font-mono text-[11px] text-frost-muted/70">
            <span>{MIN_MEMORY_MB} МиБ</span>
            <span>{sliderMax} МиБ</span>
          </div>
          {manualHint ? (
            <p className="mt-2 text-xs leading-relaxed text-frost-muted/80">{manualHint}</p>
          ) : null}
        </div>
      ) : (
        <div className="rounded-xl border border-slate-800/70 bg-frost-bg/35 px-4 py-3 text-xs leading-relaxed text-frost-muted">
          {autoHint ?? "Объём памяти будет подобран автоматически при запуске."}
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
  return (
    <div role="radiogroup" aria-label="Пресет JVM" className="grid gap-2.5 md:grid-cols-3">
      {JVM_PRESET_OPTIONS.map((option) => {
        const active = option.value === value;
        const Icon = option.icon;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              "rounded-xl border px-3.5 py-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-50",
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
              <span className={cn("text-sm font-medium", active ? "text-frost-text" : "text-slate-200")}>
                {option.label}
              </span>
            </span>
            <span className="mt-1.5 block text-xs leading-relaxed text-frost-muted">
              {option.description}
            </span>
          </button>
        );
      })}
    </div>
  );
}
