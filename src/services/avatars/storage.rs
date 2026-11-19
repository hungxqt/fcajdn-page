use std::path::Path;

use axum::body::Bytes;
use chrono::{DateTime, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{drivers::ListEntry, Storage, StorageResult},
};

use crate::services::submission_files::build_raw_s3_operator;

/// Storage wrapper avoiding Loco's `OpendalAdapter` `RetryLayer` for `Aws` so PUTs are never
/// automatically retried on timeout and error classification stays exact (design 4.6, 8.18.4).
pub(super) enum AvatarStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

pub(super) fn resolve_avatar_storage(ctx: &AppContext) -> StorageResult<AvatarStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(AvatarStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(AvatarStorage::Loco(&ctx.storage)),
    }
}

impl AvatarStorage<'_> {
    pub(super) async fn put_webp(&self, key: &str, bytes: Vec<u8>) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write_with(key, bytes).content_type("image/webp").await?;
                Ok(())
            }
            Self::Loco(storage) => {
                let data = Bytes::from(bytes);
                storage.upload(Path::new(key), &data).await?;
                Ok(())
            }
        }
    }

    pub(super) async fn get_bytes(&self, key: &str) -> StorageResult<Bytes> {
        match self {
            Self::RawS3(op) => Ok(op.read(key).await?.to_bytes()),
            Self::Loco(storage) => storage
                .download::<Vec<u8>>(Path::new(key))
                .await
                .map(Bytes::from),
        }
    }

    pub(super) async fn delete_object(&self, key: &str) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.delete(key).await?;
                Ok(())
            }
            Self::Loco(storage) => storage.delete(Path::new(key)).await,
        }
    }

    pub(super) async fn list_prefix(&self, prefix: &str) -> StorageResult<Vec<ListEntry>> {
        match self {
            Self::RawS3(op) => {
                let normalized = if prefix.ends_with('/') {
                    prefix.to_string()
                } else {
                    format!("{prefix}/")
                };
                let entries = op.list_with(&normalized).recursive(true).await?;
                Ok(entries
                    .into_iter()
                    .map(|entry| {
                        let (path, meta) = entry.into_parts();
                        ListEntry::new(
                            path,
                            meta.is_dir(),
                            Some(meta.content_length()),
                            meta.last_modified()
                                .map(|ts| DateTime::<Utc>::from(std::time::SystemTime::from(ts))),
                            meta.etag().map(ToOwned::to_owned),
                        )
                    })
                    .collect())
            }
            Self::Loco(storage) => storage.list(Path::new(prefix), true).await,
        }
    }
}
