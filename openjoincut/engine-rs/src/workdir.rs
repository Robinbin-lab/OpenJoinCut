//! Atomically reserve one temporary directory per job, including concurrent jobs.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn create(base: Option<&Path>, prefix: &str) -> Result<PathBuf, crate::MergeError> {
    let base = base.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&base).map_err(|e| crate::MergeError::Io(e.to_string()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos()).unwrap_or(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("{prefix}_{}_{stamp}_{id}", std::process::id()));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::MergeError::Io(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn concurrent_jobs_keep_independent_files() {
        let workers: Vec<_> = (0..32).map(|i| std::thread::spawn(move || {
            let path = super::create(None, "ob_parallel_test").unwrap();
            std::fs::write(path.join("marker"), i.to_string()).unwrap();
            (path, i)
        })).collect();
        let jobs: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
        let unique: std::collections::HashSet<_> = jobs.iter().map(|(p, _)| p).collect();
        assert_eq!(unique.len(), jobs.len());
        for (path, i) in jobs {
            assert_eq!(std::fs::read_to_string(path.join("marker")).unwrap(), i.to_string());
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
