/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        frost: {
          bg: "#0b0f17",
          sidebar: "#111827",
          card: "#161f30",
          accent: "#38bdf8",
          "accent-hover": "#7dd3fc",
          text: "#f8fafc",
          muted: "#94a3b8",
          success: "#34d399",
          warning: "#fbbf24",
          danger: "#f87171",
        },
      },
      fontFamily: {
        sans: ['"Inter Variable"', "Inter", '"Segoe UI"', "system-ui", "sans-serif"],
        mono: ['"JetBrains Mono Variable"', '"Cascadia Mono"', "Consolas", "monospace"],
      },
      boxShadow: {
        "accent-glow": "0 10px 15px -3px rgb(14 165 233 / 0.2), 0 4px 6px -4px rgb(14 165 233 / 0.2)",
        "progress-glow": "0 0 12px rgba(56, 189, 248, 0.35)",
      },
      keyframes: {
        "frost-fade-in": {
          from: { opacity: "0" },
          to: { opacity: "1" },
        },
        "frost-modal-in": {
          from: { opacity: "0", transform: "translateY(6px) scale(0.985)" },
          to: { opacity: "1", transform: "translateY(0) scale(1)" },
        },
        "frost-toast-in": {
          from: { opacity: "0", transform: "translateX(10px)" },
          to: { opacity: "1", transform: "translateX(0)" },
        },
        "frost-progress": {
          "0%": { transform: "translateX(-100%)" },
          "100%": { transform: "translateX(350%)" },
        },
      },
      animation: {
        "fade-in": "frost-fade-in 160ms ease-out",
        "modal-in": "frost-modal-in 180ms ease-out",
        "toast-in": "frost-toast-in 180ms ease-out",
      },
    },
  },
  plugins: [],
};
