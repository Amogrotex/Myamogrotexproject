use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use tokio::{fs, sync::OnceCell};

use crate::engine::{EngineError, Stockfish};

static STOCKFISH_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stockfish"));
static ENGINE_PATH: OnceCell<PathBuf> = OnceCell::const_new();

/// Installs the embedded engine in Vercel's writable scratch directory once
/// per warm function instance, then starts a normal native UCI process.
pub async fn spawn() -> Result<Stockfish, EngineError> {
    let path = ENGINE_PATH
        .get_or_try_init(|| async {
            let path = PathBuf::from("/tmp/ferric-stockfish-17");
            let needs_install = fs::metadata(&path)
                .await
                .map(|metadata| metadata.len() != STOCKFISH_BYTES.len() as u64)
                .unwrap_or(true);
            if needs_install {
                let temporary =
                    PathBuf::from(format!("/tmp/ferric-stockfish-{}.tmp", std::process::id()));
                fs::write(&temporary, STOCKFISH_BYTES)
                    .await
                    .map_err(EngineError::Io)?;
                let mut permissions = fs::metadata(&temporary)
                    .await
                    .map_err(EngineError::Io)?
                    .permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(&temporary, permissions)
                    .await
                    .map_err(EngineError::Io)?;
                fs::rename(&temporary, &path)
                    .await
                    .map_err(EngineError::Io)?;
            }
            Ok::<PathBuf, EngineError>(path)
        })
        .await?;

    Stockfish::spawn_with_path(&path.to_string_lossy()).await
}
