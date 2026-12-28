# AUR Manager

AUR Manager is a graphical desktop application for browsing and managing packages from the Arch User Repository (AUR). It is written in **Rust** and uses **egui** through **eframe** to provide a native interface. The goal is to bring common AUR tasks—discovering packages, reviewing build instructions, checking updates, and installing software—into one application rather than requiring every step to be performed manually in a terminal.

> **Project status:** Work in progress. This project is experimental and is not yet packaged for distribution. Features, interface details, and internal workflows may change.

## Overview

The application connects to the official AUR RPC v5 interface to retrieve package information. It also uses local Arch Linux command-line tools to inspect installed packages, compare versions, build packages, and request installation. Longer-running tasks are handled outside the main interface thread so that searches and package operations do not need to block normal GUI interaction.

AUR Manager is intended for Arch Linux and compatible distributions. It is not an alternative to the official Arch package repositories, and it does not make community-maintained AUR packages inherently safe.

## Features

### Package discovery

- Search the AUR by package name or search term.
- Retrieve package metadata through the AUR RPC v5 API.
- Browse a curated list of popular packages.
- View useful package details, including version, description, maintainer, votes, popularity, dependencies, optional dependencies, project URL, and license information when supplied by the AUR.
- Select a package to inspect it before starting an installation workflow.

The popular-package view uses a small predefined selection of package names rather than downloading a complete package catalogue. This keeps the initial lookup lightweight.

### Installed packages and updates

- Load the packages currently installed on the system.
- Distinguish packages installed from official repositories from foreign packages, which commonly include AUR packages.
- Filter the installed-package list.
- Check for available updates.
- Handle individual official-repository package updates.
- Compare installed and available versions using Arch's `vercmp` utility.

Official package updates are delegated to the system package manager. AUR updates use package information from the AUR and follow the application's build and installation workflow. Update availability depends on the information returned by the relevant system tools and AUR services.

### AUR build and installation workflow

Before building an AUR package, the application prepares a local working directory by cloning the package's AUR Git repository. It displays the package's `PKGBUILD` so that the build instructions can be reviewed.

The workflow records the Git commit and a SHA-256 hash of the `PKGBUILD` at preparation time. Before proceeding, source verification checks that:

1. The repository's origin points to an expected AUR Git URL.
2. The current Git commit matches the commit recorded during preparation.
3. The working tree has no modified or untracked files.
4. The `PKGBUILD` hash matches the reviewed version.
5. `makepkg --verifysource` completes successfully.

After verification, the application can run `makepkg` to build the package, obtain the generated package file list, and request installation through `pacman`. The application provides operation logs and confirmation steps so that the user can review what is happening.

**Important:** These checks help detect certain changes between review and build. They do not prove that the PKGBUILD, upstream source code, dependencies, or resulting package are safe.

### Settings and logs

- Save application settings under the user's XDG configuration directory.
- Configure the build directory.
- Choose whether build files should be kept.
- Enable or disable confirmation before installation.
- Choose the interface's dark-mode setting.
- Review output from build and installation operations in the application.

## Requirements

AUR Manager is designed for Arch Linux or an Arch-based distribution. The following tools are used by the current implementation:

- Rust stable toolchain and Cargo.
- Git, for retrieving AUR package repositories.
- `base-devel`, which provides the standard tools needed for `makepkg`.
- `pacman`, for package installation and system package management.
- `pacman-contrib`, for tools such as `checkupdates`.
- `pkexec` and a working PolicyKit authentication agent for privileged installation requests.
- `vercmp`, for comparing Arch package versions.
- `sha256sum`, for checking the reviewed PKGBUILD hash.
- A working graphical Linux desktop environment and the native libraries required by eframe.

Install the main build and source-control dependencies with:

```bash
sudo pacman -S --needed base-devel git
```

Install any additional tools that are missing from your system before using the corresponding application features.

## Build and run

Clone the repository:

```bash
git clone https://github.com/PerplexusPixel/aur-manager.git
cd aur-manager
```

Build and launch the application in release mode:

```bash
cargo run --release
```

To compile without launching:

```bash
cargo build --release
```

For development checks, run:

```bash
cargo check
cargo fmt --check
```

Cargo downloads and compiles the Rust dependencies listed in `Cargo.toml). The first build may take some time.

## Configuration

Settings are stored in:

```text
$XDG_CONFIG_HOME/aur-manager/settings.json
```

If `XDG_CONFIG_HOME` is not set, the application uses:

```text
~/.config/aur-manager/settings.json
```

Build files are stored in the configured build directory. The default location is under `~/.cache/aur-manager/builds`.

## Security and responsible use

The AUR is a community-maintained collection of build scripts. AUR packages are not reviewed or supported in the same way as packages in the official Arch Linux repositories. A PKGBUILD is executable build logic, not merely a package description. Building a package can execute commands as the regular user, access files available to that user, and download or process external sources.

Always inspect the PKGBUILD and consider the package's upstream project, maintainers, dependencies, and source URLs before building. Do not assume that popularity, votes, a maintainer name, a successful hash check, or successful source verification establishes that a package is trustworthy. The verification steps in this application are integrity checks for specific files and repository state; they are not a malware scanner, code audit, sandbox, or security certification.

Privileged installation can modify the operating system. Read confirmation prompts and command output carefully, and only approve operations you understand. Keep backups of important data and use the application at your own risk.

## Contributing

Issues, bug reports, and suggestions are welcome. When reporting a problem, include the relevant error output, your distribution, and the steps needed to reproduce it. Avoid including passwords, access tokens, or other private information in reports.

Contributions should aim to keep package operations understandable, preserve clear confirmation steps, and avoid blocking the GUI during long-running work. Please test changes on an Arch Linux system before describing them as working.

## License

AUR Manager is distributed under the **MIT License**. See the [LICENSE](LICENSE) file for the full license text.
