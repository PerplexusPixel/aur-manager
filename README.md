# AUR Manager

A desktop graphical interface for managing Arch User Repository (AUR) packages, written in Rust with [egui](https://github.com/emilk/egui) and [eframe](https://github.com/emilk/egui/tree/master/crates/eframe).

> **Status:** Work in progress. The application is under active development and has not yet been packaged for distribution.

## Features

- Search the AUR using its RPC interface.
- Browse a curated selection of popular packages.
- View installed packages and check for available updates.
- Handle official-repository and AUR package updates individually.
- Preview PKGBUILD files before building.
- Inspect source information and verify source files before building.
- Build AUR packages with `makepkg` and install generated packages through the system package manager.
- Review operation logs and confirm actions in the GUI.

## Requirements

- Arch Linux or an Arch-based distribution.
- Rust toolchain (stable; Rust 1.85 or newer for the 2024 edition).
- `base-devel` and `git`.
- A working graphical Linux desktop environment.
- `pkexec` for privileged package installation.

Install the system build dependencies:

```bash
sudo pacman -S --needed base-devel git
```

## Build and run

Clone the repository:

```bash
git clone https://github.com/PerplexusPixel/aur-manager.git
cd aur-manager
```

Build and run:

```bash
cargo run --release
```

To build without launching:

```bash
cargo build --release
```

## Security notes

AUR packages are community-submitted build recipes and are not equivalent to packages from the official Arch repositories. Review a package's PKGBUILD and upstream sources before building it. Source verification checks do not guarantee that a package is safe or trustworthy.

This application can invoke package-building and installation tools. Only use it when you understand and approve the package operations being performed. Privileged installation should be explicitly confirmed.

## Development

Check the project:

```bash
cargo check
cargo fmt --check
```

## License

This project is licensed under the MIT License. See [LICENSE](LICENSE).
