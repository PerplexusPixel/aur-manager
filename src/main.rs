use eframe::egui;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ============================================================
// MAIN
// ============================================================

fn main() -> eframe::Result<()> {
    eframe::run_native(
        "AUR Manager",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(AurApp::default()))),
    )
}

// ============================================================
// AUR DATA
// ============================================================

#[derive(Debug, Clone, Deserialize)]
struct AurPackage {
    #[serde(rename = "Name")]
    name: String,

    #[serde(rename = "Version", default)]
    version: Option<String>,

    #[serde(rename = "Description", default)]
    description: Option<String>,

    #[serde(rename = "NumVotes", default)]
    votes: u32,

    #[serde(rename = "Popularity", default)]
    popularity: f64,

    #[serde(rename = "Maintainer", default)]
    maintainer: Option<String>,

    #[serde(rename = "Depends", default)]
    depends: Vec<String>,

    #[serde(rename = "MakeDepends", default)]
    make_depends: Vec<String>,

    #[serde(rename = "CheckDepends", default)]
    check_depends: Vec<String>,

    #[serde(rename = "OptDepends", default)]
    opt_depends: Vec<String>,

    #[serde(rename = "URL", default)]
    url: Option<String>,

    #[serde(rename = "License", default)]
    license: Vec<String>,

    #[serde(rename = "PackageBase", default)]
    package_base: Option<String>,
}

#[derive(Deserialize)]
struct AurResponse {
    #[serde(default)]
    results: Vec<AurPackage>,

    error: Option<String>,
}

// ============================================================
// SETTINGS
// ============================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct AppSettings {
    dark_mode: bool,
    build_directory: String,
    keep_build_files: bool,
    confirm_before_install: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let home = std::env::var("HOME")
            .unwrap_or_else(|_| ".".to_string());

        Self {
            dark_mode: true,
            build_directory: format!(
                "{}/.cache/aur-manager/builds",
                home
            ),
            keep_build_files: true,
            confirm_before_install: true,
        }
    }
}

impl AppSettings {
    fn config_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(
                    std::env::var("HOME")
                        .unwrap_or_else(|_| ".".to_string()),
                )
                .join(".config")
            });

        base.join("aur-manager").join("settings.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::config_path())
            .ok()
            .and_then(|contents| {
                serde_json::from_str(&contents).ok()
            })
            .unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        let path = Self::config_path();

        let parent = path.parent()
            .ok_or("Invalid settings directory.")?;

        std::fs::create_dir_all(parent)
            .map_err(|e| e.to_string())?;

        let contents = serde_json::to_string_pretty(self)
            .map_err(|e| e.to_string())?;

        std::fs::write(path, contents)
            .map_err(|e| e.to_string())
    }
}

// ============================================================
// PACKAGE DATA
// ============================================================

#[derive(Debug, Clone)]
struct PackageUpdate {
    name: String,
    installed_version: String,
    available_version: String,
    source: String,
    aur_package: Option<AurPackage>,
}

#[derive(Debug, Clone)]
struct InstalledPackage {
    name: String,
    version: String,
    source: String,
}

#[derive(Clone)]
enum PendingAction {
    AurInstall,
    OfficialUpdate(String),
}

// ============================================================
// MESSAGES
// ============================================================

enum InstallMessage {
    Prepared(Result<(PathBuf, String, String, String), String>),
    Verified(Result<(String, String), String>),
    Log(String),
    Finished(Result<String, String>),
}

enum UpdateMessage {
    Finished(Result<Vec<PackageUpdate>, String>),
}

enum InstalledMessage {
    Finished(Result<Vec<InstalledPackage>, String>),
}

enum PopularMessage {
    Finished(Result<Vec<AurPackage>, String>),
}

// ============================================================
// COMMAND HELPERS
// ============================================================

fn command_output(
    program: &str,
    args: &[&str],
    directory: &Path,
) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(directory)
        .output()
        .map_err(|e| format!("Could not run {}: {}", program, e))?;

    if !output.status.success() {
        return Err(format!(
            "{} failed: {}",
            program,
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .trim()
        .to_string())
}

fn get_git_commit(directory: &Path) -> Result<String, String> {
    command_output("git", &["rev-parse", "HEAD"], directory)
}

fn get_pkgbuild_hash(directory: &Path) -> Result<String, String> {
    let output = Command::new("sha256sum")
        .arg("PKGBUILD")
        .current_dir(directory)
        .output()
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        return Err("Could not calculate PKGBUILD hash.".to_string());
    }

    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| "Could not read SHA-256 hash.".to_string())
}

// ============================================================
// LIVE COMMAND OUTPUT
// ============================================================

fn run_logged(
    command: &mut Command,
    tx: &Sender<InstallMessage>,
) -> Result<(), String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("Could not start process: {}", e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let tx_out = tx.clone();

    let stdout_thread = thread::spawn(move || {
        if let Some(stdout) = stdout {
            for line in BufReader::new(stdout).lines().flatten() {
                let _ = tx_out.send(InstallMessage::Log(line));
            }
        }
    });

    let tx_err = tx.clone();

    let stderr_thread = thread::spawn(move || {
        if let Some(stderr) = stderr {
            for line in BufReader::new(stderr).lines().flatten() {
                let _ = tx_err.send(InstallMessage::Log(line));
            }
        }
    });

    let status = child.wait().map_err(|e| e.to_string())?;

    let _ = stdout_thread.join();
    let _ = stderr_thread.join();

    if !status.success() {
        return Err(format!("Process exited with status: {}", status));
    }

    Ok(())
}

// ============================================================
// SOURCE VERIFICATION
// ============================================================

fn verify_repository(
    directory: &Path,
    expected_commit: &str,
    expected_hash: &str,
    tx: &Sender<InstallMessage>,
) -> Result<(String, String), String> {
    let _ = tx.send(InstallMessage::Log(
        "Starting source verification...".to_string(),
    ));

    let remote = command_output(
        "git",
        &["remote", "get-url", "origin"],
        directory,
    )?;

    if !remote.starts_with("https://aur.archlinux.org/")
        || !remote.ends_with(".git")
    {
        return Err("Unexpected Git repository URL.".to_string());
    }

    let commit = get_git_commit(directory)?;

    if commit != expected_commit {
        return Err("Git commit changed since preparation.".to_string());
    }

    let status = command_output(
        "git",
        &["status", "--porcelain", "--untracked-files=all"],
        directory,
    )?;

    if !status.is_empty() {
        return Err(
            "Repository contains modified or untracked files.".to_string()
        );
    }

    let hash = get_pkgbuild_hash(directory)?;

    if hash != expected_hash {
        return Err(
            "PKGBUILD SHA-256 does not match reviewed version.".to_string()
        );
    }

    let _ = tx.send(InstallMessage::Log(
        "Repository and PKGBUILD checks passed.".to_string(),
    ));

    let _ = tx.send(InstallMessage::Log(
        "Running makepkg --verifysource...".to_string(),
    ));

    let mut command = Command::new("makepkg");
    command
        .arg("--verifysource")
        .current_dir(directory);

    run_logged(&mut command, tx)?;

    let _ = tx.send(InstallMessage::Log(
        "Source verification completed.".to_string(),
    ));

    Ok((commit, hash))
}

