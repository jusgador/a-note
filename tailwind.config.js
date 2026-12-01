/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      fontFamily: {
        sans: ['"Segoe UI"', "Inter", "system-ui", "sans-serif"],
        hand: ['"Segoe Print"', '"Comic Sans MS"', "cursive"],
        mono: ['"Cascadia Code"', "Consolas", "monospace"],
      },
      boxShadow: {
        postit: "2px 4px 12px rgba(41, 37, 36, 0.12), 0 1px 2px rgba(41, 37, 36, 0.08)",
        "postit-hover": "4px 10px 22px rgba(41, 37, 36, 0.18), 0 2px 6px rgba(41, 37, 36, 0.10)",
      },
    },
  },
  plugins: [],
};
