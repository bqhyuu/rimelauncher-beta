<div align="center">
  <img src="https://rimelauncher.com" alt="RimeLauncher Logo" width="110" />
  <h1>RimeLauncher</h1>
  <p>Desktop Minecraft launcher built with Rust, Tauri 2 and TypeScript. Runs on Linux, Windows and macOS.</p>
  <p>
    <a href="https://rimelauncher.com">
      <img src="https://shields.io" alt="Official Website" />
    </a>
  </p>
</div>

---

## Features

- Play Vanilla, Fabric, Quilt, Forge and NeoForge
- Pick a specific loader build before installing (recommended or beta)
- Automatic Eclipse Temurin Java setup (8 / 17 / 21)
- Local mods, resource packs and shader management
- Server list with ping
- Skins, capes and wallpapers built in
- Interface in 20 languages

---

## Project structure

- `src/` - TypeScript frontend (`main.ts`, `ui/`, `styles/`)
- `src-tauri/` - Rust backend crate and Tauri configuration
- `agent-src/` - Java source for the in-game skin agent
- `bootstrapper/` - Small Windows program that downloads and starts the installer
- `packaging/linux/` - Linux desktop entry, user-local installer, and Arch `PKGBUILD`
- `scripts/` - Local runner and asset build utilities
- `tests/` - Frontend parser tests
- `public/` - Static assets (fonts, loader icons, wallpapers)

---

## Development

```bash
npm install
npm test
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri dev
```

Quick run on Linux using an existing release build:

```bash
./scripts/run.sh
```

> By default on Linux, the launcher UI runs with `WEBKIT_DISABLE_DMABUF_RENDERER=1`
> for WebKitGTK driver stability while stripping those variables before spawning
> `java` so the game uses hardware OpenGL/Vulkan directly. Pass `RIME_GPU=1` to
> enable hardware rendering for the launcher window itself.

---

## Building packages

```bash
npm run build:linux          # Linux (.deb, .rpm, .AppImage)
npm run build:exe            # Windows (.exe NSIS installer on Windows)
npm run build:exe:cross      # Windows (.exe cross-compiled from Linux)
npm run build:dmg:universal  # macOS Universal (.dmg on macOS)
```

### Linux build dependencies

- **Debian / Ubuntu:** `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev libxdo-dev file patchelf rpm`
- **Fedora:** `sudo dnf install webkit2gtk4.1-devel gtk3-devel libayatana-appindicator-gtk3-devel librsvg2-devel openssl-devel libxdo-devel file patchelf rpm-build`
- **Arch Linux:** `sudo pacman -S webkit2gtk-4.1 gtk3 libayatana-appindicator librsvg openssl xdotool file patchelf base-devel`

---

## Data locations

- **Launcher runtime data, manifests, caches, and managed JREs:** `~/.rimelauncher` (`%USERPROFILE%\.rimelauncher` on Windows)
- **Default game directory:** `~/.minecraft` on Linux, `%APPDATA%\.minecraft` on Windows, `~/Library/Application Support/minecraft` on macOS
- **Isolated profile instances (when enabled):** `~/.rimelauncher/instances/<profile>`

---

## Contributing

Fork the repository, make your change, and open a pull request. Issue reports
are welcome too. Keep changes small and match the existing code style.

---

## License

PolyForm Noncommercial License 1.0.0 - see [LICENSE](LICENSE).

You may use, study, and contribute to this source. Commercial use is not
allowed.

Not affiliated with Mojang Studios or Microsoft.
