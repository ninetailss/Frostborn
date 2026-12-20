import { cn } from "../../lib/format";

/** Минималистичная ледяная снежинка-кристалл Frostborn. */
export function Logo({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={cn("h-8 w-8 shrink-0", className)}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="frost-logo-gradient" x1="6" y1="3" x2="26" y2="29" gradientUnits="userSpaceOnUse">
          <stop stopColor="#7dd3fc" />
          <stop offset="1" stopColor="#38bdf8" />
        </linearGradient>
      </defs>
      <path
        d="M16 2.6 27.4 9.3v13.4L16 29.4 4.6 22.7V9.3L16 2.6Z"
        fill="#38bdf8"
        fillOpacity="0.1"
        stroke="url(#frost-logo-gradient)"
        strokeWidth="1.6"
        strokeLinejoin="round"
      />
      <path
        d="M16 7.2v17.6M8.4 11.6l15.2 8.8M23.6 11.6l-15.2 8.8"
        stroke="url(#frost-logo-gradient)"
        strokeWidth="1.5"
        strokeLinecap="round"
      />
      <path
        d="m16 7.2-2.1 2.1M16 7.2l2.1 2.1M16 24.8l-2.1-2.1M16 24.8l2.1-2.1M8.4 11.6l2.8.4M8.4 11.6l.5-2.7M23.6 20.4l-2.8-.4M23.6 20.4l-.5 2.7M23.6 11.6l-2.8.4M23.6 11.6l-.5-2.7M8.4 20.4l2.8-.4M8.4 20.4l.5 2.7"
        stroke="#bae6fd"
        strokeWidth="1.3"
        strokeLinecap="round"
        strokeOpacity="0.85"
      />
      <circle cx="16" cy="16" r="1.8" fill="#f8fafc" />
    </svg>
  );
}
