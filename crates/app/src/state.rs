//! 应用级状态辅助：数据目录、首启种子数据。

use std::path::PathBuf;

use toktok_core::Result;
use toktok_store::Store;

/// 数据库文件位置：`%APPDATA%/toktok/Toktok/data/data.db`
pub fn db_path() -> PathBuf {
    if let Some(dirs) = directories::ProjectDirs::from("com", "toktok", "Toktok") {
        return dirs.data_dir().join("data.db");
    }
    PathBuf::from("toktok-data.db")
}

/// 首次启动时创建默认清单。
///
/// 调用方是 `main`，窗口还没建，所以这里允许阻塞（`Store::block_on`）；
/// UI 起来之后的所有读写都必须走 `cx.spawn`。
pub fn ensure_seeded(store: &Store) -> Result<()> {
    store.block_on(async {
        if store.list_vaults().await?.is_empty() {
            store.create_vault("默认".to_string(), None).await?;
        }
        Ok(())
    })
}
