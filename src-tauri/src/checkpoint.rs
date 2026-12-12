use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_CHECKPOINT_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_CHECKPOINT_ENTRIES: usize = 50;

static CHECKPOINT_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointEntry {
    pub id: String,
    pub timestamp: u64,
    pub tool: String,
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn checkpoints_dir() -> PathBuf {
    crate::config::config_path().with_file_name("checkpoints")
}

fn index_path(base_dir: &Path) -> PathBuf {
    base_dir.join("index.json")
}

fn blob_path(base_dir: &Path, sha256: &str) -> PathBuf {
    base_dir.join("blobs").join(format!("{sha256}.blob"))
}

fn load_index_unlocked(base_dir: &Path) -> Vec<CheckpointEntry> {
    let path = index_path(base_dir);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CheckpointEntry>>(&text).unwrap_or_default()
}

fn save_index_unlocked(base_dir: &Path, entries: &[CheckpointEntry]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(entries).map_err(|error| error.to_string())?;
    crate::platform::atomic_write_bytes(&index_path(base_dir), &bytes)
        .map_err(|error| error.to_string())
}

fn prune_unused_blobs_unlocked(base_dir: &Path, entries: &[CheckpointEntry]) {
    let live: HashSet<&str> = entries.iter().map(|entry| entry.sha256.as_str()).collect();
    let blobs_dir = base_dir.join("blobs");
    let Ok(read_dir) = fs::read_dir(&blobs_dir) else {
        return;
    };
    for item in read_dir.flatten() {
        let path = item.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !live.contains(stem) {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn capture_before_edit_in(base_dir: &Path, tool: &str, target: &Path) -> Option<CheckpointEntry> {
    let metadata = fs::metadata(target).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CHECKPOINT_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(target).ok()?;
    let hash = sha256_hex(&bytes);
    let canonical_target = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let target_str = canonical_target.to_string_lossy().to_string();
    let ts = now_ms();

    let _guard = CHECKPOINT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let mut entries = load_index_unlocked(base_dir);
    if let Some(latest) = entries.first() {
        if latest.path == target_str
            && latest.sha256 == hash
            && ts.saturating_sub(latest.timestamp) < 2_000
        {
            return Some(latest.clone());
        }
    }

    let blob = blob_path(base_dir, &hash);
    if !blob.exists() {
        if crate::platform::atomic_write_bytes(&blob, &bytes).is_err() {
            return None;
        }
    }

    let entry = CheckpointEntry {
        id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
        timestamp: ts,
        tool: tool.to_string(),
        path: target_str,
        sha256: hash,
        size: bytes.len() as u64,
    };

    entries.insert(0, entry.clone());
    if entries.len() > MAX_CHECKPOINT_ENTRIES {
        entries.truncate(MAX_CHECKPOINT_ENTRIES);
        prune_unused_blobs_unlocked(base_dir, &entries);
    }
    let _ = save_index_unlocked(base_dir, &entries);
    Some(entry)
}

pub fn capture_before_edit(tool: &str, target: &Path) -> Option<CheckpointEntry> {
    capture_before_edit_in(&checkpoints_dir(), tool, target)
}

pub fn list_checkpoints_in(base_dir: &Path) -> Vec<CheckpointEntry> {
    let _guard = CHECKPOINT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    load_index_unlocked(base_dir)
}

pub fn list_checkpoints() -> Vec<CheckpointEntry> {
    list_checkpoints_in(&checkpoints_dir())
}

pub fn restore_checkpoint_in(base_dir: &Path, id: &str) -> Result<CheckpointEntry, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("Checkpoint ID is required.".into());
    }
    let entry = {
        let _guard = CHECKPOINT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        load_index_unlocked(base_dir)
            .into_iter()
            .find(|item| item.id == trimmed)
            .ok_or_else(|| format!("Checkpoint '{trimmed}' not found."))?
    };

    let blob = blob_path(base_dir, &entry.sha256);
    let bytes = fs::read(&blob)
        .map_err(|error| format!("Checkpoint content blob is unavailable: {error}"))?;
    let actual_hash = sha256_hex(&bytes);
    if actual_hash != entry.sha256 {
        return Err("Checkpoint integrity check failed (SHA-256 mismatch).".into());
    }

    let target = PathBuf::from(&entry.path);
    // Snapshot current file state before restoring so even accidental restores are reversible.
    let _ = capture_before_edit_in(base_dir, "restore_backup", &target);

    crate::platform::atomic_write_bytes(&target, &bytes)
        .map_err(|error| format!("Failed to restore file '{}': {error}", entry.path))?;
    Ok(entry)
}

pub fn restore_checkpoint(id: &str) -> Result<CheckpointEntry, String> {
    restore_checkpoint_in(&checkpoints_dir(), id)
}

pub fn clear_checkpoints_in(base_dir: &Path) -> Result<(), String> {
    let _guard = CHECKPOINT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if base_dir.exists() {
        fs::remove_dir_all(base_dir).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub fn clear_checkpoints() -> Result<(), String> {
    clear_checkpoints_in(&checkpoints_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_capture_restore_and_reversible_undo() {
        let temp = std::env::temp_dir().join(format!("aura-ckpt-test-{}", uuid::Uuid::new_v4()));
        let store = temp.join("checkpoints");
        let file = temp.join("demo.txt");
        fs::create_dir_all(&temp).unwrap();
        fs::write(&file, "version-1").unwrap();

        let cp1 = capture_before_edit_in(&store, "write_file", &file).expect("cp1");
        fs::write(&file, "version-2").unwrap();

        let listed = list_checkpoints_in(&store);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, cp1.id);

        let restored = restore_checkpoint_in(&store, &cp1.id).expect("restore");
        assert_eq!(restored.id, cp1.id);
        assert_eq!(fs::read_to_string(&file).unwrap(), "version-1");

        // Restoring automatically created a backup checkpoint of version-2
        let after_restore = list_checkpoints_in(&store);
        assert_eq!(after_restore.len(), 2);
        assert_eq!(after_restore[0].tool, "restore_backup");

        restore_checkpoint_in(&store, &after_restore[0].id).expect("undo restore");
        assert_eq!(fs::read_to_string(&file).unwrap(), "version-2");

        clear_checkpoints_in(&store).expect("clear");
        assert!(list_checkpoints_in(&store).is_empty());
        let _ = fs::remove_dir_all(&temp);
    }
}
