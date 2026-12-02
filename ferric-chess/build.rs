use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const STOCKFISH_PACKAGE: &str =
    "https://deb.debian.org/debian/pool/main/s/stockfish/stockfish_17-1_amd64.deb";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=FERRIC_STOCKFISH_PATH");

    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"));
    let destination = output.join("stockfish");

    if let Some(path) = env::var_os("FERRIC_STOCKFISH_PATH") {
        copy(Path::new(&path), &destination);
    } else if env::var_os("VERCEL").is_none() && Path::new("/usr/games/stockfish").exists() {
        // Local builds can reuse the system package instead of downloading it.
        copy(Path::new("/usr/games/stockfish"), &destination);
    } else {
        download_stockfish(&output, &destination);
    }

    assert!(
        fs::metadata(&destination)
            .map(|meta| meta.len() > 1_000_000)
            .unwrap_or(false),
        "The bundled Stockfish executable is missing or unexpectedly small"
    );
}

fn copy(source: &Path, destination: &Path) {
    fs::copy(source, destination).unwrap_or_else(|error| {
        panic!(
            "Could not copy Stockfish from {}: {error}",
            source.display()
        )
    });
}

fn download_stockfish(output: &Path, destination: &Path) {
    let package = output.join("stockfish.deb");
    let status = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
        ])
        .arg(STOCKFISH_PACKAGE)
        .arg("--output")
        .arg(&package)
        .status()
        .expect("The Vercel build image must provide curl");
    assert!(status.success(), "Could not download the Stockfish package");

    // Cargo build paths do not contain spaces on Vercel. Keeping the extraction
    // in the build script means no binary files need to be uploaded with source.
    let command = format!(
        "ar p '{}' data.tar.xz | tar -xJOf - ./usr/games/stockfish > '{}'",
        package.display(),
        destination.display()
    );
    let status = Command::new("sh")
        .arg("-c")
        .arg(command)
        .status()
        .expect("The Vercel build image must provide ar and tar");
    assert!(status.success(), "Could not extract Stockfish");
    fs::remove_file(package).ok();
}