// ============================================================
// APPLICATION STATE
// ============================================================

struct AurApp {
    selected_tab: String,

    // Search
    search: String,
    results: Vec<AurPackage>,
    selected_package: Option<AurPackage>,
    status: String,
    searching: bool,
    receiver: Option<Receiver<Result<Vec<AurPackage>, String>>>,

    // Popular packages
    popular_packages: Vec<AurPackage>,
    popular_loading: bool,
    popular_loaded: bool,
    popular_status: String,
    popular_receiver: Option<Receiver<PopularMessage>>,

    // Installation
    install_receiver: Option<Receiver<InstallMessage>>,
    prepared_dir: Option<PathBuf>,
    pkgbuild: String,
    installing: bool,
    verifying: bool,

    // Verification
    source_verified: bool,
    source_commit: String,
    source_hash: String,

    // Logs
    install_status: String,
    build_log: String,

    // Updates
    updates: Vec<PackageUpdate>,
    checking_updates: bool,
    update_status: String,
    update_receiver: Option<Receiver<UpdateMessage>>,

    // Installed packages
    installed_packages: Vec<InstalledPackage>,
    loading_installed: bool,
    installed_status: String,
    installed_receiver: Option<Receiver<InstalledMessage>>,
    installed_filter: String,

    // Settings
    settings: AppSettings,
    settings_status: String,

    // Confirmation
    pending_action: Option<PendingAction>,
}

// ============================================================
// DEFAULT STATE
// ============================================================

impl Default for AurApp {
    fn default() -> Self {
        Self {
            selected_tab: "Discover".to_string(),

            search: String::new(),
            results: Vec::new(),
            selected_package: None,
            status: String::new(),
            searching: false,
            receiver: None,

            popular_packages: Vec::new(),
            popular_loading: false,
            popular_loaded: false,
            popular_status: String::new(),
            popular_receiver: None,

            install_receiver: None,
            prepared_dir: None,
            pkgbuild: String::new(),
            installing: false,
            verifying: false,

            source_verified: false,
            source_commit: String::new(),
            source_hash: String::new(),

            install_status: String::new(),
            build_log: String::new(),

            updates: Vec::new(),
            checking_updates: false,
            update_status: String::new(),
            update_receiver: None,

            installed_packages: Vec::new(),
            loading_installed: false,
            installed_status: String::new(),
            installed_receiver: None,
            installed_filter: String::new(),

            settings: AppSettings::load(),
            settings_status: String::new(),

            pending_action: None,
        }
    }
}

// ============================================================
// APPLICATION FUNCTIONS
// ============================================================

impl AurApp {
    // --------------------------------------------------------
    // VERSION COMPARISON
    // --------------------------------------------------------

    fn version_is_newer(
        installed: &str,
        available: &str,
    ) -> Result<bool, String> {
        let output = Command::new("vercmp")
            .arg(available)
            .arg(installed)
            .output()
            .map_err(|e| format!("Could not run vercmp: {}", e))?;

        if !output.status.success() {
            return Err("Version comparison failed.".to_string());
        }

        let result = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<i32>()
            .map_err(|e| e.to_string())?;

        Ok(result > 0)
    }

    // --------------------------------------------------------
    // SETTINGS
    // --------------------------------------------------------

    fn save_settings(&mut self) {
        match self.settings.save() {
            Ok(()) => {
                self.settings_status = "Settings saved.".to_string();
            }
            Err(error) => {
                self.settings_status =
                    format!("Could not save settings: {}", error);
            }
        }
    }

    // --------------------------------------------------------
    // SEARCH
    // --------------------------------------------------------

    fn start_search(&mut self) {
        let query = self.search.trim().to_string();

        if query.chars().count() < 2 {
            self.status = "Enter at least 2 characters.".to_string();
            return;
        }

        if self.searching {
            return;
        }

        self.results.clear();
        self.selected_package = None;
        self.reset_installation();

        self.status = "Searching AUR...".to_string();
        self.searching = true;

        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<Vec<AurPackage>, String> {
                let runtime = tokio::runtime::Runtime::new()
                    .map_err(|e| e.to_string())?;

                runtime.block_on(async {
                    let client = reqwest::Client::builder()
                        .user_agent("AURManager/0.1.0")
                        .timeout(Duration::from_secs(20))
                        .build()
                        .map_err(|e| e.to_string())?;

                    let mut url = reqwest::Url::parse(
                        "https://aur.archlinux.org/rpc/v5/search/",
                    )
                    .map_err(|e| e.to_string())?;

                    url.path_segments_mut()
                        .map_err(|_| "Invalid API URL".to_string())?
                        .push(&query);

                    url.query_pairs_mut()
                        .append_pair("by", "name-desc");

                    let response = client
                        .get(url)
                        .send()
                        .await
                        .map_err(|e| e.to_string())?
                        .error_for_status()
                        .map_err(|e| e.to_string())?;

                    let data: AurResponse = response
                        .json()
                        .await
                        .map_err(|e| e.to_string())?;

                    if let Some(error) = data.error {
                        return Err(error);
                    }

                    Ok(data.results)
                })
            })();

