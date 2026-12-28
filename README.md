# AUR Manager

AUR Manager is a graphical desktop application for browsing and managing packages from the Arch User Repository (AUR). It is written in **Rust** and uses **egui** through **eframe**. The goal is to bring common package-management tasks—discovering software, reviewing build instructions, checking updates, and installing packages—into one interface.

> **Project status:** Work in progress. This project is experimental and is not yet packaged for distribution. Features and workflows may change.

## Overview

The application uses the AUR RPC v5 interface to retrieve package information and local Arch Linux tools to inspect installed packages, compare versions, build software, and request installation. Longer-running operations run separately from the main interface to keep the GUI responsive.

AUR Manager is intended for Arch Linux and compatible distributions. It does not replace the official Arch repositories or guarantee that community-maintained packages are safe.

## Features

### Package discovery

- Search the AUR by package name or search term.
- Browse a curated selection of popular packages.
- View available metadata, including version, description, maintainer, votes, popularity, dependencies, project URL, and license.
- Select a package and inspect its information before starting an installation workflow.

The popular-package view requests a small predefined set of package names instead of downloading a complete package catalogue. This keeps the initial lookup lightweight.

### Installed packages and updates

- Load installed packages and distinguish official-repository packages from foreign packages, which commonly include AUR packages.
- Filter the installed-package list.
- Check for available updates.
- Update individual official-repository packages.
- Compare versions using Arch's `vercmp` utility.

Official updates are delegated to the system package manager. AUR updates use AUR package information and follow the application's build and installation workflow.

### AUR build and installation

Before building, the application clones the package's AUR Git repository into a local working directory and displays its `PKGBUILD` for review.

During preparation, it records the Git commit and a SHA-256 hash of the `PKGBUILD`. Before building, verification checks that:

1. The repository origin uses an expected AUR Git URL.
2. The current Git commit matches the recorded commit.
3. The working tree has no modified or untracked files.
4. The `PKGBUILD` hash matches the reviewed version.
5. `makepkg --verifysource` completes successfully.

After verification, the application can run `makepkg`, retrieve the generated package file list, and request installation through `pacman`. Build and installation output is displayed in the application, with confirmation steps for important actions.

These checks can detect certain changes between preparation and building. They do **not** prove that a PKGBUILD, upstream source, dependency, or resulting package is safe.

### Settings and logs

- Store settings in the user's XDG configuration directory.
- Configure the build directory and choose whether build files are kept.
- Enable or disable confirmation before installation.
- Select dark mode.
- Review build and installation output.

## Requirements

AUR Manager is designed for Arch Linux or an Arch-based distribution. The current implementation uses:

- Rust stable toolchain and Cargo.
- Git and `base-devel` for retrieving and building AUR packages.
- `pacman) and `pacman-contrib` for package management and update checks.
- `pkexec` and a working PolicyKit authentication agent for privileged installation requests.
- `vercmp` and `sha256sum` for version and integrity checks.
- A graphical Linux desktop environment and the native libraries required by eframe.

Install the main build and source-control dependencies:

```bash
sudo pacman -S --needed base-devel git
```

Install any other missing tools before using the features that depend on them.

## Build and run

Clone the repository and enter its directory:

```bash
git clone https://github.com/PerplexusPixel/aur-manager.git
cd aur-manager
```

Build and launch:

```bash
cargo run --release
```

Compile without launching:

```bash
cargo build --release
```

Run basic development checks:

```bash
cargo check
cargo fmt --check
```

Cargo downloads and compiles the Rust dependencies listed in `Cargo.toml`. The first build may take some time.

## Configuration

Settings are stored at `$XDG_CONFIG_HOME/aur-manager/settings.json`. If `XDG_CONFIG_HOME` is not set, the application uses `~/.config/aur-manager/settings.json`. The default build directory is `~/.cache/aur-manager/builds`.

## Security

The AUR is a community-maintained collection of build scripts. AUR packages are not reviewed or supported in the same way as packages in the official Arch repositories. A PKGBUILD contains executable instructions, so building a package can run commands with the current user's permissions and access files available to that user.

Inspect the PKGBUILD, upstream project, dependencies, and source URLs before building. Popularity, votes, hash checks, and successful source verification are not proof of trustworthiness. AUR Manager's checks are limited integrity checks; they are not a malware scanner, code audit, sandbox, or security certification.

Privileged installation can modify the operating system. Read confirmation prompts and command output carefully, and approve only operations you understand. Use the application at your own risk.

## Contributing

Bug reports and suggestions are welcome. Include relevant error output, your distribution, and reproducible steps when reporting a problem. Do not include passwords, access tokens, or other private information. Test changes on Arch Linux before describing them as working.

## License

AUR Manager is distributed under the **MIT License**. See [LICENSE](LICENSE) for the full license text.
