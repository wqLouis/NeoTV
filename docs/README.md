# NeoTV

A modern video streaming application for desktop and mobile, built with Tauri 2 and SvelteKit.

## Features

- **Multi-source video search** across multiple free video APIs
- **HLS video playback** with ad filtering via FFmpeg
- **Douban recommendations** on the home page
- **History & Favorites** with local storage persistence
- **Cross-platform** - Windows, macOS, Linux, and Android support

## Tech Stack

| Layer     | Technology                          | Purpose                         |
| --------- | ----------------------------------- | ------------------------------- |
| Framework | Tauri 2.x                           | Native desktop/mobile app shell |
| Frontend  | SvelteKit 3 + Svelte 5 + TypeScript | Reactive UI                     |
| Styling   | TailwindCSS v4                      | Utility-first CSS               |
| Video     | hls.js + Rust loader                | HLS playback                    |
| State     | Svelte Stores                       | Reactive state management       |

## Quick Start

```bash
# Install dependencies
bun install

# Start development server
bun run dev

# Build for production
bun run build
```

## Documentation

| Document                           | Description                                 |
| ---------------------------------- | ------------------------------------------- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | System architecture and design overview     |
| [STORES.md](STORES.md)             | State management with Svelte stores         |
| [API_SOURCES.md](API_SOURCES.md)   | Third-party API source catalogue            |
| [SIGNING.md](SIGNING.md)           | Windows code signing setup for CI/CD builds |

## Build Scripts

| Platform | Command                      | Output                   |
| -------- | ---------------------------- | ------------------------ |
| Linux    | `./scripts/build-linux.sh`   | `dist-linux/neotv`       |
| Windows  | `./scripts/build-windows.sh` | `dist-windows/neotv.exe` |
| Android  | `./scripts/build-android.sh` | APK                      |

For cross-compiling from Linux to Windows:

```bash
./scripts/build-windows.sh
```

## Keyboard navigation

The UI uses native focus management, so every interactive element is reachable with
<kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> and activated with <kbd>Enter</kbd> or
<kbd>Space</kbd>. The player additionally supports <kbd>Space</kbd>/<kbd>k</kbd> (play/pause),
<kbd>←</kbd>/<kbd>→</kbd> (±5s), <kbd>Shift</kbd>+<kbd>←</kbd>/<kbd>→</kbd> (±30s), <kbd>j</kbd>/<kbd>l</kbd> (±10s),
<kbd>↑</kbd>/<kbd>↓</kbd> (volume), <kbd>m</kbd> (mute) and <kbd>f</kbd> (fullscreen). Double-clicking
the left or right half of the video seeks ±10s.

## Project Structure

```
NeoTV/
├── src/                      # Frontend (SvelteKit)
│   ├── lib/
│   │   ├── api/             # API clients
│   │   ├── components/      # UI components
│   │   │   └── ui/sonner/  # Toast host
│   │   ├── ui/             # Owned primitives (Button, Menu, PosterCard…)
│   │   └── stores/          # Svelte stores
│   └── routes/              # SvelteKit pages
├── src-tauri/               # Rust backend
└── docs/                    # Documentation
```

## License

Apache-2.0