            let _ = tx.send(result);
        });
    }

    // --------------------------------------------------------
    // RESET INSTALLATION
    // --------------------------------------------------------

    fn reset_installation(&mut self) {
        self.prepared_dir = None;
        self.pkgbuild.clear();

        self.source_verified = false;
        self.source_commit.clear();
        self.source_hash.clear();

        self.install_status.clear();
        self.build_log.clear();
    }

    // --------------------------------------------------------
    // PACKAGE VALIDATION
    // --------------------------------------------------------

    fn valid_package_name(name: &str) -> bool {
        !name.is_empty()
            && name.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || c == '@'
                    || c == '.'
                    || c == '_'
                    || c == '+'
                    || c == '-'
            })
    }

    // --------------------------------------------------------
    // POPULAR PACKAGES
    // --------------------------------------------------------

    fn start_popular_load(&mut self) {
        if self.popular_loading || self.popular_loaded {
            return;
        }

        self.popular_loading = true;
        self.popular_status =
            "Loading popular package picks...".to_string();

        let (tx, rx) = mpsc::channel();
        self.popular_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<Vec<AurPackage>, String> {
                let runtime = tokio::runtime::Runtime::new()
                    .map_err(|e| e.to_string())?;

                runtime.block_on(async {
                    let client = reqwest::Client::builder()
                        .user_agent("AURManager/0.1.0")
                        .timeout(Duration::from_secs(15))
                        .build()
                        .map_err(|e| e.to_string())?;

                    // A small selection of commonly used AUR packages.
                    let names = [
                        "google-chrome",
                        "visual-studio-code-bin",
                        "discord",
                        "spotify",
                        "brave-bin",
                        "yay",
                        "paru",
                        "obsidian",
                        "zoom",
                        "proton-ge-custom",
                        "firefox-nightly",
                        "vesktop",
                        "mullvad-vpn-bin",
                        "mongodb-bin",
                        "postman-bin",
                    ];

                    let mut url = reqwest::Url::parse(
                        "https://aur.archlinux.org/rpc/v5/info",
                    )
                    .map_err(|e| e.to_string())?;

                    {
                        let mut query = url.query_pairs_mut();

                        for name in names {
                            query.append_pair("arg[]", name);
                        }
                    }

                    let response = client
                        .get(url)
                        .send()
                        .await
                        .map_err(|e| e.to_string())?
                        .error_for_status()
                        .map_err(|e| e.to_string())?;

                    let data: AurResponse = response
                        .json()
                        .await
                        .map_err(|e| e.to_string())?;

                    if let Some(error) = data.error {
                        return Err(error);
                    }

                    let mut packages = data.results;

                    packages.sort_by(|a, b| {
                        b.popularity
                            .partial_cmp(&a.popularity)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| b.votes.cmp(&a.votes))
                    });

                    Ok(packages)
                })
            })();

            let _ = tx.send(PopularMessage::Finished(result));
        });
    }

    fn receive_popular_messages(&mut self) {
        let message = self.popular_receiver.as_ref().and_then(|rx| {
            match rx.try_recv() {
                Ok(message) => Some(message),

                Err(TryRecvError::Disconnected) => {
                    Some(PopularMessage::Finished(
                        Err("Popular package worker disconnected.".to_string())
                    ))
                }

                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(PopularMessage::Finished(result)) = message {
            self.popular_receiver = None;
            self.popular_loading = false;

            match result {
                Ok(packages) => {
                    self.popular_packages = packages;
                    self.popular_loaded = true;

                    self.popular_status = format!(
                        "{} popular package picks loaded.",
                        self.popular_packages.len()
                    );
                }

                Err(error) => {
                    self.popular_status =
                        format!("Could not load popular packages: {}", error);
                }
            }
        }
    }

    // --------------------------------------------------------
    // PREPARE AUR PACKAGE
    // --------------------------------------------------------

    fn prepare_install(&mut self, package: &AurPackage) {
        if self.installing || self.install_receiver.is_some() {
            return;
        }

        let name = package.name.clone();

        let base = package
            .package_base
            .clone()
            .unwrap_or_else(|| name.clone());

        if !Self::valid_package_name(&name)
            || !Self::valid_package_name(&base)
        {
            self.install_status = "Invalid package name.".to_string();
            return;
        }

        let build_directory =
            PathBuf::from(&self.settings.build_directory);

        if build_directory.as_os_str().is_empty() {
            self.install_status =
                "Please set a valid build directory in Settings.".to_string();
            return;
        }

        self.reset_installation();
        self.install_status = "Downloading AUR repository...".to_string();

        let (tx, rx) = mpsc::channel();
        self.install_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<
                (PathBuf, String, String, String),
                String,
            > {
                std::fs::create_dir_all(&build_directory)
                    .map_err(|e| format!(
                        "Could not create build directory: {}",
                        e
                    ))?;

                let timestamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_nanos();

                let directory = build_directory.join(format!(
                    "aur-manager-{}-{}-{}",
                    std::process::id(),
                    timestamp,
                    base
                ));

                let repository = format!(
                    "https://aur.archlinux.org/{}.git",
                    base
                );

                let output = Command::new("git")
                    .args(["clone", "--depth", "1", "--", &repository])
                    .arg(&directory)
                    .output()
                    .map_err(|e| e.to_string())?;

                if !output.status.success() {
                    return Err(format!(
                        "Git clone failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }

                let remote = command_output(
                    "git",
                    &["remote", "get-url", "origin"],
                    &directory,
                )?;

                if remote != repository {
                    return Err("Unexpected AUR repository URL.".to_string());
                }

                let commit = get_git_commit(&directory)?;

                let pkgbuild = std::fs::read_to_string(
                    directory.join("PKGBUILD"),
                )
                .map_err(|e| format!(
                    "Could not read PKGBUILD: {}",
                    e
                ))?;

                let hash = get_pkgbuild_hash(&directory)?;

                Ok((directory, pkgbuild, commit, hash))
            })();

            let _ = tx.send(InstallMessage::Prepared(result));
        });
    }

    // --------------------------------------------------------
    // VERIFY SOURCE
    // --------------------------------------------------------

    fn start_verification(&mut self) {
        if self.installing || self.install_receiver.is_some() {
            return;
        }

        let Some(directory) = self.prepared_dir.clone() else {
            self.install_status = "Prepare a package first.".to_string();
            return;
        };

        let commit = self.source_commit.clone();
        let hash = self.source_hash.clone();

        self.source_verified = false;
        self.verifying = true;
        self.build_log.clear();
        self.install_status = "Verifying source...".to_string();

        let (tx, rx) = mpsc::channel();
        self.install_receiver = Some(rx);

        thread::spawn(move || {
            let result = verify_repository(
                &directory,
                &commit,
                &hash,
                &tx,
            );

            let _ = tx.send(InstallMessage::Verified(result));
        });
    }

    // --------------------------------------------------------
    // REQUEST INSTALLATION
    // --------------------------------------------------------

    fn request_aur_install(&mut self) {
        if self.settings.confirm_before_install {
            self.pending_action = Some(PendingAction::AurInstall);
        } else {
            self.start_install();
        }
    }

    fn request_official_update(&mut self, name: &str) {
        if self.settings.confirm_before_install {
            self.pending_action =
                Some(PendingAction::OfficialUpdate(name.to_string()));
        } else {
            self.start_official_update(name);
        }
    }

    // --------------------------------------------------------
    // BUILD AND INSTALL AUR PACKAGE
    // --------------------------------------------------------

    fn start_install(&mut self) {
        if self.installing || self.install_receiver.is_some() {
            return;
        }

        if !self.source_verified {
            self.install_status =
                "Verify the source before installing.".to_string();
            return;
        }

        let Some(directory) = self.prepared_dir.clone() else {
            self.install_status = "Prepare a package first.".to_string();
            return;
        };

        let commit = self.source_commit.clone();
        let hash = self.source_hash.clone();
        let keep_build_files = self.settings.keep_build_files;

        self.installing = true;
        self.build_log.clear();
        self.install_status = "Building package...".to_string();

        let (tx, rx) = mpsc::channel();
        self.install_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<String, String> {
                let _ = tx.send(InstallMessage::Log(
                    "Checking reviewed source again...".to_string(),
                ));

                let current_commit = get_git_commit(&directory)?;
                let current_hash = get_pkgbuild_hash(&directory)?;

                if current_commit != commit || current_hash != hash {
                    return Err("Reviewed source has changed.".to_string());
                }

                let _ = tx.send(InstallMessage::Log(
                    "Starting makepkg -s...".to_string(),
                ));

                let mut build = Command::new("makepkg");
                build.arg("-s").current_dir(&directory);

                run_logged(&mut build, &tx)?;

                let listing = Command::new("makepkg")
                    .arg("--packagelist")
                    .current_dir(&directory)
                    .output()
                    .map_err(|e| e.to_string())?;

                if !listing.status.success() {
                    return Err(
                        "Could not locate generated packages.".to_string()
                    );
                }

                let package_files: Vec<PathBuf> =
                    String::from_utf8_lossy(&listing.stdout)
                        .lines()
                        .map(|line| {
                            let path = PathBuf::from(line.trim());

                            if path.is_absolute() {
                                path
                            } else {
                                directory.join(path)
                            }
                        })
                        .filter(|path| path.is_file())
                        .collect();

                if package_files.is_empty() {
                    return Err("No package files found.".to_string());
                }

                let _ = tx.send(InstallMessage::Log(
                    "Requesting administrator authentication...".to_string(),
                ));

                let mut install = Command::new("pkexec");
                install.arg("pacman").arg("-U").arg("--");

                for file in &package_files {
                    install.arg(file);
                }

                run_logged(&mut install, &tx)?;

                if !keep_build_files {
                    let _ = tx.send(InstallMessage::Log(
                        "Removing build directory...".to_string(),
                    ));

                    std::fs::remove_dir_all(&directory)
                        .map_err(|e| format!(
                            "Installed successfully, but build cleanup failed: {}",
                            e
                        ))?;
                }

                Ok("Package installed successfully!".to_string())
            })();

            let _ = tx.send(InstallMessage::Finished(result));
        });
    }

    // --------------------------------------------------------
    // OFFICIAL PACKAGE UPDATE
    // --------------------------------------------------------

    fn start_official_update(&mut self, name: &str) {
        if self.installing || self.install_receiver.is_some() {
            return;
        }

        if !Self::valid_package_name(name) {
            self.install_status = "Invalid package name.".to_string();
            return;
        }

        let name = name.to_string();

        self.installing = true;
        self.install_status = format!("Updating {}...", name);
        self.build_log.clear();

        let (tx, rx) = mpsc::channel();
        self.install_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<String, String> {
                let _ = tx.send(InstallMessage::Log(format!(
                    "Updating official package: {}",
                    name
                )));

                let mut command = Command::new("pkexec");

                command
                    .arg("pacman")
                    .arg("-S")
                    .arg("--needed")
                    .arg("--")
                    .arg(&name);

                run_logged(&mut command, &tx)?;

                Ok(format!("{} updated successfully.", name))
            })();

            let _ = tx.send(InstallMessage::Finished(result));
        });
    }

    // --------------------------------------------------------
    // RECEIVE INSTALLATION MESSAGES
    // --------------------------------------------------------

    fn receive_install_messages(&mut self) {
        let mut messages = Vec::new();

        if let Some(receiver) = &self.install_receiver {
            loop {
                match receiver.try_recv() {
                    Ok(message) => messages.push(message),

                    Err(TryRecvError::Empty) => break,

                    Err(TryRecvError::Disconnected) => {
                        messages.push(InstallMessage::Finished(
                            Err("Worker disconnected.".to_string()),
                        ));
                        break;
                    }
                }
            }
        }

        for message in messages {
            match message {
                InstallMessage::Prepared(result) => {
                    self.install_receiver = None;

                    match result {
                        Ok((directory, contents, commit, hash)) => {
                            self.prepared_dir = Some(directory);
                            self.pkgbuild = contents;
                            self.source_commit = commit;
                            self.source_hash = hash;

                            self.install_status =
                                "Prepared. Review PKGBUILD and verify source."
                                    .to_string();
                        }

                        Err(error) => {
                            self.install_status = error;
                        }
                    }
                }

                InstallMessage::Log(line) => {
                    self.build_log.push_str(&line);
                    self.build_log.push('\n');
                }

                InstallMessage::Verified(result) => {
                    self.install_receiver = None;
                    self.verifying = false;

                    match result {
                        Ok((commit, hash)) => {
                            self.source_verified = true;
                            self.source_commit = commit;
                            self.source_hash = hash;

                            self.install_status =
                                "Source verification successful.".to_string();
                        }

                        Err(error) => {
                            self.source_verified = false;
                            self.install_status =
                                format!("Verification failed: {}", error);
                        }
                    }
                }

                InstallMessage::Finished(result) => {
                    self.install_receiver = None;
                    self.installing = false;

                    self.install_status = match result {
                        Ok(message) => message,
                        Err(error) => error,
                    };
                }
            }
        }
    }

    // ========================================================
    // UPDATE DETECTION
    // ========================================================

    fn start_update_check(&mut self) {
        if self.checking_updates {
            return;
        }

        self.checking_updates = true;
        self.update_status = "Checking for updates...".to_string();
        self.updates.clear();

        let (tx, rx) = mpsc::channel();
        self.update_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<Vec<PackageUpdate>, String> {
                let mut updates = Vec::new();

                // OFFICIAL UPDATES

                let output = Command::new("checkupdates")
                    .output()
                    .map_err(|e| format!(
                        "Could not run checkupdates. Install pacman-contrib: {}",
                        e
                    ))?;

                if !output.status.success()
                    && output.status.code() != Some(2)
                {
                    return Err(format!(
                        "checkupdates failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }

                let official_output =
                    String::from_utf8_lossy(&output.stdout);

                for line in official_output.lines() {
                    let parts: Vec<&str> =
                        line.split_whitespace().collect();

                    if parts.len() >= 4 && parts[2] == "->" {
                        updates.push(PackageUpdate {
                            name: parts[0].to_string(),
                            installed_version: parts[1].to_string(),
                            available_version: parts[3].to_string(),
                            source: "Official".to_string(),
                            aur_package: None,
                        });
                    }
                }

                // INSTALLED FOREIGN PACKAGES

                let foreign = Command::new("pacman")
                    .args(["-Qm"])
                    .output()
                    .map_err(|e| e.to_string())?;

                if !foreign.status.success() {
                    return Err(
                        "Could not list foreign packages.".to_string()
                    );
                }

                let installed: Vec<(String, String)> =
                    String::from_utf8_lossy(&foreign.stdout)
                        .lines()
                        .filter_map(|line| {
                            let mut parts = line.split_whitespace();

                            Some((
                                parts.next()?.to_string(),
                                parts.next()?.to_string(),
                            ))
                        })
                        .collect();

                // QUERY AUR

                if !installed.is_empty() {
                    let runtime = tokio::runtime::Runtime::new()
                        .map_err(|e| e.to_string())?;

                    let aur_packages = runtime.block_on(async {
                        let client = reqwest::Client::builder()
                            .user_agent("AURManager/0.1.0")
                            .timeout(Duration::from_secs(20))
                            .build()
                            .map_err(|e| e.to_string())?;

                        let mut found = Vec::new();

                        for batch in installed.chunks(50) {
                            let mut url = reqwest::Url::parse(
                                "https://aur.archlinux.org/rpc/v5/info",
                            )
                            .map_err(|e| e.to_string())?;

                            {
                                let mut query = url.query_pairs_mut();

                                for (name, _) in batch {
                                    query.append_pair("arg[]", name);
                                }
                            }

                            let response = client
                                .get(url)
                                .send()
                                .await
                                .map_err(|e| e.to_string())?
                                .error_for_status()
                                .map_err(|e| e.to_string())?;

                            let data: AurResponse = response
                                .json()
                                .await
                                .map_err(|e| e.to_string())?;

                            if let Some(error) = data.error {
                                return Err(error);
                            }

                            found.extend(data.results);
                        }

                        Ok::<Vec<AurPackage>, String>(found)
                    })?;

                    for package in aur_packages {
                        let Some(available) = package.version.clone() else {
                            continue;
                        };

                        let Some((_, installed_version)) =
                            installed.iter().find(|(name, _)| {
                                name == &package.name
                            })
                        else {
                            continue;
                        };

                        if AurApp::version_is_newer(
                            installed_version,
                            &available,
                        )? {
                            updates.push(PackageUpdate {
                                name: package.name.clone(),
                                installed_version: installed_version.clone(),
                                available_version: available,
                                source: "AUR".to_string(),
                                aur_package: Some(package),
                            });
                        }
                    }
                }

                Ok(updates)
            })();

            let _ = tx.send(UpdateMessage::Finished(result));
        });
    }

    fn receive_update_messages(&mut self) {
        let message = self.update_receiver.as_ref().and_then(|rx| {
            match rx.try_recv() {
                Ok(message) => Some(message),

                Err(TryRecvError::Disconnected) => {
                    Some(UpdateMessage::Finished(
                        Err("Update checker disconnected.".to_string()),
                    ))
                }

                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(UpdateMessage::Finished(result)) = message {
            self.update_receiver = None;
            self.checking_updates = false;

            match result {
                Ok(updates) => {
                    self.update_status = format!(
                        "{} updates available.",
                        updates.len()
                    );

                    self.updates = updates;
                }

                Err(error) => {
                    self.update_status = error;
                }
            }
        }
    }

    // ========================================================
    // INSTALLED PACKAGES
    // ========================================================

    fn start_installed_refresh(&mut self) {
        if self.loading_installed {
            return;
        }

        self.loading_installed = true;
        self.installed_status =
            "Loading installed packages...".to_string();

        let (tx, rx) = mpsc::channel();
        self.installed_receiver = Some(rx);

        thread::spawn(move || {
            let result = (|| -> Result<Vec<InstalledPackage>, String> {
                let all = Command::new("pacman")
                    .arg("-Q")
                    .output()
                    .map_err(|e| e.to_string())?;

                if !all.status.success() {
                    return Err(
                        "Could not list installed packages.".to_string()
                    );
                }

                let foreign = Command::new("pacman")
                    .arg("-Qm")
                    .output()
                    .map_err(|e| e.to_string())?;

                if !foreign.status.success() {
                    return Err(
                        "Could not identify foreign packages.".to_string()
                    );
                }

                let foreign_names: Vec<String> =
                    String::from_utf8_lossy(&foreign.stdout)
                        .lines()
                        .filter_map(|line| {
                            line.split_whitespace()
                                .next()
                                .map(str::to_string)
                        })
                        .collect();

                let mut packages = Vec::new();

                for line in String::from_utf8_lossy(&all.stdout).lines() {
                    let mut parts = line.split_whitespace();

                    let Some(name) = parts.next() else {
                        continue;
                    };

                    let Some(version) = parts.next() else {
                        continue;
                    };

                    let source = if foreign_names.iter().any(|n| n == name) {
                        "Foreign / AUR"
                    } else {
                        "Official"
                    };

                    packages.push(InstalledPackage {
                        name: name.to_string(),
                        version: version.to_string(),
                        source: source.to_string(),
                    });
                }

                packages.sort_by(|a, b| a.name.cmp(&b.name));

                Ok(packages)
            })();

            let _ = tx.send(InstalledMessage::Finished(result));
        });
    }

    fn receive_installed_messages(&mut self) {
        let message = self.installed_receiver.as_ref().and_then(|rx| {
            match rx.try_recv() {
                Ok(message) => Some(message),

                Err(TryRecvError::Disconnected) => {
                    Some(InstalledMessage::Finished(
                        Err("Installed package worker disconnected.".to_string()),
                    ))
                }

                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(InstalledMessage::Finished(result)) = message {
            self.installed_receiver = None;
            self.loading_installed = false;

            match result {
                Ok(packages) => {
                    self.installed_status = format!(
                        "{} installed packages.",
                        packages.len()
                    );

                    self.installed_packages = packages;
                }

                Err(error) => {
                    self.installed_status = error;
                }
            }
        }
    }

    // --------------------------------------------------------
    // INDIVIDUAL UPDATE
    // --------------------------------------------------------

    fn prepare_individual_update(&mut self, update: &PackageUpdate) {
        if update.source == "Official" {
            self.request_official_update(&update.name);
            return;
        }

        if let Some(package) = update.aur_package.clone() {
            self.selected_package = Some(package.clone());
            self.selected_tab = "Discover".to_string();

            self.prepare_install(&package);
        } else {
            self.update_status =
                "AUR package information is unavailable.".to_string();
        }
    }
}

// ============================================================
// GUI
// ============================================================

impl eframe::App for AurApp {
    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        _frame: &mut eframe::Frame,
    ) {
        // APPLY THEME

        ui.ctx().set_visuals(
            if self.settings.dark_mode {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            },
        );

        // SEARCH MESSAGES

        let completed = self.receiver.as_ref().and_then(|rx| {
            match rx.try_recv() {
                Ok(result) => Some(result),

                Err(TryRecvError::Disconnected) => {
                    Some(Err("Search worker disconnected.".to_string()))
                }

                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(result) = completed {
            self.searching = false;
            self.receiver = None;

            match result {
                Ok(packages) => {
                    self.status = format!(
                        "{} packages found.",
                        packages.len()
                    );

                    self.results = packages;
                }

                Err(error) => {
                    self.status = format!("Search failed: {}", error);
                }
            }
        }

        // OTHER MESSAGES

        self.receive_install_messages();
        self.receive_update_messages();
        self.receive_installed_messages();
        self.receive_popular_messages();

        if self.searching
            || self.installing
            || self.verifying
            || self.checking_updates
            || self.loading_installed
            || self.popular_loading
            || self.install_receiver.is_some()
            || self.update_receiver.is_some()
            || self.installed_receiver.is_some()
            || self.popular_receiver.is_some()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        // ====================================================
        // MAIN LAYOUT
        // ====================================================

        ui.horizontal_top(|ui| {
            // SIDEBAR

            ui.allocate_ui_with_layout(
                egui::vec2(180.0, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.heading("AUR Manager");

                    ui.add_space(20.0);

                    for tab in [
                        "Discover",
                        "Installed",
                        "Updates",
                        "Settings",
                    ] {
                        if ui.selectable_label(
                            self.selected_tab.is_empty()
                                && tab == "Discover"
                                || self.selected_tab == tab,
                            tab,
                        ).clicked() {
                            self.selected_tab = tab.to_string();

                            if tab == "Discover" {
                                self.start_popular_load();
                            }

                            if tab == "Updates" {
                                self.start_update_check();
                            }

                            if tab == "Installed" {
                                self.start_installed_refresh();
                            }
                        }
                    }
                },
            );

            ui.separator();

            // MAIN CONTENT

            ui.vertical(|ui| {
                // Clone the tab name to avoid borrowing self while
                // calling methods that need mutable access to self.
                let tab = if self.selected_tab.is_empty() {
                    "Discover".to_string()
                } else {
                    self.selected_tab.clone()
                };

                if tab == "Discover" {
                    self.start_popular_load();
                }

                ui.heading(&tab);
                ui.add_space(15.0);

                // =================================================
                // DISCOVER PAGE
                // =================================================

                if tab == "Discover" {
                    // POPULAR AUR

                    ui.horizontal(|ui| {
                        ui.heading("Popular Package Picks");

                        if ui.button("Refresh").clicked() {
                            self.popular_loaded = false;
                            self.popular_packages.clear();
                            self.start_popular_load();
                        }
                    });

                    ui.label(
                        "Commonly used AUR packages, sorted by popularity.",
                    );

                    if self.popular_loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(&self.popular_status);
                        });
                    } else {
                        ui.label(&self.popular_status);
                    }

                    let mut popular_selection: Option<AurPackage> = None;

                    egui::ScrollArea::horizontal()
                        .id_salt("popular_aur")
                        .max_height(145.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for package in &self.popular_packages {
                                    ui.group(|ui| {
                                        ui.set_min_width(165.0);

                                        ui.strong(&package.name);

                                        ui.label(format!(
                                            "Popularity: {:.2}",
                                            package.popularity
                                        ));

                                        ui.label(format!(
                                            "Votes: {}",
                                            package.votes
                                        ));

                                        if ui.button("View Package").clicked() {
                                            popular_selection =
                                                Some(package.clone());
                                        }
                                    });
                                }
                            });
                        });

                    if let Some(package) = popular_selection {
                        self.selected_package = Some(package);
                        self.reset_installation();
                    }

                    ui.separator();

                    // SEARCH BAR

                    ui.horizontal(|ui| {
                        ui.label("Search:");

                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text("Search AUR packages..."),
                        );

                        let enter_pressed = response.lost_focus()
                            && ui.input(|i| {
                                i.key_pressed(egui::Key::Enter)
                            });

                        let clicked = ui.button("Search").clicked();

                        if (clicked || enter_pressed) && !self.searching {
                            self.start_search();
                        }
                    });

                    ui.add_space(8.0);

                    if self.searching {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Searching AUR...");
                        });
                    } else {
                        ui.label(&self.status);
                    }

                    ui.separator();

                    let available_width = ui.available_width();
                    let available_height = ui.available_height();

                    ui.horizontal_top(|ui| {
                        // LEFT PANEL

                        ui.allocate_ui_with_layout(
                            egui::vec2(
                                available_width * 0.48,
                                available_height,
                            ),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.heading("Packages");
                                ui.add_space(8.0);

                                let mut newly_selected: Option<AurPackage> = None;

                                egui::ScrollArea::vertical()
                                    .id_salt("package_results")
                                    .show(ui, |ui| {
                                        if self.results.is_empty()
                                            && !self.searching
                                        {
                                            ui.label(
                                                "Search for packages to get started.",
                                            );
                                        }

                                        for package in &self.results {
                                            let selected = self
                                                .selected_package
                                                .as_ref()
                                                .is_some_and(|p| {
                                                    p.name == package.name
                                                });

                                            let response = ui.selectable_label(
                                                selected,
                                                format!(
                                                    "{}\n{}",
                                                    package.name,
                                                    package.description
                                                        .as_deref()
                                                        .unwrap_or(
                                                            "No description available.",
                                                        ),
                                                ),
                                            );

                                            if response.clicked() {
                                                newly_selected =
                                                    Some(package.clone());
                                            }

                                            ui.add_space(4.0);
                                        }
                                    });

                                if let Some(package) = newly_selected {
                                    self.selected_package = Some(package);
                                    self.reset_installation();
                                }
                            },
                        );

                        ui.separator();

                        // RIGHT PANEL

                        ui.allocate_ui_with_layout(
                            egui::vec2(
                                available_width * 0.50,
                                available_height,
                            ),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.heading("Package Details");
                                ui.add_space(10.0);

                                if let Some(package) =
                                    self.selected_package.clone()
                                {
                                    egui::ScrollArea::vertical()
                                        .id_salt("package_details")
                                        .show(ui, |ui| {
                                            ui.heading(&package.name);

                                            ui.label(
                                                package.description.as_deref()
                                                    .unwrap_or(
                                                        "No description available.",
                                                    ),
                                            );

                                            ui.separator();

                                            ui.heading("Information");

                                            ui.label(format!(
                                                "Version: {}",
                                                package.version.as_deref()
                                                    .unwrap_or("Unknown"),
                                            ));

                                            ui.label(format!(
                                                "Maintainer: {}",
                                                package.maintainer.as_deref()
                                                    .unwrap_or("Unknown"),
                                            ));

                                            ui.label(format!(
                                                "Votes: {}",
                                                package.votes,
                                            ));

                                            ui.label(format!(
                                                "Popularity: {:.2}",
                                                package.popularity,
                                            ));

                                            ui.label(format!(
                                                "Package Base: {}",
                                                package.package_base.as_deref()
                                                    .unwrap_or("Unknown"),
                                            ));

                                            ui.label(format!(
                                                "License: {}",
                                                if package.license.is_empty() {
                                                    "Unknown".to_string()
                                                } else {
                                                    package.license.join(", ")
                                                },
                                            ));

                                            if let Some(url) = &package.url {
                                                ui.hyperlink(url);
                                            }

                                            ui.separator();

                                            ui.heading("Dependencies");

                                            if package.depends.is_empty() {
                                                ui.label("None listed.");
                                            } else {
                                                for dep in &package.depends {
                                                    ui.label(format!("• {}", dep));
                                                }
                                            }

                                            ui.collapsing(
                                                "Make Dependencies",
                                                |ui| {
                                                    if package.make_depends.is_empty() {
                                                        ui.label("None listed.");
                                                    }

                                                    for dep in &package.make_depends {
                                                        ui.label(format!("• {}", dep));
                                                    }
                                                },
                                            );

                                            ui.collapsing(
                                                "Check Dependencies",
                                                |ui| {
                                                    if package.check_depends.is_empty() {
                                                        ui.label("None listed.");
                                                    }

                                                    for dep in &package.check_depends {
                                                        ui.label(format!("• {}", dep));
                                                    }
                                                },
                                            );

                                            ui.collapsing(
                                                "Optional Dependencies",
                                                |ui| {
                                                    if package.opt_depends.is_empty() {
                                                        ui.label("None listed.");
                                                    }

                                                    for dep in &package.opt_depends {
                                                        ui.label(format!("• {}", dep));
                                                    }
                                                },
                                            );

                                            ui.separator();

                                            let aur_url = format!(
                                                "https://aur.archlinux.org/packages/{}",
                                                package.name,
                                            );

                                            if ui.button("Open AUR Package Page").clicked() {
                                                ui.ctx().open_url(
                                                    egui::OpenUrl::new_tab(aur_url),
                                                );
                                            }

                                            ui.separator();

                                            ui.heading("Installation");

                                            if self.prepared_dir.is_none() {
                                                let prepare = ui.add_enabled(
                                                    !self.installing
                                                        && !self.verifying
                                                        && self.install_receiver.is_none(),
                                                    egui::Button::new(
                                                        "Prepare Installation",
                                                    ),
                                                );

                                                if prepare.clicked() {
                                                    self.prepare_install(&package);
                                                }
                                            }

                                            if !self.pkgbuild.is_empty() {
                                                ui.add_space(8.0);

                                                ui.heading("PKGBUILD Preview");

                                                egui::ScrollArea::vertical()
                                                    .id_salt("pkgbuild_preview")
                                                    .max_height(220.0)
                                                    .show(ui, |ui| {
                                                        let mut preview =
                                                            self.pkgbuild.clone();

                                                        ui.add(
                                                            egui::TextEdit::multiline(
                                                                &mut preview,
                                                            )
                                                            .code_editor()
                                                            .desired_width(f32::INFINITY)
                                                            .desired_rows(10)
                                                            .interactive(false),
                                                        );
                                                    });

                                                ui.colored_label(
                                                    egui::Color32::YELLOW,
                                                    "Warning: PKGBUILD files can execute arbitrary commands.",
                                                );

                                                let verify = ui.add_enabled(
                                                    !self.installing
                                                        && !self.verifying
                                                        && self.install_receiver.is_none(),
                                                    egui::Button::new("Verify Source"),
                                                );

                                                if verify.clicked() {
                                                    self.start_verification();
                                                }

                                                if self.source_verified {
                                                    ui.colored_label(
                                                        egui::Color32::GREEN,
                                                        "Source verification successful.",
                                                    );

                                                    ui.label(format!(
                                                        "Commit: {}",
                                                        self.source_commit,
                                                    ));

                                                    ui.label(format!(
                                                        "SHA-256: {}",
                                                        self.source_hash,
                                                    ));
                                                } else {
                                                    ui.colored_label(
                                                        egui::Color32::YELLOW,
                                                        "Source has not been verified.",
                                                    );
                                                }

                                                let install = ui.add_enabled(
                                                    self.source_verified
                                                        && !self.installing
                                                        && !self.verifying
                                                        && self.install_receiver.is_none(),
                                                    egui::Button::new(
                                                        "Build and Install",
                                                    ),
                                                );

                                                if install.clicked() {
                                                    self.request_aur_install();
                                                }
                                            }

                                            ui.add_space(8.0);

                                            ui.label(format!(
                                                "Status: {}",
                                                self.install_status,
                                            ));

                                            if self.installing || self.verifying {
                                                ui.horizontal(|ui| {
                                                    ui.spinner();

                                                    ui.label(
                                                        if self.verifying {
                                                            "Verifying source..."
                                                        } else {
                                                            "Building and installing..."
                                                        },
                                                    );
                                                });
                                            }

                                            ui.separator();

                                            ui.heading("Build Output");

                                            if ui.button("Clear Log").clicked()
                                                && !self.installing
                                                && !self.verifying
                                            {
                                                self.build_log.clear();
                                            }

                                            egui::ScrollArea::vertical()
                                                .id_salt("build_log")
                                                .max_height(250.0)
                                                .stick_to_bottom(true)
                                                .show(ui, |ui| {
                                                    if self.build_log.is_empty() {
                                                        ui.label(
                                                            "Verification and build output will appear here.",
                                                        );
                                                    } else {
                                                        ui.add(
                                                            egui::TextEdit::multiline(
                                                                &mut self.build_log,
                                                            )
                                                            .code_editor()
                                                            .desired_width(f32::INFINITY)
                                                            .desired_rows(10)
                                                            .interactive(false),
                                                        );
                                                    }
                                                });
                                        });
                                } else {
                                    ui.label(
                                        "Select a package to view its details.",
                                    );
                                }
                            },
                        );
                    });
                }

                // =================================================
                // UPDATES PAGE
                // =================================================

                else if tab == "Updates" {
                    ui.horizontal(|ui| {
                        if ui.button("Check for Updates").clicked() {
                            self.start_update_check();
                        }

                        if self.checking_updates {
                            ui.spinner();
                            ui.label("Checking...");
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(&self.update_status);
                    ui.separator();

                    let mut pending_update: Option<PackageUpdate> = None;

                    egui::ScrollArea::vertical()
                        .id_salt("updates_list")
                        .show(ui, |ui| {
                            if self.updates.is_empty()
                                && !self.checking_updates
                            {
                                ui.label(
                                    "No updates found. Check again to refresh.",
                                );
                            }

                            for update in &self.updates {
                                ui.group(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.strong(&update.name);

                                            ui.label(format!(
                                                "{} → {}",
                                                update.installed_version,
                                                update.available_version,
                                            ));

                                            ui.label(format!(
                                                "Source: {}",
                                                update.source,
                                            ));
                                        });

                                        ui.with_layout(
                                            egui::Layout::right_to_left(
                                                egui::Align::Center,
                                            ),
                                            |ui| {
                                                let enabled =
                                                    !self.installing
                                                        && !self.verifying
                                                        && self.install_receiver.is_none();

                                                let label =
                                                    if update.source == "AUR" {
                                                        "Prepare Update"
                                                    } else {
                                                        "Update"
                                                    };

                                                if ui.add_enabled(
                                                    enabled,
                                                    egui::Button::new(label),
                                                ).clicked() {
                                                    pending_update =
                                                        Some(update.clone());
                                                }
                                            },
                                        );
                                    });
                                });

                                ui.add_space(5.0);
                            }
                        });

                    if let Some(update) = pending_update {
                        self.prepare_individual_update(&update);
                    }

                    ui.separator();

                    ui.label(
                        "AUR updates require PKGBUILD review and source verification in Discover.",
                    );
                }

                // =================================================
                // INSTALLED PAGE
                // =================================================

                else if tab == "Installed" {
                    ui.horizontal(|ui| {
                        if ui.button("Refresh").clicked() {
                            self.start_installed_refresh();
                        }

                        if self.loading_installed {
                            ui.spinner();
                        }

                        ui.label(&self.installed_status);
                    });

                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label("Filter:");

                        ui.add(
                            egui::TextEdit::singleline(
                                &mut self.installed_filter,
                            )
                            .hint_text("Package name..."),
                        );
                    });

                    ui.separator();

                    egui::ScrollArea::vertical()
                        .id_salt("installed_packages")
                        .show(ui, |ui| {
                            let filter =
                                self.installed_filter.to_lowercase();

                            let filtered: Vec<InstalledPackage> =
                                self.installed_packages
                                    .iter()
                                    .filter(|package| {
                                        package.name
                                            .to_lowercase()
                                            .contains(&filter)
                                    })
                                    .cloned()
                                    .collect();

                            if filtered.is_empty() {
                                ui.label("No matching packages.");
                            }

                            for package in filtered {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.strong(&package.name);
                                        ui.label(&package.version);
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(
                                            egui::Align::Center,
                                        ),
                                        |ui| {
                                            ui.label(&package.source);
                                        },
                                    );
                                });

                                ui.separator();
                            }
                        });
                }

                // =================================================
                // SETTINGS PAGE
                // =================================================

                else if tab == "Settings" {
                    ui.heading("Appearance");

                    if ui.checkbox(
                        &mut self.settings.dark_mode,
                        "Dark mode",
                    ).changed() {
                        self.save_settings();
                    }

                    ui.separator();

                    ui.heading("Build Settings");

                    ui.label("Build directory:");

                    if ui.text_edit_singleline(
                        &mut self.settings.build_directory,
                    ).changed() {
                        self.settings_status.clear();
                    }

                    ui.horizontal(|ui| {
                        if ui.button("Save Build Directory").clicked() {
                            self.save_settings();
                        }

                        if ui.button("Use Default").clicked() {
                            let default = AppSettings::default();

                            self.settings.build_directory =
                                default.build_directory;

                            self.save_settings();
                        }
                    });

                    ui.add_space(8.0);

                    if ui.checkbox(
                        &mut self.settings.keep_build_files,
                        "Keep build files after successful installation",
                    ).changed() {
                        self.save_settings();
                    }

                    ui.separator();

                    ui.heading("Installation");

                    if ui.checkbox(
                        &mut self.settings.confirm_before_install,
                        "Confirm before installing packages",
                    ).changed() {
                        self.save_settings();
                    }

                    ui.separator();

                    ui.heading("Application Information");

                    ui.label("Application: AUR Manager");
                    ui.label("Package manager: pacman");
                    ui.label("AUR source: aur.archlinux.org");
                    ui.label("Build system: makepkg");
                    ui.label("Authentication: Polkit");

                    ui.separator();

                    ui.heading("Security");

                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "AUR packages are community-maintained and are not officially reviewed by Arch Linux.",
                    );

                    ui.label(
                        "Source verification checks repository identity, commit, working-tree status, PKGBUILD hash and source availability. These checks do not prove that a package is safe.",
                    );

                    ui.add_space(10.0);

                    if !self.settings_status.is_empty() {
                        ui.label(&self.settings_status);
                    }

                    if ui.button("Save All Settings").clicked() {
                        self.save_settings();
                    }
                }
            });
        });

        // ====================================================
        // INSTALLATION CONFIRMATION
        // ====================================================

        if self.pending_action.is_some() {
            let mut confirm = false;
            let mut cancel = false;

            egui::Window::new("Confirm Installation")
                .collapsible(false)
                .resizable(false)
                .anchor(
                    egui::Align2::CENTER_CENTER,
                    egui::vec2(0.0, 0.0),
                )
                .show(ui.ctx(), |ui| {
                    ui.label(
                        "This action will install or update software on your system.",
                    );

                    ui.add_space(8.0);

                    match &self.pending_action {
                        Some(PendingAction::AurInstall) => {
                            ui.label(
                                "The selected AUR package will be built and installed.",
                            );
                        }

                        Some(PendingAction::OfficialUpdate(name)) => {
                            ui.label(format!(
                                "The official package {} will be updated.",
                                name
                            ));
                        }

                        None => {}
                    }

                    ui.add_space(12.0);

                    ui.horizontal(|ui| {
                        if ui.button("Confirm").clicked() {
                            confirm = true;
                        }

                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });

            if confirm {
                let action = self.pending_action.take();

                match action {
                    Some(PendingAction::AurInstall) => {
                        self.start_install();
                    }

                    Some(PendingAction::OfficialUpdate(name)) => {
                        self.start_official_update(&name);
                    }

                    None => {}
                }
            }

            if cancel {
                self.pending_action = None;
                self.install_status =
                    "Installation cancelled.".to_string();
            }
        }
    }
}