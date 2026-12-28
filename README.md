# AUR Manager

AUR Manager is a graphical desktop application for browsing and managing packages from the Arch User Repository (AUR). It is written in **Rust** and uses **egui** through **eframe**. Its goal is to bring common package-management tasks—discovering software, reviewing build instructions, checking updates, and installing packages—into one interface.

> **Project status:** Work in progress. This project is experimental and is not yet packaged for distribution. Features and workflows may change during development.

## Overview

The application uses the AUR RPC v5 interface to retrieve package information and local Arch Linux command-line tools to inspect installed packages, compare versions, build software, and request installation. Longer-running operations are handled separately from the main interface so that package tasks do not need to freeze normal GUI interaction.

AUR Manager is intended for Arch Linux and compatible distributions. It does not replace the official Arch repositories, and it cannot guarantee that community-maintained packages are safe.

## Features

### Package discovery

- Search the AUR by package name or search term.
- Retrieve package information through the AUR RPC v5 API.
- Browse a curated selection of popular packages.
- View available metadata such as version, description, maintainer, votes, popularity, dependencies, optional dependencies, project URL, and license.
- Select a package and inspect its information before beginning an installation workflow.

The popular-package view requests a small predefined set of package names instead of downloading a complete package catalogue. This keeps the initial lookup lightweight.

### Installed packages and updates

- Load packages currently installed on the system.
- Distinguish packages from official repositories from foreign packages, which commonly include AUR packages.
- Filter the installed-package list.
- Check for available updates.
- Update individual official-repository packages.
- Compare installed and available versions using Arch's `vercmp` utility.

Official package updates are delegated to the system package manager. AUR updates use information from the AUR and follow the application's build and installation workflow. Results depend on the data returned by the local system tools and AUR services.

### AUR build and installation

Before building a package, the application clones its AUR Git repository into a local working directory and displays its `PKGBUILD) for review.

The application records the Git commit and a SHA-256 hash of the `PKGBUILD` during preparation. Before building, its verification process checks that:

1. The repository origin uses an expected AUR Git URL.
2. The current Git commit matches the recorded commit.
3. The working tree contains no modified or untracked files.
4. The `PKGBUILD` hash matches the reviewed version.
5. `makepkg --verifysource` completes successfully.

After verification, the application can run `makepkg`, retrieve the generated package file list, and request installation through `pacman). Build and installation output is displayed in the application, with confirmation steps for important actions.

These checks can help detect changes between preparation and building. They do **not** prove that a PKGBUILD, upstream source, dependency, or resulting package is safe.

### Settings and operation logs

- Store settings in the user's XDG configuration directory.
- Configure the package build directory.
- Choose whether build files should be kept.
- Enable or disable confirmation before installation.
- Select the dark-mode setting.
- Review output from build and installation operations.

## Requirements

AUR Manager is designed for Arch Linux or an Arch-based distribution. The current implementation uses:

- Rust stable toolchain and Cargo.
- Git, to retrieve AUR repositories.
- `base-devel`, which provides tools required by `makepkg`.
- `pacman), for package management and installation.
- `pacman-contrib), for utilities such as `checkupdates`.
- `pkexec` and a working PolicyKit authentication agent for privileged installation requests.
- `vercmp`, for Arch package version comparison.
- `sha256sum`, for checking the PKGBUILD hash.
- A graphical Linux desktop environment and the native libraries required by eframe.

Install the main build and source-control dependencies with:

```bash
sudo pacman -S --needed base-devel git
```

Install any other missing tools before using the features that depend on them.

## Build and run

Clone the repository:

```bash
git clone https://github.com/PerplexusPixel/aur-manager.git
cd aur-manager
```

Build and launch the application:

```bash
cargo run --release
```

To compile without launching:

```bash
cargo build --release
```

For basic development checks:

```bash
cargo check
cargo fmt --check
```

Cargo downloads and compiles the Rust dependencies listed in `Cargo.toml`. The first build may take some time.

## Configuration

Settings are stored at:

```text
$XDG_CONFIG_HOME/aur-manager/settings.json
```

If `XDG_CONFIG_HOME` is not set, the application uses:

```text
~/.config/aur-manager/settings.json
```

Build files are stored in the configured build directory. The default is `~/.cache/aur-manager/builds`.

## Security

The AUR is a community-maintained collection of build scripts. AUR packages are not reviewed or supported in the same way as packages in the official Arch repositories. A PKGBUILD contains executable build instructions, so building a package can run commands with the permissions of the current user and access files available to that user.

Inspect a package's PKGBUILD, upstream project, maintainers, dependencies, and source URLs before building. Do not treat popularity, votes, a successful hash check, or successful source verification as proof of trustworthiness. The checks in AUR Manager are limited integrity checks; they are not a malware scanner, code audit, sandbox, or security certification.

Privileged installation can modify the operating system. Read confirmation prompts and command output carefully, and approve only operations you understand. Use the application at your own risk.

## Contributing

Bug reports and suggestions are welcome. When reporting an issue, include the relevant error output, your distribution, and the steps needed to reproduce it. Do not include passwords, access tokens, or other private information.

Contributions should keep package operations understandable, preserve clear confirmation steps, and avoid blocking the GUI during long-running tasks. Test changes on an Arch Linux system before describing them as working.

## License

AUR Manager is distributed under the **MIT License**. See [LICENSE](LICENSE) for the full license text.
