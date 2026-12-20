import { forwardRef, type InputHTMLAttributes } from "react";

import { cn } from "../../lib/format";

export type SliderProps = Omit<InputHTMLAttributes<HTMLInputElement>, "type">;

/** Доступный горизонтальный слайдер на базе нативного input[type=range]. */
export const Slider = forwardRef<HTMLInputElement, SliderProps>(function Slider(
  { className, ...rest },
  ref,
) {
  return (
    <input
      ref={ref}
      type="range"
      className={cn(
        "h-1.5 w-full cursor-pointer accent-sky-400 disabled:cursor-not-allowed disabled:opacity-50",
        className,
      )}
      {...rest}
    />
  );
});
