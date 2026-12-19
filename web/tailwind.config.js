/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      fontFamily: {
        mono: ['"JetBrains Mono"', '"Fira Code"', 'ui-monospace', 'SFMono-Regular', 'monospace'],
      },
      colors: {
        terminal: {
          bg: '#0b0e14',
          panel: '#111622',
          card: '#161c2c',
          border: '#1f293d',
          muted: '#7f8ea3',
        },
      },
    },
  },
  plugins: [],
};
