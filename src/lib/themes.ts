export interface Theme {
  id: string;
  name: string;
  blurb?: string;
  vars: Record<string, string>;
  /** Accent swatches for the workspace color picker — always drawn from the
   *  theme's own palette so a custom workspace color harmonizes with it. */
  workspaceColors: string[];
}

export const DEFAULT_THEME = "codex";

export const THEMES: Theme[] = [
  {
    id: "claude",
    name: "Ember",
    blurb: "claude.ai dark",
    vars: {
      "--bg": "#181818",
      "--bg-alt": "#181818",
      "--bg-sidebar": "#252525",
      "--bg-panel": "#252525",
      "--bg-input": "#2a2a2a",
      "--bg-hover": "#303030",
      "--border": "#343434",
      "--text": "#efefef",
      "--text-dim": "#929292",
      "--accent": "#d97757",
      "--accent-dim": "#2e2e2e",
      "--on-accent": "#141413",
      "--danger": "#f85149",
      "--success": "#3fb950",
      "--link": "#d97757",
      "--thinking": "#d4a574",
      "--provider-openrouter": "#d4a574",
      "--provider-google": "#9fb3a6",
      "--provider-nvidia": "#7fb4a8",
      "--provider-cloudflare": "#d97b5a",
      "--provider-ollama": "#b1ada1",
      "--provider-custom": "#8f8878",
    },
    workspaceColors: [
      "#c15f3c", // crail
      "#d97b5a", // lighter crail
      "#d4a574", // tan
      "#e2c08d", // sand
      "#9fb3a6", // sage
      "#b1ada1", // cloudy
      "#c88a91", // muted rose
      "#e8e6e3", // pampas
    ],
  },
  {
    id: "tokyonight",
    name: "Tokyo Night",
    blurb: "tokyonight.nvim",
    vars: {
      "--bg": "#1a1b26",
      "--bg-alt": "#1a1b26",
      "--bg-panel": "#292e42",
      "--bg-input": "#292e42",
      "--bg-hover": "#283457",
      "--border": "#3b4261",
      "--text": "#c0caf5",
      "--text-dim": "#a9b1d6",
      "--accent": "#7aa2f7",
      "--accent-dim": "#3b4261",
      "--on-accent": "#16161e",
      "--danger": "#f7768e",
      "--success": "#9ece6a",
      "--link": "#7aa2f7",
      "--thinking": "#e0af68",
      "--provider-openrouter": "#e0af68",
      "--provider-google": "#9ece6a",
      "--provider-nvidia": "#73daca",
      "--provider-cloudflare": "#7aa2f7",
      "--provider-ollama": "#ff9e64",
      "--provider-custom": "#c0caf5",
    },
    workspaceColors: [
      "#f7768e", // red
      "#e0af68", // yellow
      "#9ece6a", // green
      "#73daca", // teal
      "#7aa2f7", // blue
      "#bb9af7", // purple
      "#ff9e64", // orange
      "#c0caf5", // light
    ],
  },
  {
    id: "catppuccin",
    name: "Catppuccin Mocha",
    blurb: "catppuccin/nvim mocha",
    vars: {
      "--bg": "#1e1e2e",
      "--bg-alt": "#1e1e2e",
      "--bg-panel": "#313244",
      "--bg-input": "#45475a",
      "--bg-hover": "#45475a",
      "--border": "#45475a",
      "--text": "#cdd6f4",
      "--text-dim": "#bac2de",
      "--accent": "#89b4fa",
      "--accent-dim": "#45475a",
      "--on-accent": "#11111b",
      "--danger": "#f38ba8",
      "--success": "#a6e3a1",
      "--link": "#89b4fa",
      "--thinking": "#f9e2af",
      "--provider-openrouter": "#fab387",
      "--provider-google": "#f9e2af",
      "--provider-nvidia": "#94e2d5",
      "--provider-cloudflare": "#89b4fa",
      "--provider-ollama": "#f5c2e7",
      "--provider-custom": "#a6adc8",
    },
    workspaceColors: [
      "#f38ba8", // red
      "#fab387", // peach
      "#f9e2af", // yellow
      "#a6e3a1", // green
      "#94e2d5", // teal
      "#89b4fa", // blue
      "#cba6f7", // mauve
      "#f5c2e7", // pink
    ],
  },
  {
    id: "catppuccin-macchiato",
    name: "Catppuccin Macchiato",
    blurb: "catppuccin/nvim macchiato",
    vars: {
      "--bg": "#24273a",
      "--bg-alt": "#24273a",
      "--bg-panel": "#363a4f",
      "--bg-input": "#494d64",
      "--bg-hover": "#494d64",
      "--border": "#494d64",
      "--text": "#d3dbf7",
      "--text-dim": "#b8c0e0",
      "--accent": "#8aadf4",
      "--accent-dim": "#494d64",
      "--on-accent": "#181926",
      "--danger": "#ed8796",
      "--success": "#a6da95",
      "--link": "#8aadf4",
      "--thinking": "#eed49f",
      "--provider-openrouter": "#f5a97f",
      "--provider-google": "#eed49f",
      "--provider-nvidia": "#8bd5ca",
      "--provider-cloudflare": "#8aadf4",
      "--provider-ollama": "#f5bde6",
      "--provider-custom": "#b8c0e0",
    },
    workspaceColors: [
      "#ed8796", // red
      "#f5a97f", // peach
      "#eed49f", // yellow
      "#a6da95", // green
      "#8bd5ca", // teal
      "#8aadf4", // blue
      "#c6a0f6", // mauve
      "#f5bde6", // pink
    ],
  },
  {
    id: "catppuccin-frappe",
    name: "Catppuccin Frappé",
    blurb: "catppuccin/nvim frappé",
    vars: {
      "--bg": "#303446",
      "--bg-alt": "#303446",
      "--bg-panel": "#414559",
      "--bg-input": "#51576d",
      "--bg-hover": "#51576d",
      "--border": "#51576d",
      "--text": "#e6ebfb",
      "--text-dim": "#c4cdea",
      "--accent": "#8caaee",
      "--accent-dim": "#51576d",
      "--on-accent": "#232634",
      "--danger": "#e78284",
      "--success": "#a6d189",
      "--link": "#8caaee",
      "--thinking": "#e5c890",
      "--provider-openrouter": "#ef9f76",
      "--provider-google": "#e5c890",
      "--provider-nvidia": "#81c8be",
      "--provider-cloudflare": "#8caaee",
      "--provider-ollama": "#f4b8e4",
      "--provider-custom": "#c6d0f5",
    },
    workspaceColors: [
      "#e78284", // red
      "#ef9f76", // peach
      "#e5c890", // yellow
      "#a6d189", // green
      "#81c8be", // teal
      "#8caaee", // blue
      "#ca9ee6", // mauve
      "#f4b8e4", // pink
    ],
  },
  {
    id: "catppuccin-latte",
    name: "Catppuccin Latte",
    blurb: "catppuccin/nvim latte (light)",
    vars: {
      "--bg": "#eff1f5",
      "--bg-alt": "#eff1f5",
      "--bg-panel": "#ccd0da",
      "--bg-input": "#bcc0cc",
      "--bg-hover": "#bcc0cc",
      "--border": "#bcc0cc",
      "--text": "#383b50",
      "--text-dim": "#4a4e63",
      "--accent": "#1e66f5",
      "--accent-dim": "#bcc0cc",
      "--on-accent": "#f4f6fb",
      "--danger": "#d20f39",
      "--success": "#2c7d1a",
      /* Diff highlight text stays dark in the light theme (the highlight
         background is a light tint of --danger/--success over --bg). */
      "--diff-text": "#3d4057",
      "--link": "#1a5cd6",
      "--thinking": "#8f6200",
      "--provider-openrouter": "#fe640b",
      "--provider-google": "#df8e1d",
      "--provider-nvidia": "#179299",
      "--provider-cloudflare": "#1e66f5",
      "--provider-ollama": "#ea76cb",
      "--provider-custom": "#40435a",
    },
    workspaceColors: [
      "#d20f39", // red
      "#fe640b", // peach
      "#df8e1d", // yellow
      "#40a02b", // green
      "#179299", // teal
      "#1e66f5", // blue
      "#8839ef", // mauve
      "#ea76cb", // pink
    ],
  },
  {
    id: "gruvbox",
    name: "Gruvbox",
    blurb: "gruvbox.nvim dark",
    vars: {
      "--bg": "#282828",
      "--bg-alt": "#282828",
      "--bg-panel": "#3c3836",
      "--bg-input": "#3c3836",
      "--bg-hover": "#504945",
      "--border": "#504945",
      "--text": "#ebdbb2",
      "--text-dim": "#d5c4a1",
      "--accent": "#fe8019",
      "--accent-dim": "#3c3836",
      "--on-accent": "#282828",
      "--danger": "#fb4934",
      "--success": "#b8bb26",
      "--link": "#83a598",
      "--thinking": "#fabd2f",
      "--provider-openrouter": "#fabd2f",
      "--provider-google": "#b8bb26",
      "--provider-nvidia": "#8ec07c",
      "--provider-cloudflare": "#83a598",
      "--provider-ollama": "#fe8019",
      "--provider-custom": "#ebdbb2",
    },
    workspaceColors: [
      "#fb4934", // red
      "#fabd2f", // yellow
      "#b8bb26", // green
      "#8ec07c", // aqua
      "#83a598", // blue
      "#d3869b", // purple
      "#fe8019", // orange
      "#ebdbb2", // cream
    ],
  },
  {
    id: "dracula",
    name: "Dracula",
    blurb: "dracula/nvim",
    vars: {
      "--bg": "#282a36",
      "--bg-alt": "#282a36",
      "--bg-panel": "#282a36",
      "--bg-input": "#21222c",
      "--bg-hover": "#44475a",
      "--border": "#44475a",
      "--text": "#e6e6e2",
      "--text-dim": "#b4b9d0",
      "--accent": "#bd93f9",
      "--accent-dim": "#44475a",
      "--on-accent": "#282a36",
      "--danger": "#ee6b6b",
      "--success": "#62d98a",
      "--link": "#8be9fd",
      "--thinking": "#e3e68f",
      "--provider-openrouter": "#e3e68f",
      "--provider-google": "#62d98a",
      "--provider-nvidia": "#8be9fd",
      "--provider-cloudflare": "#bd93f9",
      "--provider-ollama": "#ffb86c",
      "--provider-custom": "#f8f8f2",
    },
    workspaceColors: [
      "#ee6b6b", // red
      "#e3e68f", // yellow
      "#62d98a", // green
      "#8be9fd", // cyan
      "#bd93f9", // purple
      "#ff79c6", // pink
      "#ffb86c", // orange
      "#f8f8f2", // white
    ],
  },
  {
    id: "nord",
    name: "Nord",
    blurb: "nordic.nvim",
    vars: {
      "--bg": "#2e3440",
      "--bg-alt": "#2e3440",
      "--bg-panel": "#3b4252",
      "--bg-input": "#434c5e",
      "--bg-hover": "#3b4252",
      "--border": "#434c5e",
      "--text": "#d8dee9",
      "--text-dim": "#b8c4d8",
      "--accent": "#88c0d0",
      "--accent-dim": "#434c5e",
      "--on-accent": "#2e3440",
      "--danger": "#bf616a",
      "--success": "#a3be8c",
      "--link": "#81a1c1",
      "--thinking": "#ebcb8b",
      "--provider-openrouter": "#ebcb8b",
      "--provider-google": "#a3be8c",
      "--provider-nvidia": "#88c0d0",
      "--provider-cloudflare": "#81a1c1",
      "--provider-ollama": "#d08770",
      "--provider-custom": "#d8dee9",
    },
    workspaceColors: [
      "#bf616a", // red
      "#ebcb8b", // yellow
      "#a3be8c", // green
      "#88c0d0", // cyan
      "#81a1c1", // blue
      "#b48ead", // purple
      "#d08770", // orange
      "#d8dee9", // light
    ],
  },
  {
    id: "rose-pine",
    name: "Rose Pine",
    blurb: "rose-pine/nvim",
    vars: {
      "--bg": "#191724",
      "--bg-alt": "#191724",
      "--bg-panel": "#1f1d2e",
      "--bg-input": "#26233a",
      "--bg-hover": "#403d52",
      "--border": "#524f67",
      "--text": "#d0cee3",
      "--text-dim": "#b0abc8",
      "--accent": "#ebbcba",
      "--accent-dim": "#403d52",
      "--on-accent": "#191724",
      "--danger": "#eb6f92",
      "--success": "#9ccfd8",
      "--link": "#9ccfd8",
      "--thinking": "#f6c177",
      "--provider-openrouter": "#f6c177",
      "--provider-google": "#9ccfd8",
      "--provider-nvidia": "#31748f",
      "--provider-cloudflare": "#c4a7e7",
      "--provider-ollama": "#6e6a86",
      "--provider-custom": "#e0def4",
    },
    workspaceColors: [
      "#eb6f92", // red
      "#f6c177", // yellow
      "#9ccfd8", // teal
      "#31748f", // blue
      "#c4a7e7", // purple
      "#ebbcba", // rose
      "#6e6a86", // muted
      "#e0def4", // light
    ],
  },
  {
    id: "one-dark",
    name: "One Dark",
    blurb: "onedark.nvim",
    vars: {
      "--bg": "#282c34",
      "--bg-alt": "#282c34",
      "--bg-panel": "#2c313a",
      "--bg-input": "#3e4451",
      "--bg-hover": "#3e4451",
      "--border": "#4b5263",
      "--text": "#cbd0d9",
      "--text-dim": "#aab1bd",
      "--accent": "#61afef",
      "--accent-dim": "#4b5263",
      "--on-accent": "#282c34",
      "--danger": "#e06c75",
      "--success": "#98c379",
      "--link": "#61afef",
      "--thinking": "#e5c07b",
      "--provider-openrouter": "#e5c07b",
      "--provider-google": "#98c379",
      "--provider-nvidia": "#56b6c2",
      "--provider-cloudflare": "#61afef",
      "--provider-ollama": "#d19a66",
      "--provider-custom": "#abb2bf",
    },
    workspaceColors: [
      "#e06c75", // red
      "#e5c07b", // yellow
      "#98c379", // green
      "#56b6c2", // cyan
      "#61afef", // blue
      "#c678dd", // purple
      "#d19a66", // orange
      "#abb2bf", // light
    ],
  },
  {
    id: "monokai",
    name: "Monokai",
    blurb: "monokai.nvim",
    vars: {
      "--bg": "#272822",
      "--bg-alt": "#272822",
      "--bg-panel": "#272822",
      "--bg-input": "#49483e",
      "--bg-hover": "#49483e",
      "--border": "#49483e",
      "--text": "#e2e2dc",
      "--text-dim": "#c0bca8",
      "--accent": "#66d9ef",
      "--accent-dim": "#49483e",
      "--on-accent": "#272822",
      "--danger": "#ec4a85",
      "--success": "#97cc3f",
      "--link": "#66d9ef",
      "--thinking": "#d8cf80",
      "--provider-openrouter": "#d8cf80",
      "--provider-google": "#97cc3f",
      "--provider-nvidia": "#66d9ef",
      "--provider-cloudflare": "#ae81ff",
      "--provider-ollama": "#f8f8f2",
      "--provider-custom": "#75715e",
    },
    workspaceColors: [
      "#ec4a85", // red
      "#d8cf80", // yellow
      "#97cc3f", // green
      "#66d9ef", // cyan
      "#ae81ff", // purple
      "#fd971f", // orange
      "#f8f8f2", // white
      "#75715e", // gray
    ],
  },
  {
    id: "kanagawa",
    name: "Kanagawa",
    blurb: "kanagawa.nvim wave",
    vars: {
      "--bg": "#1f1f28",
      "--bg-alt": "#1f1f28",
      "--bg-panel": "#2a2a37",
      "--bg-input": "#363646",
      "--bg-hover": "#363646",
      "--border": "#54546d",
      "--text": "#dcd7ba",
      "--text-dim": "#9cabca",
      "--accent": "#7e9cd8",
      "--accent-dim": "#363646",
      "--on-accent": "#1f1f28",
      "--danger": "#c34043",
      "--success": "#76946a",
      "--link": "#7fb4ca",
      "--thinking": "#dca561",
      "--provider-openrouter": "#dca561",
      "--provider-google": "#76946a",
      "--provider-nvidia": "#6a9589",
      "--provider-cloudflare": "#7e9cd8",
      "--provider-ollama": "#7fb4ca",
      "--provider-custom": "#dcd7ba",
    },
    workspaceColors: [
      "#c34043", // red
      "#dca561", // yellow
      "#76946a", // green
      "#6a9589", // teal
      "#7e9cd8", // blue
      "#957fb8", // purple
      "#7fb4ca", // cyan
      "#dcd7ba", // light
    ],
  },
  {
    id: "everforest",
    name: "Everforest",
    blurb: "everforest.nvim dark",
    vars: {
      "--bg": "#2d353b",
      "--bg-alt": "#2d353b",
      "--bg-panel": "#343f44",
      "--bg-input": "#3d484d",
      "--bg-hover": "#475258",
      "--border": "#475258",
      "--text": "#e6dece",
      "--text-dim": "#bfc4b8",
      "--accent": "#83c092",
      "--accent-dim": "#475258",
      "--on-accent": "#2d353b",
      "--danger": "#e67e80",
      "--success": "#a7c080",
      "--link": "#7fbbb3",
      "--thinking": "#dbbc7f",
      "--provider-openrouter": "#dbbc7f",
      "--provider-google": "#a7c080",
      "--provider-nvidia": "#83c092",
      "--provider-cloudflare": "#7fbbb3",
      "--provider-ollama": "#e69875",
      "--provider-custom": "#d3c6aa",
    },
    workspaceColors: [
      "#e67e80", // red
      "#dbbc7f", // yellow
      "#a7c080", // green
      "#83c092", // teal
      "#7fbbb3", // blue
      "#d699b6", // purple
      "#e69875", // orange
      "#d3c6aa", // light
    ],
  },
  {
    id: "codex",
    name: "Onyx",
    blurb: "OpenAI Codex app — near-black, neutral, white primary",
    vars: {
      "--bg": "#121212",
      "--bg-alt": "#121212",
      "--bg-panel": "#1b1b1b",
      "--bg-input": "#222222",
      "--bg-hover": "#292929",
      "--border": "#313131",
      "--text": "#c4c4c4",
      "--text-dim": "#9b9b9b",
      "--accent": "#e2e2e2",
      "--accent-dim": "#363636",
      "--on-accent": "#121212",
      "--danger": "#f27a7a",
      "--success": "#3fb27f",
      "--link": "#7fb0ff",
      "--thinking": "#c9c9c9",
      "--provider-openrouter": "#d6d6d6",
      "--provider-google": "#8fb4e3",
      "--provider-nvidia": "#9dd6b0",
      "--provider-cloudflare": "#c9b8e8",
      "--provider-ollama": "#e0b48a",
      "--provider-custom": "#a8a8a8",
    },
    workspaceColors: [
      "#e2e2e2", // white
      "#9b9b9b", // gray
      "#ff6b6b", // red
      "#e0b48a", // orange
      "#d7c59a", // sand
      "#3fb27f", // green
      "#7fb0ff", // blue
      "#c9b8e8", // lilac
    ],
  },
  {
    id: "github-dimmed",
    name: "GitHub Dimmed",
    blurb: "github dark dimmed — soft slate, low glare",
    vars: {
      "--bg": "#22272e",
      "--bg-alt": "#22272e",
      "--bg-panel": "#2d333b",
      "--bg-input": "#373e47",
      "--bg-hover": "#3d444e",
      "--border": "#444c56",
      "--text": "#adbac7",
      "--text-dim": "#909dab",
      "--accent": "#539bf5",
      "--accent-dim": "#373e47",
      "--on-accent": "#1c2128",
      "--danger": "#e5534b",
      "--success": "#57ab5a",
      "--link": "#6cb6ff",
      "--thinking": "#c69026",
      "--provider-openrouter": "#c69026",
      "--provider-google": "#57ab5a",
      "--provider-nvidia": "#4cc2b3",
      "--provider-cloudflare": "#539bf5",
      "--provider-ollama": "#e0823d",
      "--provider-custom": "#adbac7",
    },
    workspaceColors: [
      "#e5534b", // red
      "#c69026", // yellow
      "#57ab5a", // green
      "#4cc2b3", // teal
      "#539bf5", // blue
      "#b083f0", // purple
      "#e0823d", // orange
      "#adbac7", // light
    ],
  },
  {
    id: "solarized-dark",
    name: "Solarized Dark",
    blurb: "solarized dark — teal-tinted, designed for low eye strain",
    vars: {
      "--bg": "#002b36",
      "--bg-alt": "#002b36",
      "--bg-panel": "#073642",
      "--bg-input": "#0b3f4c",
      "--bg-hover": "#0f4a58",
      "--border": "#1c5160",
      "--text": "#93a1a1",
      "--text-dim": "#839496",
      "--accent": "#268bd2",
      "--accent-dim": "#0f4a58",
      "--on-accent": "#fdf6e3",
      "--danger": "#dc322f",
      "--success": "#859900",
      "--link": "#2aa198",
      "--thinking": "#b58900",
      "--provider-openrouter": "#b58900",
      "--provider-google": "#859900",
      "--provider-nvidia": "#2aa198",
      "--provider-cloudflare": "#268bd2",
      "--provider-ollama": "#cb4b16",
      "--provider-custom": "#93a1a1",
    },
    workspaceColors: [
      "#dc322f", // red
      "#b58900", // yellow
      "#859900", // green
      "#2aa198", // cyan
      "#268bd2", // blue
      "#6c71c4", // violet
      "#cb4b16", // orange
      "#93a1a1", // light
    ],
  },
  {
    id: "ayu-mirage",
    name: "Ayu Mirage",
    blurb: "ayu mirage — muted blue-grey with warm accent",
    vars: {
      "--bg": "#1f2430",
      "--bg-alt": "#1f2430",
      "--bg-panel": "#252b38",
      "--bg-input": "#2d3342",
      "--bg-hover": "#33415e",
      "--border": "#3a4258",
      "--text": "#cccac2",
      "--text-dim": "#a0a3ad",
      "--accent": "#ffcc66",
      "--accent-dim": "#33415e",
      "--on-accent": "#1f2430",
      "--danger": "#f28779",
      "--success": "#87d96c",
      "--link": "#73d0ff",
      "--thinking": "#ffad66",
      "--provider-openrouter": "#ffad66",
      "--provider-google": "#87d96c",
      "--provider-nvidia": "#95e6cb",
      "--provider-cloudflare": "#73d0ff",
      "--provider-ollama": "#f29e74",
      "--provider-custom": "#cccac2",
    },
    workspaceColors: [
      "#f28779", // red
      "#ffcc66", // yellow
      "#87d96c", // green
      "#95e6cb", // teal
      "#73d0ff", // blue
      "#dfbfff", // purple
      "#ffad66", // orange
      "#cccac2", // light
    ],
  },
  {
    id: "palenight",
    name: "Palenight",
    blurb: "material palenight — soft violet-grey",
    vars: {
      "--bg": "#292d3e",
      "--bg-alt": "#292d3e",
      "--bg-panel": "#32364a",
      "--bg-input": "#3a3f58",
      "--bg-hover": "#444a66",
      "--border": "#464c69",
      "--text": "#a6accd",
      "--text-dim": "#8f95b8",
      "--accent": "#82aaff",
      "--accent-dim": "#444a66",
      "--on-accent": "#1e2132",
      "--danger": "#f07178",
      "--success": "#b6d98a",
      "--link": "#89ddff",
      "--thinking": "#ffcb6b",
      "--provider-openrouter": "#ffcb6b",
      "--provider-google": "#b6d98a",
      "--provider-nvidia": "#7fd1c0",
      "--provider-cloudflare": "#82aaff",
      "--provider-ollama": "#f78c6c",
      "--provider-custom": "#a6accd",
    },
    workspaceColors: [
      "#f07178", // red
      "#ffcb6b", // yellow
      "#b6d98a", // green
      "#7fd1c0", // teal
      "#82aaff", // blue
      "#c792ea", // purple
      "#f78c6c", // orange
      "#a6accd", // light
    ],
  },
  {
    id: "night-owl",
    name: "Night Owl",
    blurb: "night owl — deep navy, soft contrast",
    vars: {
      "--bg": "#011627",
      "--bg-alt": "#011627",
      "--bg-panel": "#0b2136",
      "--bg-input": "#112a42",
      "--bg-hover": "#173450",
      "--border": "#1d3b57",
      "--text": "#c5d3e0",
      "--text-dim": "#8a9fb5",
      "--accent": "#82aaff",
      "--accent-dim": "#173450",
      "--on-accent": "#011627",
      "--danger": "#ef6b73",
      "--success": "#7fd99a",
      "--link": "#7fdbca",
      "--thinking": "#e5c37a",
      "--provider-openrouter": "#e5c37a",
      "--provider-google": "#7fd99a",
      "--provider-nvidia": "#7fdbca",
      "--provider-cloudflare": "#82aaff",
      "--provider-ollama": "#f2a56b",
      "--provider-custom": "#c5d3e0",
    },
    workspaceColors: [
      "#ef6b73", // red
      "#e5c37a", // yellow
      "#7fd99a", // green
      "#7fdbca", // teal
      "#82aaff", // blue
      "#c792ea", // purple
      "#f2a56b", // orange
      "#c5d3e0", // light
    ],
  },
  {
    id: "graphite",
    name: "Graphite",
    blurb: "cool neutral grey — calm, no colour cast",
    vars: {
      "--bg": "#1c1e21",
      "--bg-alt": "#1c1e21",
      "--bg-panel": "#25282c",
      "--bg-input": "#2b2f34",
      "--bg-hover": "#32363c",
      "--border": "#383d44",
      "--text": "#d4d7dc",
      "--text-dim": "#9298a1",
      "--accent": "#6fa8dc",
      "--accent-dim": "#32363c",
      "--on-accent": "#13161a",
      "--danger": "#ec7a7a",
      "--success": "#6cc58c",
      "--link": "#7db4e6",
      "--thinking": "#d6b673",
      "--provider-openrouter": "#d6b673",
      "--provider-google": "#6cc58c",
      "--provider-nvidia": "#6dc4b4",
      "--provider-cloudflare": "#6fa8dc",
      "--provider-ollama": "#e0a070",
      "--provider-custom": "#b8bdc5",
    },
    workspaceColors: [
      "#ec7a7a", // red
      "#d6b673", // yellow
      "#6cc58c", // green
      "#6dc4b4", // teal
      "#6fa8dc", // blue
      "#b29be0", // purple
      "#e0a070", // orange
      "#d4d7dc", // light
    ],
  },
  {
    id: "mocha-warm",
    name: "Mocha",
    blurb: "warm brown-grey with amber accent",
    vars: {
      "--bg": "#1e1b18",
      "--bg-alt": "#1e1b18",
      "--bg-panel": "#282420",
      "--bg-input": "#2f2a26",
      "--bg-hover": "#37322d",
      "--border": "#3e3832",
      "--text": "#e3dcd2",
      "--text-dim": "#a39a8e",
      "--accent": "#d9a45b",
      "--accent-dim": "#37322d",
      "--on-accent": "#1e1b18",
      "--danger": "#e57a6e",
      "--success": "#8fbf7f",
      "--link": "#d9a45b",
      "--thinking": "#c9b27c",
      "--provider-openrouter": "#c9b27c",
      "--provider-google": "#8fbf7f",
      "--provider-nvidia": "#7fb5a6",
      "--provider-cloudflare": "#d98a5b",
      "--provider-ollama": "#b8a58c",
      "--provider-custom": "#a39a8e",
    },
    workspaceColors: [
      "#e57a6e", // red
      "#d9a45b", // amber
      "#8fbf7f", // green
      "#7fb5a6", // teal
      "#8fa9c9", // blue
      "#b995b8", // mauve
      "#d98a5b", // orange
      "#e3dcd2", // cream
    ],
  },
  {
    id: "oceanic-teal",
    name: "Oceanic Teal",
    blurb: "deep sea green-grey, restful teal accent",
    vars: {
      "--bg": "#16201f",
      "--bg-alt": "#16201f",
      "--bg-panel": "#1e2b2a",
      "--bg-input": "#243433",
      "--bg-hover": "#2b3d3c",
      "--border": "#304644",
      "--text": "#cfdcd9",
      "--text-dim": "#8ea3a0",
      "--accent": "#4fc1b0",
      "--accent-dim": "#2b3d3c",
      "--on-accent": "#0f1717",
      "--danger": "#ec7b7b",
      "--success": "#7fd08a",
      "--link": "#6fd0e0",
      "--thinking": "#dbc27a",
      "--provider-openrouter": "#dbc27a",
      "--provider-google": "#7fd08a",
      "--provider-nvidia": "#4fc1b0",
      "--provider-cloudflare": "#7fa8e8",
      "--provider-ollama": "#e6a070",
      "--provider-custom": "#cfdcd9",
    },
    workspaceColors: [
      "#ec7b7b", // red
      "#dbc27a", // yellow
      "#7fd08a", // green
      "#4fc1b0", // teal
      "#6fd0e0", // cyan
      "#7fa8e8", // blue
      "#b79be0", // purple
      "#cfdcd9", // light
    ],
  },
  {
    id: "paper-light",
    name: "Paper",
    blurb: "light — soft warm grey paper, no white glare",
    vars: {
      "--bg": "#f3f1ed",
      "--bg-alt": "#f3f1ed",
      "--bg-panel": "#e9e6e0",
      "--bg-input": "#e2dfd8",
      "--bg-hover": "#dbd7cf",
      "--border": "#d0ccc3",
      "--text": "#34322e",
      "--text-dim": "#615e57",
      "--accent": "#b5532f",
      "--accent-dim": "#dbd7cf",
      "--on-accent": "#f3f1ed",
      "--danger": "#c0392b",
      "--success": "#3d7a3a",
      "--diff-text": "#3a3835",
      "--link": "#9a4624",
      "--thinking": "#8a6a1f",
      "--provider-openrouter": "#b5532f",
      "--provider-google": "#8a6a1f",
      "--provider-nvidia": "#2f7d72",
      "--provider-cloudflare": "#3b6fb5",
      "--provider-ollama": "#a0527a",
      "--provider-custom": "#615e57",
    },
    workspaceColors: [
      "#c0392b", // red
      "#b5532f", // rust
      "#8a6a1f", // ochre
      "#3d7a3a", // green
      "#2f7d72", // teal
      "#3b6fb5", // blue
      "#7a5aa6", // violet
      "#615e57", // grey
    ],
  },
  {
    id: "solarized-light",
    name: "Solarized Light",
    blurb: "solarized light (light) — warm paper, no white glare",
    vars: {
      "--bg": "#fdf6e3",
      "--bg-alt": "#fdf6e3",
      "--bg-panel": "#eee8d5",
      "--bg-input": "#e6dfc8",
      "--bg-hover": "#ddd6c0",
      "--border": "#d3ccb4",
      "--text": "#3f535a",
      "--text-dim": "#586e75",
      "--accent": "#1f78b8",
      "--accent-dim": "#ddd6c0",
      "--on-accent": "#fdf6e3",
      "--danger": "#c42b28",
      "--success": "#5f7a00",
      "--diff-text": "#3a4a50",
      "--link": "#1a6f8a",
      "--thinking": "#8a6500",
      "--provider-openrouter": "#cb4b16",
      "--provider-google": "#b58900",
      "--provider-nvidia": "#1f8a82",
      "--provider-cloudflare": "#1f78b8",
      "--provider-ollama": "#d33682",
      "--provider-custom": "#586e75",
    },
    workspaceColors: [
      "#c42b28", // red
      "#cb4b16", // orange
      "#b58900", // yellow
      "#5f7a00", // green
      "#1f8a82", // cyan
      "#1f78b8", // blue
      "#6c71c4", // violet
      "#d33682", // magenta
    ],
  },
];

export function themeById(id: string): Theme {
  return THEMES.find((t) => t.id === id) ?? THEMES[0];
}

let injected = false;
export function injectThemeStyles(): void {
  if (injected || typeof document === "undefined") return;
  injected = true;
  const css = THEMES.map((t) => {
    const vars = Object.entries(t.vars)
      .map(([k, v]) => `${k}:${v};`)
      .join("");
    return `[data-theme="${t.id}"]{${vars}}`;
  }).join("\n");
  const el = document.createElement("style");
  el.id = "coder-theme-styles";
  el.textContent = css;
  document.head.appendChild(el);
}
