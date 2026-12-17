use super::*;

impl Objects {
    fn memo(&self) -> Self {
        Self(self.0.with_file_name("read-cache"))
    }

    pub(crate) fn read_memo(&self, id: &str) -> Result<Vec<u8>> {
        let cache = self.memo();
        if cache.0.symlink_metadata().is_ok_and(|m| m.is_dir())
            && let Ok(data) = cache.get(id)
        {
            return Ok(data);
        }
        // Older revisions kept memos alongside immutable objects.
        self.get(id)
    }

    pub(crate) fn put_memo(&self, bytes: &[u8]) -> Result<String> {
        use std::os::unix::fs::DirBuilderExt;
        let cache = self.memo();
        if !cache.0.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&cache.0)?;
        }
        ensure!(
            cache.0.symlink_metadata()?.is_dir(),
            "unsafe cache directory"
        );
        let id = hash(bytes);
        if cache.get(&id).is_err() {
            artifact::publish(&cache.0.join(&id), "memo", bytes.len() as u64, |f| {
                f.write_all(bytes)
            })?;
        }
        Ok(id)
    }
}
