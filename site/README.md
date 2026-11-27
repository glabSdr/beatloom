# Beatloom website

The project website, built with React, Vite, Tailwind CSS v4 and [shadcn/ui](https://ui.shadcn.com). It supports light, dark and system themes.

```sh
npm install
npm run dev      # http://localhost:5173
npm run build    # static site in dist/ (relative paths, works on any static host or GitHub Pages)
```

- **Links:** repository, license, release and partner URLs live in `src/config.ts`.
- **Download buttons:** they point to `https://github.com/glabSdr/beatloom/releases/latest/download/<asset>`. Attach files with exactly these names to every release, or the buttons will 404:
  - `beatloom-linux-x86_64.tar.gz`
  - `beatloom-windows-x86_64.zip`
  - `beatloom-macos-arm64.tar.gz`
  - `beatloom-macos-x86_64.tar.gz`

  Each archive should hold a `beatloom/` folder containing the binary, `README.md`, `LICENSE` and `CREDITS.md`. Build the binary with `cargo build --release -p beatloom --features ai`.
- **Screenshots:** they are in `public/screenshots/`. They show the demo project and are real captures of the app.
